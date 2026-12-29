use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg(feature = "desktop")]
pub mod preview;

pub const SERVICE: Uuid = Uuid::from_u128(0x6e400001_b5a3_f393_e0a9_e50e24dcca9e);
pub const RX: Uuid = Uuid::from_u128(0x6e400002_b5a3_f393_e0a9_e50e24dcca9e);
pub const STATUS: Uuid = Uuid::from_u128(0x6e400003_b5a3_f393_e0a9_e50e24dcca9e);
pub const MAX_DOCUMENT: usize = 8192;
const MAX_WIDGETS: usize = 24;
const CHUNK: usize = 12;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Screen {
    version: u8,
    #[serde(default, deserialize_with = "present")]
    app: Option<AppSpec>,
    background: String,
    #[serde(default, deserialize_with = "present")]
    background_end: Option<String>,
    widgets: Vec<Widget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Lifetime {
    Persistent,
    Timed,
    Activity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppSpec {
    pub id: String,
    pub lifetime: Lifetime,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub seconds: Option<u32>,
}

fn check_id(id: &str) -> Result<()> {
    ensure!(
        id.len() <= 12
            && id.starts_with(|c: char| c.is_ascii_lowercase())
            && id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-')),
        "app ID must match [a-z][a-z0-9_-]{{0,11}}"
    );
    Ok(())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppList {
    pub legacy: bool,
    pub current: usize,
    pub slots: [Option<(String, Lifetime)>; 4],
}

impl AppList {
    pub fn record(&mut self, index: usize, id: u32, bytes: &[u8]) -> Result<()> {
        ensure!(
            index < self.slots.len()
                && bytes.len() == 20
                && bytes[..2] == [1, 6]
                && bytes[2..6] == id.to_le_bytes()
                && bytes[6] as usize == index,
            "invalid app slot response"
        );
        let flags = bytes[7];
        let current = usize::from(flags >> 3);
        let legacy = flags & 4 != 0;
        ensure!(
            current <= 6 && (current != 2 || legacy),
            "invalid active screen"
        );
        ensure!(
            index == 0 || (self.current == current && self.legacy == legacy),
            "display changed; refresh apps"
        );
        self.current = current;
        self.legacy = legacy;
        let name = std::str::from_utf8(&bytes[8..])?.trim_end_matches('\0');
        if flags & 3 == 0 {
            ensure!(
                name.is_empty() && current != index + 3,
                "invalid empty slot"
            );
            self.slots[index] = None;
        } else {
            check_id(name)?;
            ensure!(
                !self.slots[..index]
                    .iter()
                    .flatten()
                    .any(|(other, _)| other == name),
                "duplicate app in snapshot"
            );
            let lifetime = match flags & 3 {
                1 => Lifetime::Persistent,
                2 => Lifetime::Timed,
                _ => Lifetime::Activity,
            };
            self.slots[index] = Some((name.into(), lifetime));
        }
        Ok(())
    }
}

pub fn app_document(json: &[u8], app: &AppSpec) -> Result<Vec<u8>> {
    parse_document(json)?;
    let mut value: serde_json::Value = serde_json::from_slice(json)?;
    value
        .as_object_mut()
        .context("expected a screen object")?
        .insert("app".into(), serde_json::to_value(app)?);
    let bytes = serde_json::to_vec(&value)?;
    parse_document(&bytes)?;
    Ok(bytes)
}

pub fn remove_document(id: &str) -> Result<Vec<u8>> {
    check_id(id)?;
    Ok(serde_json::to_vec(
        &serde_json::json!({"version":1,"remove":id}),
    )?)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Widget {
    Text {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        text: String,
        color: String,
        #[serde(default = "default_font_size")]
        font_size: u16,
        #[serde(default)]
        align: Align,
    },
    Rect {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        color: String,
        #[serde(default)]
        radius: u16,
        #[serde(default, deserialize_with = "present")]
        motion: Option<Motion>,
    },
    Progress {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        value: u8,
        color: String,
        track: String,
    },
}

fn default_font_size() -> u16 {
    16
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Motion {
    preset: String,
    duration_ms: u16,
    repeat: Repeat,
    #[serde(default, deserialize_with = "present")]
    color_end: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Repeat {
    Finite(u16),
    Continuous(ContinuousRepeat),
}

#[derive(Deserialize)]
enum ContinuousRepeat {
    #[serde(rename = "until_replaced")]
    UntilReplaced,
}

fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn color(value: &str) -> Result<()> {
    ensure!(
        value.len() == 7
            && value.starts_with('#')
            && value.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit),
        "color must be #RRGGBB"
    );
    Ok(())
}

fn geometry(x: u16, y: u16, width: u16, height: u16) -> Result<()> {
    ensure!(
        width > 0 && height > 0,
        "widget dimensions must be positive"
    );
    ensure!(
        u32::from(x) + u32::from(width) <= 480 && u32::from(y) + u32::from(height) <= 480,
        "widget must fit within 480x480 pixels"
    );
    Ok(())
}

impl Widget {
    fn validate(&self) -> Result<()> {
        match self {
            Self::Text {
                x,
                y,
                width,
                height,
                text,
                color: ink,
                font_size,
                align,
            } => {
                let _ = align;
                geometry(*x, *y, *width, *height)?;
                ensure!(
                    [12, 16, 20, 24, 32, 40, 48].contains(font_size),
                    "unsupported font_size"
                );
                let min_height = match font_size {
                    12 => 15,
                    16 => 16, // Preserve legacy clipped 16px text boxes.
                    20 => 22,
                    24 => 27,
                    32 => 35,
                    40 => 44,
                    48 => 52,
                    _ => unreachable!(),
                };
                ensure!(
                    *height >= min_height,
                    "text box height must fit font line height"
                );
                ensure!(
                    text.len() <= 128 && text.bytes().all(|b| (0x20..=0x7e).contains(&b)),
                    "text must contain at most 128 printable ASCII bytes (single line)"
                );
                color(ink)?;
            }
            Self::Rect {
                x,
                y,
                width,
                height,
                color: fill,
                radius,
                motion,
            } => {
                geometry(*x, *y, *width, *height)?;
                color(fill)?;
                ensure!(*radius <= 32, "radius must be 0..32");
                if let Some(motion) = motion {
                    if let Some(end) = &motion.color_end {
                        color(end).context("motion.color_end")?;
                    }
                    ensure!(
                        motion.preset == "pulse"
                            && (1000..=2000).contains(&motion.duration_ms)
                            && match motion.repeat {
                                Repeat::Finite(repeat) => (1..=3).contains(&repeat),
                                Repeat::Continuous(_) => *width <= 64 && *height <= 64,
                            }
                            && *width <= 128
                            && *height <= 128,
                        "pulse requires duration_ms 1000..2000; repeat 1..3 on <=128px sides or until_replaced on <=64px sides"
                    );
                }
            }
            Self::Progress {
                x,
                y,
                width,
                height,
                value,
                color: fill,
                track,
            } => {
                geometry(*x, *y, *width, *height)?;
                ensure!(*value <= 100, "progress value must be 0..100");
                color(fill)?;
                color(track)?;
            }
        }
        Ok(())
    }
}

fn check_structure(document: &[u8]) -> Result<()> {
    let (mut depth, mut quoted, mut escaped) = (0_u8, false, false);
    let mut saw_array = false;
    for (index, &byte) in document.iter().enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => {
                    // Serde also accepts positional structs. Only root.widgets is an array in v1.
                    if byte == b'[' {
                        ensure!(depth == 1 && !saw_array, "only widgets may be an array");
                        saw_array = true;
                    }
                    depth += 1;
                    ensure!(depth <= 8, "JSON nesting exceeds 8 levels");
                }
                // Unit enums otherwise accept {"variant":null} as well as strings.
                b'n' if document[index..].starts_with(b"null") => {
                    bail!("null is not allowed in v1")
                }
                b'}' | b']' => {
                    ensure!(depth > 0, "unbalanced JSON");
                    depth -= 1;
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub fn validate_document(document: &[u8]) -> Result<()> {
    parse_document(document).map(drop)
}

fn parse_document(document: &[u8]) -> Result<Screen> {
    ensure!(
        !document.is_empty() && document.len() <= MAX_DOCUMENT,
        "document must contain 1..8192 bytes"
    );
    check_structure(document)?;
    let screen: Screen = serde_json::from_slice(document).context("invalid screen JSON")?;
    ensure!(screen.version == 1, "unsupported screen version");
    if let Some(app) = &screen.app {
        check_id(&app.id)?;
        ensure!(
            matches!(
                (app.lifetime, app.seconds),
                (Lifetime::Timed, Some(1..=86400))
                    | (Lifetime::Persistent | Lifetime::Activity, None)
            ),
            "only timed apps require seconds (1..86400)"
        );
    }
    color(&screen.background).context("background")?;
    if let Some(bottom) = &screen.background_end {
        color(bottom).context("background_end")?;
    }
    ensure!(screen.widgets.len() <= MAX_WIDGETS, "more than 24 widgets");
    ensure!(
        screen
            .widgets
            .iter()
            .filter(|w| matches!(
                w,
                Widget::Rect {
                    motion: Some(_),
                    ..
                }
            ))
            .count()
            <= 2,
        "more than two animated rectangles"
    );
    for (index, widget) in screen.widgets.iter().enumerate() {
        widget
            .validate()
            .with_context(|| format!("widget {index}"))?;
    }
    Ok(screen)
}

#[derive(Debug)]
pub struct Frame {
    pub bytes: Vec<u8>,
    pub expected: Expected,
}

#[derive(Clone, Copy, Debug)]
pub struct Expected {
    pub id: u32,
    pub received: u16,
    pub applied: bool,
}

fn header(opcode: u8, id: u32, argument: u16) -> Vec<u8> {
    let mut bytes = vec![1, opcode];
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&argument.to_le_bytes());
    bytes
}

pub fn validate_update(document: &[u8]) -> Result<()> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Removal {
        version: u8,
        remove: String,
    }
    ensure!(
        document.len() <= MAX_DOCUMENT,
        "document exceeds 8192 bytes"
    );
    check_structure(document)?;
    if let Ok(removal) = serde_json::from_slice::<Removal>(document) {
        ensure!(removal.version == 1, "unsupported removal version");
        check_id(&removal.remove)?;
    } else {
        validate_document(document)?;
    }
    Ok(())
}

pub fn frames(document: &[u8], id: u32) -> Result<Vec<Frame>> {
    ensure!(id != 0, "transfer ID must be nonzero");
    validate_update(document)?;
    let length = u16::try_from(document.len())?;
    let mut frames = vec![Frame {
        bytes: header(1, id, length),
        expected: Expected {
            id,
            received: 0,
            applied: false,
        },
    }];
    for (index, chunk) in document.chunks(CHUNK).enumerate() {
        let offset = u16::try_from(index * CHUNK)?;
        let mut bytes = header(2, id, offset);
        bytes.extend_from_slice(chunk);
        frames.push(Frame {
            bytes,
            expected: Expected {
                id,
                received: offset + u16::try_from(chunk.len())?,
                applied: false,
            },
        });
    }
    frames.push(Frame {
        bytes: header(3, id, 0),
        expected: Expected {
            id,
            received: length,
            applied: true,
        },
    });
    Ok(frames)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Status {
    pub state: u8,
    pub id: u32,
    pub code: u16,
    pub received: u16,
}

impl Status {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() == 12, "invalid status length");
        ensure!(bytes[0] == 1, "unsupported status version");
        ensure!(bytes[1] <= 3, "unknown status state");
        ensure!(bytes[10..12] == [0, 0], "invalid reserved status bytes");
        let code = u16::from_le_bytes([bytes[6], bytes[7]]);
        ensure!(code <= 9, "unknown status error code");
        ensure!(
            (bytes[1] == 3) == (code != 0),
            "inconsistent status state and error code"
        );
        Ok(Self {
            state: bytes[1],
            id: u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]),
            code,
            received: u16::from_le_bytes([bytes[8], bytes[9]]),
        })
    }

    pub fn acknowledges(&self, expected: Expected) -> Result<bool> {
        if self.id != expected.id {
            return Ok(false);
        }
        if self.state == 3 {
            let reason = match self.code {
                1 => "malformed frame",
                2 => "device busy",
                3 => "out-of-order or incomplete transfer",
                4 => "transfer limit exceeded",
                5 => "screen schema rejected",
                6 => "render/allocation failed",
                7 => "transfer timed out",
                8 => "unauthorized",
                9 => "transfer cancelled",
                _ => "invalid error status",
            };
            bail!("device rejected transfer: {reason}");
        }
        Ok(
            self.received == expected.received
                && self.state == if expected.applied { 2 } else { 1 },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const SAMPLE: &[u8] = include_bytes!("../../examples/dashboard.json");

    #[test]
    fn named_apps_validate_lifetimes_and_dismissal() {
        let mut spec = AppSpec {
            id: "agent-1".into(),
            lifetime: Lifetime::Timed,
            seconds: Some(300),
        };
        let document = app_document(SAMPLE, &spec).unwrap();
        assert_eq!(parse_document(&document).unwrap().app, Some(spec.clone()));
        assert!(frames(&remove_document(&spec.id).unwrap(), 11).is_ok());
        for seconds in [None, Some(0), Some(86401)] {
            spec.seconds = seconds;
            assert!(app_document(SAMPLE, &spec).is_err());
        }
        for lifetime in [Lifetime::Activity, Lifetime::Persistent] {
            spec.lifetime = lifetime;
            spec.seconds = Some(1);
            assert!(app_document(SAMPLE, &spec).is_err());
            spec.seconds = None;
            assert!(app_document(SAMPLE, &spec).is_ok());
        }
        for id in ["", "Agent", "1a", "too-long-name", "foo/bar"] {
            assert!(remove_document(id).is_err());
        }
        assert!(frames(br#"{"version":1,"remove":"a","widgets":[]}"#, 1).is_err());
    }

    #[test]
    fn slot_snapshot_correlates_requests_and_rejects_conflicting_state() {
        let mut list = AppList::default();
        let mut bytes = [0; 20];
        bytes[..8].copy_from_slice(&[1, 6, 42, 0, 0, 0, 0, (3 << 3) | 2]);
        bytes[8..13].copy_from_slice(b"agent");
        assert!(list.record(0, 43, &bytes).is_err());
        list.record(0, 42, &bytes).unwrap();
        assert_eq!(list.slots[0], Some(("agent".into(), Lifetime::Timed)));
        assert_eq!(list.current, 3);
        bytes[6] = 1;
        assert!(list.record(1, 42, &bytes).is_err());
        bytes[8..].fill(0);
        bytes[7] = 1 << 3;
        assert!(list.record(1, 42, &bytes).is_err());
        bytes[7] = 3 << 3;
        list.record(1, 42, &bytes).unwrap();
        assert!(list.slots[1].is_none());
    }

    fn document(widget: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "version": 1, "background": "#000000", "widgets": [widget]
        }))
        .unwrap()
    }

    fn text() -> Value {
        json!({"type":"text","x":0,"y":0,"width":480,"height":16,
               "text":"Hello","color":"#fFaA00"})
    }

    #[test]
    fn accepts_example_empty_screen_and_edge_geometry() {
        validate_document(SAMPLE).unwrap();
        validate_document(br##"{"version":1,"background":"#000000","widgets":[]}"##).unwrap();
        validate_document(&document(text())).unwrap();
        validate_document(&document(json!({
            "type":"progress","x":479,"y":479,"width":1,"height":1,
            "value":100,"color":"#ffffff","track":"#000000"
        })))
        .unwrap();
    }

    #[test]
    fn typography_and_finite_motion_preserve_strict_validation() {
        validate_document(include_bytes!("../../examples/attention.json")).unwrap();
        validate_document(include_bytes!("../../examples/waiting.json")).unwrap();
        for size in [12, 16, 20, 24, 32, 40, 48] {
            let mut widget = text();
            widget["font_size"] = json!(size);
            widget["height"] = json!(60);
            widget["align"] = json!("center");
            validate_document(&document(widget)).unwrap();
        }
        for (field, value) in [
            ("font_size", json!(18)),
            ("font_size", json!(null)),
            ("font_size", json!(48)),
            ("align", json!("middle")),
            ("align", json!(null)),
            ("radius", json!(0)),
        ] {
            let mut widget = text();
            widget[field] = value;
            assert!(validate_document(&document(widget)).is_err(), "{field}");
        }
        for (size, too_short) in [(12, 14), (20, 21), (24, 26), (32, 34), (40, 43), (48, 51)] {
            let mut widget = text();
            widget["font_size"] = json!(size);
            widget["height"] = json!(too_short);
            assert!(validate_document(&document(widget.clone())).is_err());
            widget["height"] = json!(too_short + 1);
            validate_document(&document(widget)).unwrap();
        }
        let rect = json!({"type":"rect","x":0,"y":0,"width":12,"height":40,
            "color":"#ffffff","radius":4,
            "motion":{"preset":"pulse","duration_ms":1400,"repeat":3}});
        validate_document(&document(rect.clone())).unwrap();
        let mut continuous = rect.clone();
        continuous["motion"]["repeat"] = json!("until_replaced");
        validate_document(&document(continuous.clone())).unwrap();
        continuous["width"] = json!(65);
        assert!(validate_document(&document(continuous)).is_err());
        for (field, value) in [
            ("radius", json!(33)),
            ("radius", json!(null)),
            ("width", json!(129)),
            ("height", json!(129)),
            ("motion", json!(null)),
            (
                "motion",
                json!({"preset":"blink","duration_ms":1400,"repeat":3}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":999,"repeat":3}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":2001,"repeat":3}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":-1}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":0}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":"forever"}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":4}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":3,"extra":0}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":3,"color_end":null}),
            ),
            (
                "motion",
                json!({"preset":"pulse","duration_ms":1400,"repeat":3,"color_end":"#ggffff"}),
            ),
        ] {
            let mut widget = rect.clone();
            widget[field] = value;
            assert!(validate_document(&document(widget)).is_err(), "{field}");
        }
        for (count, accepted) in [(2, true), (3, false)] {
            let screen =
                json!({"version":1,"background":"#000000","widgets":vec![rect.clone();count]});
            assert_eq!(
                validate_document(&serde_json::to_vec(&screen).unwrap()).is_ok(),
                accepted
            );
        }
        for duplicate in [
            r##"{"type":"text","x":0,"y":0,"width":100,"height":48,"text":"","color":"#ffffff","font_size":48,"font_size":48}"##,
            r##"{"type":"rect","x":0,"y":0,"width":12,"height":40,"color":"#ffffff","radius":4,"radius":4}"##,
            r##"{"type":"rect","x":0,"y":0,"width":12,"height":40,"color":"#ffffff","motion":{"preset":"pulse","duration_ms":1400,"repeat":3,"repeat":3}}"##,
            r##"{"type":"rect","x":0,"y":0,"width":12,"height":40,"color":"#ffffff","motion":{"preset":"pulse","duration_ms":1400,"repeat":3,"color_end":"#000000","color_end":"#ffffff"}}"##,
        ] {
            let raw =
                format!(r##"{{"version":1,"background":"#000000","widgets":[{duplicate}]}}"##);
            assert!(validate_document(raw.as_bytes()).is_err());
        }
    }

    #[test]
    fn rejects_invalid_widget_values_and_unknown_fields() {
        for (field, value) in [
            ("x", json!(480)),
            ("y", json!(-1)),
            ("width", json!(0)),
            ("width", json!(1.5)),
            ("height", json!(15)),
            ("text", json!("line\nbreak")),
            ("text", json!("é")),
            ("text", json!("x".repeat(129))),
            ("color", json!("#12ZZ00")),
            ("color", json!("ffffff")),
            ("unknown", json!(true)),
        ] {
            let mut widget = text();
            widget[field] = value;
            assert!(validate_document(&document(widget)).is_err(), "{field}");
        }
        for value in [json!(-1), json!(101), json!(0.1), json!(true)] {
            assert!(
                validate_document(&document(json!({
                    "type":"progress","x":0,"y":0,"width":480,"height":16,
                    "value":value,"color":"#ffffff","track":"#000000"
                })))
                .is_err()
            );
        }
    }

    #[test]
    fn rejects_positional_structs_and_object_enums_before_framing() {
        let positional = br##"[1,["a","timed",1],"#000000","#FFFFFF",[]]"##;
        let spec = AppSpec {
            id: "a".into(),
            lifetime: Lifetime::Activity,
            seconds: None,
        };
        assert!(app_document(positional, &spec).is_err());
        assert!(validate_update(br#"[1,"a"]"#).is_err());
        for raw in [
            positional.as_slice(),
            br##"{"version":1,"app":["a","timed",1],"background":"#000000","widgets":[]}"##,
            br##"{"version":1,"background":"#000000","widgets":[{"type":"rect","x":0,"y":0,"width":1,"height":1,"color":"#123456","motion":["pulse",1000,1]}]}"##,
            br##"{"version":1,"app":{"id":"a","lifetime":{"activity":null}},"background":"#000000","widgets":[]}"##,
        ] {
            assert!(validate_document(raw).is_err());
            assert!(frames(raw, 1).is_err());
        }
        let mut widget = text();
        widget["text"] = json!(r#"["null"]"#);
        validate_document(&document(widget)).unwrap();
    }

    #[test]
    fn rejects_ambiguous_malformed_or_excessive_json() {
        for raw in [
            r##"{"version":1,"version":1,"background":"#000000","widgets":[]}"##,
            r##"{"version":1,"background":"#000000","background_end":null,"widgets":[]}"##,
            r##"{"version":1,"background":"#000000","background_end":"#12345g","widgets":[]}"##,
            r##"{"version":1,"background":"#000000","background_end":"#000000","background_end":"#ffffff","widgets":[]}"##,
            r##"{"version":1,"background":"#000000","widgets":[]}{}"##,
            r##"{"version":1,"background":"#000000","widgets":[],"extra":0}"##,
            r##"{"version":2,"background":"#000000","widgets":[]}"##,
            r##"{"version":1,"background":"#000000","widgets":[{"type":"text","x":0,"x":1,"y":0,"width":10,"height":16,"text":"","color":"#ffffff"}]}"##,
            r##"{"version":1,"background":"#000000","widgets":[{"type":"rect","type":"rect","x":0,"y":0,"width":1,"height":1,"color":"#ffffff"}]}"##,
            "[[[[[[[[[]]]]]]]]]",
            "",
        ] {
            assert!(validate_document(raw.as_bytes()).is_err(), "{raw}");
        }
        let many = json!({"version":1,"background":"#000000","widgets":vec![text();25]});
        assert!(validate_document(&serde_json::to_vec(&many).unwrap()).is_err());
        assert!(validate_document(&vec![b' '; MAX_DOCUMENT + 1]).is_err());
    }

    #[test]
    fn framing_round_trips_at_minimum_mtu_and_maximum_document() {
        let mut document = SAMPLE.to_vec();
        document.resize(MAX_DOCUMENT, b' ');
        let packets = frames(&document, 0x12345678).unwrap();
        assert_eq!(&packets[0].bytes, &[1, 1, 0x78, 0x56, 0x34, 0x12, 0, 32]);
        let mut assembled = Vec::new();
        for packet in &packets[1..packets.len() - 1] {
            assert!(packet.bytes.len() <= 20);
            assert_eq!(packet.bytes[1], 2);
            assert_eq!(
                usize::from(u16::from_le_bytes([packet.bytes[6], packet.bytes[7]])),
                assembled.len()
            );
            assembled.extend_from_slice(&packet.bytes[8..]);
            assert_eq!(usize::from(packet.expected.received), assembled.len());
        }
        assert_eq!(assembled, document);
        let commit = packets.last().unwrap();
        assert_eq!(commit.bytes[1], 3);
        assert!(commit.expected.applied);
        assert!(frames(SAMPLE, 0).is_err());
    }

    #[test]
    fn success_requires_matching_applied_status_not_receipt() {
        let expected = Expected {
            id: 7,
            received: 100,
            applied: true,
        };
        let mut bytes = [1, 1, 7, 0, 0, 0, 0, 0, 100, 0, 0, 0];
        assert!(
            !Status::parse(&bytes)
                .unwrap()
                .acknowledges(expected)
                .unwrap()
        );
        bytes[1] = 2;
        assert!(
            Status::parse(&bytes)
                .unwrap()
                .acknowledges(expected)
                .unwrap()
        );
        bytes[2] = 8;
        assert!(
            !Status::parse(&bytes)
                .unwrap()
                .acknowledges(expected)
                .unwrap()
        );
        bytes[2] = 7;
        bytes[1] = 3;
        bytes[6] = 6;
        assert!(
            Status::parse(&bytes)
                .unwrap()
                .acknowledges(expected)
                .is_err()
        );
        bytes[6] = 0;
        assert!(Status::parse(&bytes).is_err());
        assert!(Status::parse(&bytes[..8]).is_err());
    }
}
