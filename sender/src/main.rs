use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    pin::Pin,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use btleplug::{
    api::{
        Central, CharPropFlags, Characteristic, Manager as _, Peripheral as _, ScanFilter,
        ValueNotification, WriteType,
    },
    platform::{Adapter, Manager, Peripheral},
};
use c6_ui::{AppList, AppSpec, Lifetime, app_document, remove_document};
use c6_ui::{Expected, MAX_DOCUMENT, RX, SERVICE, STATUS, Status, frames, validate_document};
use chrono::{Local, Timelike};
use clap::{Parser, Subcommand};
use futures_util::{Stream, StreamExt};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

#[cfg(feature = "desktop")]
mod bridge;
#[cfg(feature = "desktop")]
mod desktop;

const IO_TIMEOUT: Duration = Duration::from_secs(60);
const ACK_TIMEOUT: Duration = Duration::from_secs(5);
type Notifications = Pin<Box<dyn Stream<Item = ValueNotification> + Send>>;

#[derive(Parser)]
#[command(version, about = "Send a JSON screen to a C6-Remote-UI BLE display")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect the display's active apps and current screen.
    Apps {
        #[arg(long)]
        device: String,
    },
    /// Create or replace one named app from a screen file or stdin.
    Show {
        id: String,
        file: PathBuf,
        #[arg(long)]
        device: String,
        #[arg(long, value_enum, default_value = "timed")]
        lifetime: Lifetime,
        #[arg(long)]
        seconds: Option<u32>,
    },
    /// Dismiss a named app (safe to call after timeout).
    Done {
        id: String,
        #[arg(long)]
        device: String,
    },
    #[cfg(feature = "desktop")]
    /// Launch the graphical screen editor.
    Studio,
    /// List advertising displays (does not connect).
    List,
    /// Validate and send a complete screen. Use the exact ID printed by list.
    Send {
        /// Path to v1 JSON, or - to read a single document from stdin.
        file: PathBuf,
        #[arg(long)]
        device: String,
    },
    /// Validate a screen file without using Bluetooth.
    Check {
        /// Path to v1 JSON, or - to read a single document from stdin.
        file: PathBuf,
    },
}

fn load_document(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let input: Box<dyn Read> = if path == Path::new("-") {
        Box::new(std::io::stdin().lock())
    } else {
        Box::new(File::open(path).with_context(|| format!("open {}", path.display()))?)
    };
    input
        .take(u64::try_from(MAX_DOCUMENT + 1)?)
        .read_to_end(&mut bytes)
        .with_context(|| format!("read {}", path.display()))?;
    validate_document(&bytes).with_context(|| format!("validate {}", path.display()))?;
    Ok(bytes)
}

async fn enumerate_adapters() -> Result<Vec<Adapter>> {
    let manager = timeout(IO_TIMEOUT, Manager::new())
        .await
        .context("Bluetooth initialization timed out")?
        .context("initialize BLE; enable Bluetooth and allow terminal Bluetooth access")?;
    let adapters = timeout(IO_TIMEOUT, manager.adapters())
        .await
        .context("Bluetooth adapter enumeration timed out")?
        .context("enumerate Bluetooth adapters")?;
    ensure!(!adapters.is_empty(), "no Bluetooth adapter available");
    Ok(adapters)
}

