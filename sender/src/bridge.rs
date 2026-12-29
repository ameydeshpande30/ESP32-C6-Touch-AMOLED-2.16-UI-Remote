use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    routing::post,
};
use eframe::egui;
use serde_json::{Value, json};
use std::{net::TcpListener, sync::Arc};
use tokio::sync::{Semaphore, mpsc, oneshot};

pub const URL: &str = "http://127.0.0.1:47832/v1/screen";

pub struct Request {
    pub document: Vec<u8>,
    reply: oneshot::Sender<Result<(), String>>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

impl Request {
    pub fn finish(self, result: Result<(), String>) {
        // A caller may have disconnected while the display was applying the update.
        let _ = self.reply.send(result);
    }
}

struct Endpoint {
    ctx: egui::Context,
    host: String,
    localhost: String,
    sender: mpsc::Sender<Request>,
    available: Arc<Semaphore>,
}

pub struct Bridge {
    receiver: mpsc::Receiver<Request>,
    task: tokio::task::JoinHandle<()>,
}

impl Bridge {
    pub fn start(ctx: egui::Context) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:47832").context("open local Studio API")?;
        Self::serve(ctx, listener)
    }

    fn serve(ctx: egui::Context, listener: TcpListener) -> Result<Self> {
        listener.set_nonblocking(true)?;
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let address = listener.local_addr()?;
        let (sender, receiver) = mpsc::channel(1);
        let app = Router::new()
            .route("/v1/screen", post(update))
            .layer(DefaultBodyLimit::max(c6_ui::MAX_DOCUMENT))
            .with_state(Arc::new(Endpoint {
                ctx,
                sender,
                host: address.to_string(),
                localhost: format!("localhost:{}", address.port()),
                available: Arc::new(Semaphore::new(1)),
            }));
        let task = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app).await {
                eprintln!("Local Studio API stopped: {error}");
            }
        });
        Ok(Self { receiver, task })
    }

    pub fn try_recv(&mut self) -> Option<Request> {
        self.receiver.try_recv().ok()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.receiver.close();
        self.task.abort();
    }
}

async fn update(
    State(endpoint): State<Arc<Endpoint>>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let error = |code, message: &str| (code, Json(json!({"error": message})));
    // Native loopback clients only: reject browser origins and rebound hostnames.
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    if headers.contains_key(header::ORIGIN)
        || headers.contains_key("sec-fetch-site")
        || !host.is_some_and(|h| h == endpoint.host || h.eq_ignore_ascii_case(&endpoint.localhost))
    {
        return error(StatusCode::FORBIDDEN, "local apps only");
    }
    if !headers
        .get(header::CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| {
            s.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
        })
    {
        return error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "expected application/json",
        );
    }
    if let Err(e) = c6_ui::validate_update(&body) {
        return error(StatusCode::BAD_REQUEST, &format!("{e:#}"));
    }
    let Ok(permit) = endpoint.available.clone().try_acquire_owned() else {
        return error(StatusCode::CONFLICT, "busy");
    };
    let (reply, result) = oneshot::channel();
    if endpoint
        .sender
        .try_send(Request {
            document: body.to_vec(),
            reply,
            _permit: permit,
        })
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Studio API stopped");
    }
    endpoint.ctx.request_repaint();
    match result.await {
        Ok(Ok(())) => (StatusCode::OK, Json(json!({"applied":true}))),
        Ok(Err(msg)) if msg == "busy" => error(StatusCode::CONFLICT, "busy"),
        Ok(Err(msg)) if msg == "display not ready" => error(StatusCode::SERVICE_UNAVAILABLE, &msg),
        Ok(Err(msg)) => error(StatusCode::BAD_GATEWAY, &msg),
        Err(_) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "update interrupted; outcome unknown",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn loopback_accepts_native_clients_and_waits_for_display_ack() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut bridge = Bridge::serve(egui::Context::default(), listener).unwrap();
        let post = |host: &str, body: &str| {
            let wire = format!(
                "POST /v1/screen HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            tokio::task::spawn_blocking(move || {
                let mut socket = std::net::TcpStream::connect(address).unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                socket.write_all(wire.as_bytes()).unwrap();
                let mut response = String::new();
                socket.read_to_string(&mut response).unwrap();
                response
            })
        };
        let payload = r#"{"version":1,"remove":"agent"}"#;
        let host = address.to_string();
        for rejected in [
            "example.org",
            &format!("{host}\r\nOrigin: https://example.org"),
        ] {
            assert!(
                post(rejected, payload)
                    .await
                    .unwrap()
                    .starts_with("HTTP/1.1 403")
            );
        }
        assert!(post(&host, "{}").await.unwrap().starts_with("HTTP/1.1 400"));
        let unavailable = post(&host, payload);
        bridge
            .receiver
            .recv()
            .await
            .unwrap()
            .finish(Err("display not ready".into()));
        assert!(unavailable.await.unwrap().starts_with("HTTP/1.1 503"));
        let pending = post(&format!("localhost:{}", address.port()), payload);
        let request =
            tokio::time::timeout(std::time::Duration::from_secs(3), bridge.receiver.recv())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(request.document, payload.as_bytes());
        assert!(!pending.is_finished());
        assert!(
            post(&host, payload)
                .await
                .unwrap()
                .starts_with("HTTP/1.1 409")
        );
        request.finish(Ok(()));
        assert!(pending.await.unwrap().contains(r#"{"applied":true}"#));
    }
}