async fn discover() -> Result<Vec<(Adapter, Peripheral)>> {
    // Each btleplug CoreBluetooth adapter starts a worker that lives until exit.
    // Reuse the worker, but always subscribe to fresh events and scan again.
    #[cfg(all(target_os = "macos", feature = "desktop"))]
    let adapters = {
        static ADAPTERS: tokio::sync::OnceCell<Vec<Adapter>> = tokio::sync::OnceCell::const_new();
        ADAPTERS.get_or_try_init(enumerate_adapters).await?
    };
    #[cfg(not(all(target_os = "macos", feature = "desktop")))]
    let adapters = enumerate_adapters().await?;
    let mut found = Vec::new();
    for adapter in adapters {
        let mut events = timeout(IO_TIMEOUT, adapter.events())
            .await
            .context("Bluetooth event subscription timed out")??;
        // WinRT filters individual packets; the name is in a separate scan response.
        // Always require both name and UUID on the same peripheral below.
        let scan = timeout(Duration::from_secs(15), async {
            adapter
                .start_scan(ScanFilter {
                    services: if cfg!(target_os = "windows") {
                        vec![]
                    } else {
                        vec![SERVICE]
                    },
                })
                .await
                .context("start scan; check Bluetooth permissions")?;
            let mut seen = Vec::new();
            let deadline = sleep(Duration::from_secs(5));
            tokio::pin!(deadline);
            loop {
                tokio::select! {
                    () = &mut deadline => break,
                    event = events.next() => {
                        use btleplug::api::CentralEvent;
                        match event.context("Bluetooth event stream closed")? {
                            CentralEvent::DeviceDiscovered(id)
                            | CentralEvent::DeviceUpdated(id)
                            | CentralEvent::ServicesAdvertisement { id, .. } => {
                                let peripheral = match adapter.peripheral(&id).await {
                                    Err(btleplug::Error::DeviceNotFound) => continue,
                                    result => result?,
                                };
                                let properties = match peripheral.properties().await {
                                    Err(btleplug::Error::DeviceNotFound) => continue,
                                    result => result?,
                                };
                                if let Some(properties) = properties
                                    && properties.services.contains(&SERVICE)
                                    && properties.local_name.as_deref() == Some("C6-Remote-UI")
                                    && !seen.iter().any(|p: &Peripheral| p.id() == id)
                                {
                                    seen.push(peripheral);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok::<_, anyhow::Error>(seen)
        })
        .await
        .context("BLE scan timed out")
        .and_then(|result| result);
        let stopped = timeout(Duration::from_secs(10), adapter.stop_scan())
            .await
            .context("stopping BLE scan timed out")
            .and_then(|result| result.context("stop BLE scan"));
        match (scan, stopped) {
            (Ok(peripherals), Ok(())) => {
                found.extend(peripherals.into_iter().map(|p| (adapter.clone(), p)));
            }
            (Err(error), cleanup) => {
                if let Err(cleanup) = cleanup {
                    eprintln!("Also failed to stop scanning: {cleanup:#}");
                }
                return Err(error).context("scan for displays");
            }
            (_, Err(error)) => return Err(error),
        }
    }
    Ok(found)
}

fn characteristic(
    peripheral: &Peripheral,
    uuid: Uuid,
    properties: CharPropFlags,
) -> Result<Characteristic> {
    peripheral
        .characteristics()
        .into_iter()
        .find(|c| c.uuid == uuid && c.service_uuid == SERVICE && c.properties.contains(properties))
        .with_context(|| format!("missing expected GATT characteristic {uuid}"))
}

async fn wait_for_ack(
    peripheral: &Peripheral,
    status: &Characteristic,
    notifications: &mut Notifications,
    expected: Expected,
) -> Result<()> {
    timeout(ACK_TIMEOUT, async {
        loop {
            // Read fallback also covers notifications dropped before delivery.
            let bytes = peripheral
                .read(status)
                .await
                .context("read transfer status")?;
            if Status::parse(&bytes)?.acknowledges(expected)? {
                return Ok(());
            }
            tokio::select! {
                notification = notifications.next() => {
                    let notification = notification.context("BLE notification stream closed")?;
                    if notification.uuid == STATUS
                        && Status::parse(&notification.value)?.acknowledges(expected)?
                    {
                        return Ok(());
                    }
                }
                () = sleep(Duration::from_millis(40)) => {}
            }
        }
    })
    .await
    .context("device application acknowledgement timed out; screen outcome may be unknown")?
}

enum Operation<'a> {
    Send(&'a [u8]),
    List,
    #[cfg(feature = "desktop")]
    Disconnect,
}

async fn transfer(peripheral: &Peripheral, operation: Operation<'_>) -> Result<Option<AppList>> {
    peripheral
        .discover_services()
        .await
        .context("discover display service")?;
    let rx = characteristic(peripheral, RX, CharPropFlags::WRITE)?;
    let status = characteristic(
        peripheral,
        STATUS,
        CharPropFlags::READ | CharPropFlags::NOTIFY,
    )?;
    let mut notifications = peripheral.notifications().await?;
    eprintln!(
        "Authorizing BLE access. On first use, enter the display's passkey in the OS pairing prompt."
    );
    peripheral
        .subscribe(&status)
        .await
        .context("subscribe to status; complete secure OS pairing with the display")?;
    // Reading the protected attribute triggers pairing before the device's short transfer timeout.
    let initial = peripheral.read(&status).await.context(
        "authorize protected status; if no pairing prompt appears, check the firmware pairing instructions",
    )?;
    Status::parse(&initial)?;
    let mut id = u32::from_le_bytes(
        Uuid::new_v4().as_bytes()[..4]
            .try_into()
            .context("generate transfer ID")?,
    );
    if id == 0 {
        id = 1;
    }
    #[cfg(feature = "desktop")]
    if matches!(operation, Operation::Disconnect) {
        let mut frame = [1, 7, 0, 0, 0, 0, 0, 0];
        frame[2..6].copy_from_slice(&id.to_le_bytes());
        timeout(
            ACK_TIMEOUT,
            peripheral.write(&rx, &frame, WriteType::WithResponse),
        )
        .await
        .context("disconnect command timed out")??;
        wait_for_ack(
            peripheral,
            &status,
            &mut notifications,
            Expected {
                id,
                received: 0,
                applied: true,
            },
        )
        .await
        .context("return to setup; check display firmware version")?;
        return Ok(None);
    }
    let clock_id = id.wrapping_add(1).max(1);
    let now = Local::now();
    let mut clock = [1, 5, 0, 0, 0, 0, 0, 0, now.second() as u8];
    clock[2..6].copy_from_slice(&clock_id.to_le_bytes());
    clock[6..8].copy_from_slice(&((now.hour() * 60 + now.minute()) as u16).to_le_bytes());
    timeout(
        ACK_TIMEOUT,
        peripheral.write(&rx, &clock, WriteType::WithResponse),
    )
    .await
    .context("clock write timed out")?
    .context("write display clock")?;
    wait_for_ack(
        peripheral,
        &status,
        &mut notifications,
        Expected {
            id: clock_id,
            received: 0,
            applied: true,
        },
    )
    .await
    .context("sync display clock; use clock-enabled firmware")?;
    let Operation::Send(document) = operation else {
        let mut apps = AppList::default();
        for index in 0..4 {
            let mut request = [1, 6, 0, 0, 0, 0, index, 0];
            request[2..6].copy_from_slice(&id.to_le_bytes());
            timeout(ACK_TIMEOUT, async {
                peripheral
                    .write(&rx, &request, WriteType::WithResponse)
                    .await?;
                loop {
                    let reply = peripheral.read(&status).await?;
                    if reply.get(2..6) == Some(&id.to_le_bytes()[..]) {
                        if reply.len() == 12 {
                            let response = Status::parse(&reply)?;
                            bail!(
                                "app listing failed (code {}); check firmware version",
                                response.code
                            );
                        }
                        if reply.get(6) == Some(&index) {
                            return apps.record(index as usize, id, &reply);
                        }
                    }
                    sleep(Duration::from_millis(40)).await;
                }
            })
            .await
            .context("app list timed out")??;
        }
        return Ok(Some(apps));
    };
    for frame in frames(document, id)? {
        timeout(
            ACK_TIMEOUT,
            peripheral.write(&rx, &frame.bytes, WriteType::WithResponse),
        )
        .await
        .context("BLE write timed out; screen outcome may be unknown")?
        .context("write display frame")?;
        wait_for_ack(peripheral, &status, &mut notifications, frame.expected).await?;
    }
    Ok(None)
}

async fn exchange(peripheral: &Peripheral, request: Operation<'_>) -> Result<Option<AppList>> {
    let operation = async {
        timeout(IO_TIMEOUT, peripheral.connect())
            .await
            .context("BLE connection timed out")?
            .context("connect to display")?;
        tokio::select! {
            result = timeout(Duration::from_secs(600), transfer(peripheral, request)) => {
                result.context("complete transfer timed out; screen outcome may be unknown")?
            }
            signal = tokio::signal::ctrl_c() => {
                signal.context("listen for cancellation")?;
                bail!("cancelled; disconnecting without retrying the screen");
            }
        }
    }
    .await;
    let disconnected = timeout(Duration::from_secs(10), peripheral.disconnect()).await;
    if !matches!(disconnected, Ok(Ok(()))) {
        eprintln!("Warning: BLE disconnect did not finish cleanly: {disconnected:?}");
    }
    operation
}

#[tokio::main]
async fn main() -> Result<()> {
    #[cfg(feature = "desktop")]
    if std::env::args_os().len() == 1 {
        return desktop::launch();
    }
    let command = Cli::parse().command;
    let (document, requested) = match command {
        Command::Apps { device } => {
            let apps = list_apps(&device).await?;
            println!(
                "Current: {}",
                match apps.current {
                    0 => "Ready",
                    1 => "Clock",
                    2 => "Remote",
                    n => &apps.slots[n - 3].as_ref().context("missing current app")?.0,
                }
            );
            if apps.legacy {
                println!("Remote\tlegacy");
            }
            for (name, lifetime) in apps.slots.iter().flatten() {
                println!("{name}\t{lifetime:?}");
            }
            return Ok(());
        }
        Command::Show {
            id,
            file,
            device,
            lifetime,
            seconds,
        } => {
            let seconds = seconds.or((lifetime == Lifetime::Timed).then_some(300));
            let bytes = app_document(
                &load_document(&file)?,
                &AppSpec {
                    id,
                    lifetime,
                    seconds,
                },
            )?;
            (Some(bytes), Some(device))
        }
        Command::Done { id, device } => {
            send_to(&device, &remove_document(&id)?).await?;
            println!("Dismissed {id}.");
            return Ok(());
        }
        #[cfg(feature = "desktop")]
        Command::Studio => return desktop::launch(),
        Command::Check { file } => {
            let bytes = load_document(&file)?;
            println!("Valid screen ({} bytes).", bytes.len());
            return Ok(());
        }
        Command::Send { file, device } => (Some(load_document(&file)?), Some(device)),
        Command::List => (None, None),
    };
    if let Some(requested) = requested {
        let document = document.context("missing screen document")?;
        send_to(&requested, &document).await?;
        println!("Screen applied ({} bytes).", document.len());
    } else {
        let devices = discover().await?;
        if devices.is_empty() {
            println!(
                "No advertising displays found. Check power, Bluetooth permissions and existing connections."
            );
        }
        for (_, peripheral) in devices {
            println!("{}\tC6-Remote-UI", peripheral.id());
        }
    }
    Ok(())
}

async fn send_to(requested: &str, document: &[u8]) -> Result<()> {
    exchange_with(requested, Operation::Send(document)).await?;
    Ok(())
}

async fn list_apps(requested: &str) -> Result<AppList> {
    exchange_with(requested, Operation::List)
        .await?
        .context("missing app list")
}

async fn exchange_with(requested: &str, operation: Operation<'_>) -> Result<Option<AppList>> {
    let devices = discover().await?;
    let matches: Vec<_> = devices
        .iter()
        .filter(|(_, peripheral)| peripheral.id().to_string() == requested)
        .collect();
    ensure!(
        matches.len() == 1,
        "device ID not found uniquely; run c6-ui list"
    );
    exchange(&matches[0].1, operation).await
}
