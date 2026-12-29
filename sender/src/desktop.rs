use super::{discover, list_apps, load_document, send_to};
use crate::bridge::{Bridge, Request, URL};
use anyhow::{Context, Result};
use btleplug::api::Peripheral as _;
use c6_ui::{AppList, AppSpec, Lifetime, app_document, remove_document};
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::Value;
use std::{collections::HashMap, sync::mpsc, time::Instant};

#[path = "studio_style.rs"]
mod studio_style;
use studio_style::primary;

const READY: &str = include_str!("../../examples/waiting.json");
const CLOCK_PREVIEW: &[u8] = include_bytes!("../../design/screens/clock.png");
const TEMPLATES: [(&str, &str); 4] = [
    ("Agent", include_str!("../../examples/attention.json")),
    ("Ready", READY),
    ("Complete", include_str!("../../examples/complete.json")),
    ("Dashboard", include_str!("../../examples/dashboard.json")),
];

#[derive(Clone)]
struct Draft {
    name: &'static str,
    app: AppSpec,
    document: Value,
    paused: Vec<(usize, Value)>,
}

impl Draft {
    fn new(name: &'static str, source: &str) -> Result<Self> {
        c6_ui::validate_document(source.as_bytes())?;
        let mut document: Value = serde_json::from_str(source)?;
        let object = document
            .as_object_mut()
            .context("expected a screen object")?;
        let app = match object.remove("app") {
            Some(app) => serde_json::from_value(app)?,
            None => {
                let (id, lifetime, seconds) = match name {
                    "Agent" => ("agent", Lifetime::Timed, Some(300)),
                    "Dashboard" => ("dashboard", Lifetime::Activity, None),
                    "Complete" => ("complete", Lifetime::Timed, Some(30)),
                    "Ready" => ("my-ready", Lifetime::Persistent, None),
                    _ => ("custom", Lifetime::Persistent, None),
                };
                AppSpec {
                    id: id.into(),
                    lifetime,
                    seconds,
                }
            }
        };
        Ok(Self {
            name,
            app,
            document,
            paused: vec![],
        })
    }

    fn set_motion(&mut self, enabled: bool) {
        let widgets = self.document["widgets"].as_array_mut().unwrap();
        if enabled {
            for (index, motion) in self.paused.drain(..) {
                widgets[index]["motion"] = motion;
            }
        } else {
            for (index, widget) in widgets.iter_mut().enumerate() {
                if let Some(motion) = widget.as_object_mut().unwrap().remove("motion") {
                    self.paused.push((index, motion));
                }
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.heading("Content");
        ui.weak("One line per field · up to 128 printable ASCII characters");
        let mut line = 0;
        let widgets = self.document["widgets"].as_array_mut().unwrap();
        for i in 0..widgets.len() {
            let widget = &mut widgets[i];
            if let Some(Value::String(text)) = widget.get_mut("text") {
                line += 1;
                let label = ui.label(format!("Line {line}"));
                let field = egui::TextEdit::singleline(text)
                    .id_salt((self.name, i))
                    .char_limit(128)
                    .desired_width(f32::INFINITY);
                changed |= ui.add(field).labelled_by(label.id).changed();
            } else if let Some(value) = widget["value"].as_u64() {
                let mut percent = value;
                if ui
                    .add(
                        egui::Slider::new(&mut percent, 0..=100)
                            .suffix("%")
                            .text("Progress"),
                    )
                    .changed()
                {
                    if self.name == "Dashboard" && i > 0 {
                        update_caption(&mut widgets[i - 1], value, percent);
                    }
                    widgets[i]["value"] = percent.into();
                    changed = true;
                }
            }
        }
        let mut enabled = self.paused.is_empty();
        if !enabled || widgets.iter().any(|w| w.get("motion").is_some()) {
            ui.separator();
            if ui
                .checkbox(&mut enabled, "Pulse on preview and display")
                .changed()
            {
                self.set_motion(enabled);
                changed = true;
            }
        }
        ui.separator();
        ui.heading("Solid background");
        let light = [
            ("Coral", "#F19689"),
            ("Mint", "#A6E6C8"),
            ("Sand", "#FFDB99"),
            ("Sky", "#ABCEFF"),
        ];
        let dark = [
            ("Forest", "#151A17"),
            ("Ink", "#101820"),
            ("Plum", "#342037"),
            ("Ocean", "#103D50"),
        ];
        let background = color(self.document["background"].as_str().unwrap());
        let palette = if background.g() > 128 { light } else { dark };
        ui.horizontal_wrapped(|ui| {
            for (name, hex) in palette {
                let selected = self.document["background"] == hex
                    && self.document.get("background_end").is_none();
                let ink = if color(hex).g() > 128 {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                };
                let label = if selected {
                    format!("✓ {name}")
                } else {
                    name.to_owned()
                };
                if ui
                    .add(egui::Button::new(RichText::new(label).color(ink)).fill(color(hex)))
                    .clicked()
                {
                    self.document["background"] = hex.into();
                    self.document
                        .as_object_mut()
                        .unwrap()
                        .remove("background_end");
                    changed = true;
                }
            }
        });
        changed
    }
}

fn update_caption(widget: &mut Value, value: u64, percent: u64) {
    let old = format!("{value}%");
    if let Some(Value::String(text)) = widget.get_mut("text")
        && text.split_whitespace().next_back() == Some(old.as_str())
        && let Some(prefix) = text.strip_suffix(&old)
    {
        *text = format!("{prefix}{percent}%");
    }
}

fn color(value: &str) -> Color32 {
    Color32::from_hex(value).expect("validated screen color")
}

#[derive(Default)]
struct Display {
    list: AppList,
    refreshed: bool,
    saved: HashMap<String, Draft>,
    legacy_preview: Option<String>,
}

impl Display {
    fn refresh(&mut self, list: AppList) {
        if !list.legacy {
            self.legacy_preview = None;
        }
        self.saved
            .retain(|id, _| list.slots.iter().flatten().any(|(name, _)| name == id));
        self.list = list;
        self.refreshed = true;
    }

    fn slot(&self, id: &str) -> Option<usize> {
        self.list
            .slots
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|(name, _)| name == id))
    }

    fn edit(&self, id: &str, lifetime: Lifetime, template: &Draft) -> Draft {
        let local = self.saved.get(id);
        let seconds = (lifetime == Lifetime::Timed)
            .then(|| local.and_then(|draft| draft.app.seconds).unwrap_or(300));
        Draft {
            app: AppSpec {
                id: id.into(),
                lifetime,
                seconds,
            },
            ..local.unwrap_or(template).clone()
        }
    }

    fn applied(&mut self, draft: Draft) -> usize {
        self.refreshed = false;
        let id = draft.app.id.clone();
        // An ACK confirms the app, not its slot. Only Refresh gives device order.
        let slot = self
            .slot(&id)
            .or_else(|| self.list.slots.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                // A full snapshot must be stale if a different ID was accepted.
                *self = Self::default();
                0
            });
        self.list.slots[slot] = Some((id.clone(), draft.app.lifetime));
        self.saved.insert(id, draft);
        slot + 3
    }
}

fn order(display: Option<&Display>) -> Vec<usize> {
    let Some(display) = display else {
        return vec![0, 1];
    };
    let mut order = vec![1];
    if display.list.legacy {
        order.push(2);
    }
    for (slot, entry) in display.list.slots.iter().enumerate() {
        if entry.is_some() {
            order.push(slot + 3);
        }
    }
    order
}

enum Update {
    Devices(Vec<String>),
    Refreshed(String, AppList),
    Applied {
        device: String,
        draft: Draft,
        from_api: bool,
    },
    Legacy(String, String),
    Removed(String, String),
}

impl Update {
    fn from_request(device: String, document: &[u8]) -> Result<Self> {
        let value: Value = serde_json::from_slice(document)?;
        if let Some(name) = value["remove"].as_str() {
            return Ok(Self::Removed(device, name.to_owned()));
        }
        let source = std::str::from_utf8(document)?;
        if value.get("app").is_none() {
            return Ok(Self::Legacy(device, source.to_owned()));
        }
        Ok(Self::Applied {
            device,
            draft: Draft::new("Custom", source)?,
            from_api: true,
        })
    }
}

struct Studio {
    drafts: Vec<Draft>,
    draft: usize,
    editing: bool,
    started: Instant,
    devices: Vec<String>,
    selected: String,
    displays: HashMap<String, Display>,
    replacement: Option<Draft>,
    focus: usize,
    pause_preview: bool,
    scanning: bool,
    status: String,
    pending: Option<mpsc::Receiver<Result<Update>>>,
    bridge: Option<Bridge>,
}

pub fn launch() -> Result<()> {
    let icon = image::load_from_memory(include_bytes!("../C6Studio.png"))
        .context("load C6 Studio icon")?
        .into_rgba8();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(egui::IconData {
                width: icon.width(),
                height: icon.height(),
                rgba: icon.into_raw(),
            })
            .with_inner_size([1020., 760.])
            .with_min_inner_size([740., 570.]),
        ..Default::default()
    };
    let mut studio = Studio::new()?;
    eframe::run_native(
        "C6 Studio",
        options,
        Box::new(move |cc| {
            studio_style::install(&cc.egui_ctx);
            studio.start_api(&cc.egui_ctx);
            Ok(Box::new(studio))
        }),
    )
    .map_err(|e| anyhow::anyhow!("start C6 Studio: {e}"))
}

impl Studio {
    fn preview_time(&self) -> f64 {
        if self.pause_preview {
            0.
        } else {
            self.started.elapsed().as_secs_f64()
        }
    }

    fn new() -> Result<Self> {
        Ok(Self {
            drafts: TEMPLATES
                .into_iter()
                .map(|(name, source)| Draft::new(name, source))
                .collect::<Result<_>>()?,
            draft: 0,
            editing: false,
            started: Instant::now(),
            devices: vec![],
            selected: String::new(),
            displays: HashMap::new(),
            replacement: None,
            focus: 0,
            pause_preview: false,
            scanning: false,
            status: "Browse offline or scan for a nearby display.".into(),
            pending: None,
            bridge: None,
        })
    }

    fn run(
        &mut self,
        ctx: &egui::Context,
        task: impl Future<Output = Result<Update>> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let ctx = ctx.clone();
        tokio::spawn(async move {
            let _ = tx.send(task.await);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        self.status = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => "Bluetooth task stopped unexpectedly.".into(),
            Ok(Err(e)) => format!("Bluetooth error: {e:#}"),
            Ok(Ok(Update::Refreshed(id, list))) => {
                self.focus = list.current.max(1);
                self.displays.entry(id).or_default().refresh(list);
                "Display verified. Clock synced and active apps refreshed.".into()
            }
            Ok(Ok(Update::Applied {
                device,
                draft,
                from_api,
            })) => {
                self.focus = self.displays.entry(device).or_default().applied(draft);
                if !from_api {
                    self.editing = false;
                    self.replacement = None;
                }
                if !self.editing {
                    self.started = Instant::now();
                }
                "App confirmed. Refresh for device order and current app.".into()
            }
            Ok(Ok(Update::Legacy(id, source))) => {
                let display = self.displays.entry(id).or_default();
                display.list.legacy = true;
                display.legacy_preview = Some(source);
                display.refreshed = false;
                self.focus = 2;
                if !self.editing {
                    self.started = Instant::now();
                }
                "Remote screen confirmed. Refresh for the latest device snapshot.".into()
            }
            Ok(Ok(Update::Removed(id, name))) => {
                let display = self.displays.entry(id).or_default();
                if let Some(slot) = display.slot(&name) {
                    display.list.slots[slot] = None;
                }
                display.saved.remove(&name);
                display.refreshed = false;
                self.focus = 1;
                format!("Removed {name}. Refresh for the latest device snapshot.")
            }
            Ok(Ok(Update::Devices(ids))) => {
                self.devices = ids;
                if !self.devices.contains(&self.selected) {
                    self.selected.clear();
                    self.focus = 0;
                }
                if self.devices.is_empty() {
                    "No displays found. Check power and Bluetooth permissions, then scan again."
                        .into()
                } else if !self.selected.is_empty() {
                    "Selected display found again. Refresh to check active apps.".into()
                } else if self.devices.len() == 1 {
                    "One display found. Select it to pair or verify access.".into()
                } else {
                    format!(
                        "{} displays found. Choose one by device ID.",
                        self.devices.len()
                    )
                }
            }
        };
        self.pending = None;
        self.scanning = false;
    }

    fn verified(&self) -> bool {
        self.displays.contains_key(&self.selected)
    }

    fn post(&mut self, ctx: &egui::Context, request: Request) {
        if self.pending.is_some() {
            request.finish(Err("busy".into()));
            return;
        }
        if !self.verified() {
            request.finish(Err("display not ready".into()));
            return;
        }
        let device = self.selected.clone();
        self.status = "Local API · Waiting for display confirmation…".into();
        self.run(ctx, async move {
            let result = async {
                let update = Update::from_request(device.clone(), &request.document)?;
                send_to(&device, &request.document).await?;
                Ok(update)
            }
            .await;
            request.finish(result.as_ref().map(|_| ()).map_err(|e| format!("{e:#}")));
            result
        });
    }

    fn start_api(&mut self, ctx: &egui::Context) {
        match Bridge::start(ctx.clone()) {
            Ok(bridge) => {
                self.bridge = Some(bridge);
                self.status =
                    "Local API started. Any local app can update a verified display.".into();
            }
            Err(e) => self.status = format!("Local API error: {e:#}"),
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let id = self.selected.clone();
        self.status = if self.verified() {
            "Reading active apps…".into()
        } else {
            "Verifying access… Enter the display's six-digit code in the system Bluetooth prompt if asked.".into()
        };
        self.run(ctx, async move {
            Ok(Update::Refreshed(id.clone(), list_apps(&id).await?))
        });
    }

    fn local_api(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if !self.selected.is_empty() && !self.verified() {
                if ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("Pair / verify"))
                    .clicked()
                {
                    self.refresh(ui.ctx());
                }
                ui.label("First use: enter the display code in the system Bluetooth prompt.");
            }
            if self.bridge.is_some() {
                if ui
                    .button("Stop local API")
                    .on_hover_text("A send already in progress will finish.")
                    .clicked()
                {
                    self.bridge = None;
                    self.status = if self.pending.is_some() {
                        "Local API stopped. The current Bluetooth operation will finish.".into()
                    } else {
                        "Local API stopped.".into()
                    };
                    return;
                }
                ui.monospace(URL);
                ui.label(if self.verified() {
                    "Open to all local apps"
                } else {
                    "Waiting for verified display"
                });
            } else if ui.button("Start local API").clicked() {
                self.start_api(ui.ctx());
            }
        });
    }

    fn connection(&mut self, ui: &mut Ui) -> (egui::Rect, egui::Rect) {
        ui.horizontal(|ui| {
            ui.set_height(40.);
            studio_style::brand(ui);
            ui.add_space(4.);
            ui.separator();
            ui.strong("Bluetooth");
            let label = if self.scanning {
                "Searching nearby…".to_owned()
            } else if self.selected.is_empty() {
                match self.devices.len() {
                    0 => "No display selected".to_owned(),
                    n => format!("Choose display ({n})"),
                }
            } else {
                let suffix = self
                    .selected
                    .get(self.selected.len().saturating_sub(8)..)
                    .unwrap_or(&self.selected);
                format!("C6-Remote-UI  ·  {suffix}")
            };
            let combo = ui.add_enabled_ui(!self.devices.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("display")
                    .width(224.)
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        for id in &self.devices {
                            if ui
                                .selectable_value(&mut self.selected, id.clone(), id)
                                .changed()
                            {
                                self.focus = usize::from(self.displays.contains_key(id));
                                if self.replacement.take().is_some() {
                                    self.editing = false;
                                }
                                self.status =
                                    "Display selected. Verify access or refresh active apps."
                                        .into();
                            }
                        }
                    })
                    .response
                    .on_hover_text(if self.selected.is_empty() {
                        "Scan and choose a display by its full ID."
                    } else {
                        &self.selected
                    })
                    .rect
            });
            let scan = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let action = if self.scanning {
                    "Scanning…"
                } else if self.devices.is_empty() {
                    "Scan for displays"
                } else {
                    "Scan again"
                };
                let button = primary(ui, action);
                if button.clicked() {
                    self.scanning = true;
                    self.status =
                        "Looking for C6-Remote-UI. Keep your display powered on and nearby.".into();
                    self.run(ui.ctx(), async {
                        Ok(Update::Devices(
                            discover()
                                .await?
                                .iter()
                                .map(|(_, p)| p.id().to_string())
                                .collect(),
                        ))
                    });
                }
                button.rect
            });
            (combo.inner, scan.inner)
        })
        .inner
    }

    fn connection_bar(
        &mut self,
        ctx: &egui::Context,
    ) -> egui::InnerResponse<(egui::Rect, egui::Rect)> {
        egui::TopBottomPanel::top("connection")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                egui::Frame::new()
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.spacing_mut().interact_size.y = 32.;
                        let controls =
                            ui.add_enabled_ui(self.pending.is_none(), |ui| self.connection(ui));
                        self.local_api(ui);
                        ui.horizontal_wrapped(|ui| {
                            if self.pending.is_some() {
                                ui.spinner();
                            } else if self.selected.is_empty() {
                                studio_style::chip(ui, "Offline");
                            } else if self.verified() {
                                studio_style::chip(ui, "Verified");
                            } else {
                                studio_style::chip(ui, "Selected");
                            }
                            if self.status.starts_with("Bluetooth error:")
                                || self.status.starts_with("Local API error:")
                                || self.status.starts_with("Could not import:")
                            {
                                ui.colored_label(ui.visuals().error_fg_color, &self.status);
                            } else {
                                ui.weak(&self.status);
                            }
                        });
                        controls.inner
                    })
                    .inner
            })
    }

    fn overview(&mut self, ui: &mut Ui) {
        let mut refresh = false;
        let mut remove = None;
        ui.horizontal(|ui| {
            ui.heading("Active Apps");
            refresh = ui
                .add_enabled(!self.selected.is_empty(), egui::Button::new("Refresh"))
                .on_hover_text("Read apps from the display and sync its clock.")
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, "+ New app").clicked() {
                    self.editing = true;
                    self.replacement = None;
                    self.started = Instant::now();
                }
            });
        });
        let apps = order(self.displays.get(&self.selected));
        ui.weak(match self.displays.get(&self.selected) {
            None if self.selected.is_empty() => {
                "Offline examples · Select a display and refresh to see its apps."
            }
            None => "Offline examples · Refresh to sync the clock and read active apps.",
            Some(d) if d.refreshed => {
                "Device snapshot · Not live. Refresh to check changes or expiry."
            }
            Some(_) => "Local snapshot · Refresh for device order, current app and expiry changes.",
        });
        ui.add_space(6.);
        studio_style::card().show(ui, |ui| self.carousel(ui, &apps));
        ui.add_space(6.);
        let display = self.displays.get(&self.selected);
        studio_style::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (row, &index) in apps.iter().enumerate() {
                if row > 0 {
                    ui.separator();
                }
                let (name, detail, named) = match index {
                    0 => ("Ready", "Onboarding · Until clock sync", None),
                    1 => ("Clock", "Built in · Permanent", None),
                    2 => ("Remote", "Legacy screen", None),
                    _ => {
                        let d = display.unwrap();
                        let (id, mode) = d.list.slots[index - 3].as_ref().unwrap();
                        let detail = match mode {
                            Lifetime::Timed => "Timed · Time left unavailable",
                            Lifetime::Activity => "Activity",
                            Lifetime::Persistent => "Persistent",
                        };
                        (id.as_str(), detail, Some((d, *mode)))
                    }
                };
                ui.horizontal(|ui| {
                    if ui.add_sized([120., 30.], egui::Button::selectable(self.focus == index, name))
                        .on_hover_text("Preview locally without switching the display")
                        .clicked()
                    {
                        self.focus = index;
                    }
                    studio_style::chip(ui, detail);
                    if display.is_some_and(|d| d.refreshed && d.list.current == index) {
                        ui.weak("Shown at refresh");
                    }
                    if let Some((d, mode)) = named {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let action = if mode == Lifetime::Activity { "End" } else { "Remove" };
                            if ui.button(RichText::new(action).color(ui.visuals().error_fg_color)).on_hover_text(format!("{action} {name} on this display")).clicked() {
                                remove = Some(name.to_owned());
                            }
                            let saved = d.saved.contains_key(name);
                            if ui.button(if saved { "Edit" } else { "Replace" }).clicked() {
                                self.replacement = Some(d.edit(name, mode, &self.drafts[self.draft]));
                                self.editing = true;
                                self.started = Instant::now();
                                self.status = if saved {
                                    format!("Editing the last local copy of {name}. The device may have newer content.")
                                } else {
                                    format!("Replacing {name} from a template. Device contents cannot be downloaded.")
                                };
                            }
                        });
                    }
                });
            }
        });
        if refresh {
            self.refresh(ui.ctx());
        } else if let Some(name) = remove {
            let id = self.selected.clone();
            self.status = format!("Removing {name}…");
            self.run(ui.ctx(), async move {
                send_to(&id, &remove_document(&name)?).await?;
                Ok(Update::Removed(id, name))
            });
        }
    }

    fn carousel(&mut self, ui: &mut Ui, apps: &[usize]) {
        let display = self.displays.get(&self.selected);
        let position = apps
            .iter()
            .position(|&index| index == self.focus)
            .unwrap_or(0);
        self.focus = apps[position];
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.strong("Swipe preview");
            ui.weak(format!("{} of {}", position + 1, apps.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut self.pause_preview, "Pause preview motion");
            });
        });
        let center = (ui.available_width() * 0.39)
            .min((ui.ctx().screen_rect().height() - 475.).clamp(184., 340.))
            .floor();
        let side = (center * 0.55).max(128.).floor();
        let gap = ((ui.available_width() - center - 2. * side - 60.) / 2.).clamp(8., 48.);
        let mut next = self.focus;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), center + 84.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let sides = if apps.len() == 1 {
                    0.
                } else {
                    2. * (side + 20. + gap)
                };
                ui.add_space(((ui.available_width() - center - sides - 20.) / 2.).max(0.));
                let cards = [
                    (
                        apps[(position + apps.len() - 1) % apps.len()],
                        side,
                        "Swipe right →",
                    ),
                    (self.focus, center, ""),
                    (apps[(position + 1) % apps.len()], side, "← Swipe left"),
                ];
                let visible = if apps.len() == 1 {
                    &cards[1..2]
                } else {
                    &cards[..]
                };
                for &(index, width, gesture) in visible {
                    let (name, source, detail) = match index {
                        0 => ("Ready", Some(READY.to_owned()), "Until clock sync"),
                        1 => ("Clock", None, "Permanent · Example"),
                        2 => (
                            "Remote",
                            display.unwrap().legacy_preview.clone(),
                            "Legacy screen",
                        ),
                        _ => {
                            let d = display.unwrap();
                            let (id, mode) = d.list.slots[index - 3].as_ref().unwrap();
                            let lifetime = match mode {
                                Lifetime::Timed => "Timed",
                                Lifetime::Activity => "Activity",
                                Lifetime::Persistent => "Persistent",
                            };
                            let source = d.saved.get(id).map(|draft| draft.document.to_string());
                            (id.as_str(), source, lifetime)
                        }
                    };
                    let focused = index == self.focus;
                    ui.allocate_ui_with_layout(
                        egui::vec2(width + 20., width + 84.),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            let device = studio_style::device(ui, width, focused, |ui| {
                                if index == 1 {
                                    let id = egui::Id::new("clock-preview");
                                    let texture = ui
                                        .ctx()
                                        .data_mut(|data| data.get_temp::<egui::TextureHandle>(id))
                                        .unwrap_or_else(|| {
                                            let pixels = image::load_from_memory(CLOCK_PREVIEW)
                                                .expect("bundled clock PNG")
                                                .to_rgb8();
                                            let image =
                                                egui::ColorImage::from_rgb([480, 480], &pixels);
                                            let texture = ui.ctx().load_texture(
                                                "clock",
                                                image,
                                                Default::default(),
                                            );
                                            ui.ctx().data_mut(|data| {
                                                data.insert_temp(id, texture.clone())
                                            });
                                            texture
                                        });
                                    ui.image((texture.id(), egui::Vec2::splat(width)));
                                } else if let Some(source) = source {
                                    if let Err(e) = c6_ui::preview::draw(
                                        ui,
                                        source.as_bytes(),
                                        self.preview_time(),
                                    ) {
                                        ui.colored_label(
                                            ui.visuals().error_fg_color,
                                            format!("{e:#}"),
                                        );
                                    }
                                } else {
                                    ui.allocate_ui_with_layout(
                                        egui::Vec2::splat(width),
                                        egui::Layout::centered_and_justified(
                                            egui::Direction::TopDown,
                                        ),
                                        |ui| {
                                            ui.colored_label(Color32::WHITE, "Preview unavailable");
                                        },
                                    );
                                }
                            });
                            if focused {
                                ui.heading(name);
                                studio_style::chip(ui, detail);
                            } else {
                                ui.strong(name);
                                let target = device
                                    .response
                                    .interact(egui::Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(format!("Preview {name}"));
                                if target.has_focus() || target.hovered() {
                                    ui.painter().rect_stroke(
                                        target.rect.expand(2.),
                                        16,
                                        (2., studio_style::ACCENT),
                                        egui::StrokeKind::Outside,
                                    );
                                }
                                if ui
                                    .button(gesture)
                                    .on_hover_text(format!("Preview {name}"))
                                    .clicked()
                                    || target.clicked()
                                {
                                    next = index;
                                }
                            }
                        },
                    );
                }
            },
        );
        ui.vertical_centered(|ui| {
            ui.weak("Local previews only · Named apps show the last local send. Browsing doesn’t switch the display.");
        });
        self.focus = next;
    }

    fn editor(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("← Active Apps").clicked() {
                self.editing = false;
                self.replacement = None;
            }
            ui.heading("App editor");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut self.pause_preview, "Pause preview motion");
            });
        });
        ui.add_space(10.);
        ui.columns(2, |columns| {
            let mut settings = studio_style::card().begin(&mut columns[1]);
            let ui = &mut settings.content_ui;
            ui.heading("Templates");
            ui.horizontal_wrapped(|ui| {
                for (index, draft) in self.drafts.iter().enumerate() {
                    let selected = self
                        .replacement
                        .as_ref()
                        .map_or(self.draft == index, |d| d.name == draft.name);
                    let label = if selected {
                        format!("✓ {}", draft.name)
                    } else {
                        draft.name.to_owned()
                    };
                    let button = egui::Button::new(RichText::new(label).strong())
                        .selected(selected)
                        .min_size(egui::vec2(90., 42.));
                    if ui.add(button).clicked() && !selected {
                        if let Some(current) = &mut self.replacement {
                            *current = Draft {
                                app: current.app.clone(),
                                ..draft.clone()
                            };
                        } else {
                            self.draft = index;
                        }
                        self.started = Instant::now();
                    }
                }
            });
            ui.add_space(8.);
            let time = self.preview_time();
            let draft = self
                .replacement
                .as_mut()
                .unwrap_or(&mut self.drafts[self.draft]);
            ui.horizontal(|ui| {
                let label = ui.strong("App ID");
                ui.add(egui::TextEdit::singleline(&mut draft.app.id).desired_width(148.))
                    .labelled_by(label.id);
            });
            ui.weak("1–12 characters · Start with a–z, then a–z, 0–9, _ or -");
            ui.strong("Lifetime");
            ui.horizontal_wrapped(|ui| {
                for mode in [Lifetime::Persistent, Lifetime::Timed, Lifetime::Activity] {
                    if ui
                        .selectable_value(&mut draft.app.lifetime, mode, format!("{mode:?}"))
                        .changed()
                    {
                        draft.app.seconds = (mode == Lifetime::Timed).then_some(300);
                    }
                }
            });
            match draft.app.lifetime {
                Lifetime::Timed => {
                    ui.horizontal(|ui| {
                        ui.label("Expire after");
                        ui.add(
                            egui::DragValue::new(draft.app.seconds.as_mut().unwrap())
                                .range(1..=86400)
                                .suffix(" s"),
                        );
                        ui.weak("1 s – 24 h");
                    });
                }
                Lifetime::Persistent => {
                    ui.label("Keep on the display until explicitly removed.");
                }
                Lifetime::Activity => {
                    ui.label("End from Active Apps when the activity finishes.");
                }
            }
            ui.separator();
            if draft.controls(ui) {
                self.started = Instant::now();
            }
            ui.add_space(10.);
            ui.weak("Custom screen? Drop a screen file into this window.");
            let json = draft.document.to_string();
            settings.end(&mut columns[1]);
            let mut preview = studio_style::card().begin(&mut columns[0]);
            let ui = &mut preview.content_ui;
            ui.heading("Draft preview");
            ui.weak("480 × 480 · Approximate fonts");
            ui.add_space(5.);
            let width = (ui.available_width() - 20.).min(480.);
            let result = ui.vertical_centered(|ui| {
                studio_style::device(ui, width, true, |ui| {
                    c6_ui::preview::draw(ui, json.as_bytes(), time)
                })
                .inner
            });
            ui.add_space(5.);
            match result
                .inner
                .and_then(|_| app_document(json.as_bytes(), &draft.app))
            {
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Cannot send: {e:#}"));
                }
                Ok(bytes) => {
                    let existing = self
                        .displays
                        .get(&self.selected)
                        .is_some_and(|d| d.slot(&draft.app.id).is_some());
                    ui.label(if existing {
                        "This ID is in the snapshot. Change it to add a separate app."
                    } else {
                        "Up to four named apps. Sending to the same ID replaces its content."
                    });
                    let action = if existing { "Update app" } else { "Send app" };
                    if ui
                        .add_enabled_ui(!self.selected.is_empty(), |ui| primary(ui, action))
                        .inner
                        .clicked()
                    {
                        let id = self.selected.clone();
                        let sent = draft.clone();
                        self.status = "Connecting and sending… Waiting for confirmation.".into();
                        self.run(ui.ctx(), async move {
                            send_to(&id, &bytes).await?;
                            Ok(Update::Applied {
                                device: id,
                                draft: sent,
                                from_api: false,
                            })
                        });
                    }
                    if self.selected.is_empty() {
                        ui.weak("Scan and choose a display to send.");
                    }
                }
            }
            preview.end(&mut columns[0]);
        });
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        if let Some(request) = self.bridge.as_mut().and_then(Bridge::try_recv) {
            self.post(ctx, request);
        }
        if self.pending.is_none()
            && let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone())
        {
            match load_document(&path).and_then(|b| Draft::new("Custom", std::str::from_utf8(&b)?))
            {
                Ok(draft) => {
                    self.drafts.truncate(TEMPLATES.len());
                    self.draft = self.drafts.len();
                    self.drafts.push(draft);
                    self.replacement = None;
                    self.editing = true;
                    self.started = Instant::now();
                    self.status = format!("Loaded {}. Nothing sent.", path.display());
                }
                Err(e) => self.status = format!("Could not import: {e:#}"),
            }
        }
        self.connection_bar(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().interact_size.y = 30.;
            ui.spacing_mut().item_spacing.y = 7.;
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Frame::new().inner_margin(14).show(ui, |ui| {
                    ui.add_enabled_ui(self.pending.is_none(), |ui| {
                        if self.editing {
                            self.editor(ui);
                        } else {
                            self.overview(ui);
                        }
                    });
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_preserves_focus_only_for_the_same_display() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        studio.focus = 1;
        for (id, selected, focus) in [("A", "A", 1), ("B", "", 0)] {
            let (tx, rx) = mpsc::channel();
            studio.pending = Some(rx);
            studio.scanning = true;
            tx.send(Ok(Update::Devices(vec![id.into()]))).unwrap();
            studio.poll();
            assert!(!studio.scanning);
            assert_eq!((studio.selected.as_str(), studio.focus), (selected, focus));
        }
    }

    fn complete(studio: &mut Studio, result: Result<Update>) {
        let (tx, rx) = mpsc::channel();
        studio.pending = Some(rx);
        tx.send(result).unwrap();
        studio.poll();
    }

    #[test]
    fn api_requires_confirmed_access_to_the_selected_display() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        complete(&mut studio, Err(anyhow::anyhow!("pairing cancelled")));
        assert!(!studio.verified());
        complete(
            &mut studio,
            Ok(Update::Refreshed("A".into(), AppList::default())),
        );
        assert!(studio.verified());
        studio.selected = "B".into();
        assert!(!studio.verified());
    }

    #[test]
    fn api_updates_preview_only_on_confirmation_and_preserves_editor() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        studio.editing = true;
        studio.replacement = Some(studio.drafts[0].clone());
        let app = AppSpec {
            id: "build".into(),
            lifetime: Lifetime::Timed,
            seconds: Some(42),
        };
        let bytes = app_document(READY.as_bytes(), &app).unwrap();
        let update = Update::from_request(studio.selected.clone(), &bytes).unwrap();
        complete(&mut studio, Err(anyhow::anyhow!("no ACK")));
        assert!(studio.displays.is_empty());
        complete(&mut studio, Ok(update));
        assert_eq!(studio.displays["A"].saved["build"].app, app);
        assert_eq!(studio.focus, 3);
        let remove = remove_document("build").unwrap();
        complete(&mut studio, Update::from_request("A".into(), &remove));
        assert_eq!(order(studio.displays.get("A")), [1]);
        assert!(studio.editing);
        assert_eq!(studio.replacement.unwrap().app.id, "agent");
    }

    #[test]
    fn unnamed_api_screen_stays_legacy_until_absent_from_snapshot() {
        let mut studio = Studio::new().unwrap();
        complete(
            &mut studio,
            Update::from_request("A".into(), READY.as_bytes()),
        );
        let display = &studio.displays["A"];
        assert_eq!(display.legacy_preview.as_deref(), Some(READY));
        assert_eq!(order(Some(display)), [1, 2]);
        assert_eq!(studio.focus, 2);
        complete(
            &mut studio,
            Ok(Update::Refreshed("A".into(), AppList::default())),
        );
        assert!(studio.displays["A"].legacy_preview.is_none());
    }

    #[test]
    fn confirmed_apps_are_per_display_and_refresh_reconciles_sparse_slots() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        assert_eq!(order(None), [0, 1]);
        for index in [0, 3, 0] {
            let draft = studio.drafts[index].clone();
            complete(
                &mut studio,
                Ok(Update::Applied {
                    device: "A".into(),
                    draft,
                    from_api: false,
                }),
            );
        }
        assert_eq!(order(studio.displays.get("A")), [1, 3, 4]);
        assert_eq!(studio.focus, 3);
        complete(&mut studio, Err(anyhow::anyhow!("timeout")));
        assert_eq!(studio.displays["A"].saved.len(), 2);
        let list = AppList {
            legacy: true,
            current: 6,
            slots: [
                None,
                Some(("build".into(), Lifetime::Activity)),
                None,
                Some(("agent".into(), Lifetime::Timed)),
            ],
        };
        complete(&mut studio, Ok(Update::Refreshed("A".into(), list)));
        assert_eq!(order(studio.displays.get("A")), [1, 2, 4, 6]);
        assert_eq!(studio.focus, 6);
        assert!(!studio.displays["A"].saved.contains_key("dashboard"));
        complete(&mut studio, Ok(Update::Removed("A".into(), "agent".into())));
        assert_eq!(order(studio.displays.get("A")), [1, 2, 4]);
        assert!(studio.displays["A"].saved.is_empty());
        assert_eq!(order(studio.displays.get("B")), [0, 1]);
    }

    #[test]
    fn import_rejects_positional_screen_without_panicking() {
        assert!(Draft::new("Custom", r##"[1,["a","timed",1],"#000000","#FFFFFF",[]]"##).is_err());
    }

    #[test]
    fn import_preserves_named_app_metadata_and_visual_edits() {
        let app = AppSpec {
            id: "review-2".into(),
            lifetime: Lifetime::Timed,
            seconds: Some(77),
        };
        let json = app_document(READY.as_bytes(), &app).unwrap();
        let mut draft = Draft::new("Custom", std::str::from_utf8(&json).unwrap()).unwrap();
        assert_eq!(draft.app, app);
        draft.document["background"] = "#103D50".into();
        draft.app.seconds = Some(58);
        let edited = app_document(draft.document.to_string().as_bytes(), &draft.app).unwrap();
        let value: Value = serde_json::from_slice(&edited).unwrap();
        assert_eq!(value["background"], "#103D50");
        assert_eq!(value["app"]["seconds"], 58);
        assert_eq!(value["app"]["id"], "review-2");
    }

    #[test]
    fn replacing_an_external_app_keeps_its_identity_and_allows_a_new_lifetime() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        let list = AppList {
            current: 4,
            slots: [None, Some(("build".into(), Lifetime::Activity)), None, None],
            ..Default::default()
        };
        complete(&mut studio, Ok(Update::Refreshed("A".into(), list)));
        let ctx = egui::Context::default();
        studio_style::install(&ctx);
        let click = |studio: &mut Studio, label: &str| {
            let mut events = vec![];
            for frame in 0..3 {
                let input = egui::RawInput {
                    events,
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if studio.editing {
                            studio.editor(ui);
                        } else {
                            studio.overview(ui);
                        }
                    });
                });
                if frame == 2 {
                    break;
                }
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|item| match &item.shape {
                        egui::Shape::Text(text) if text.galley.text() == label => {
                            Some(text.visual_bounding_rect().center())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"));
                events = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: frame == 0,
                        modifiers: egui::Modifiers::NONE,
                    },
                ];
            }
        };
        click(&mut studio, "Replace");
        assert_eq!(
            studio.replacement.as_ref().unwrap().app.lifetime,
            Lifetime::Activity
        );
        click(&mut studio, "Dashboard");
        click(&mut studio, "Timed");
        let draft = studio.replacement.unwrap();
        assert_eq!(draft.name, "Dashboard");
        assert_eq!(draft.app.id, "build");
        assert_eq!(draft.app.seconds, Some(300));
    }

    #[test]
    fn motion_toggle_round_trips_custom_screen_without_losing_edits() {
        let source = TEMPLATES[0]
            .1
            .replacen('{', r##"{"background_end":"#FFAA99","##, 1);
        let mut draft = Draft::new("Custom", &source).unwrap();
        let mut expected = draft.document.clone();
        draft.set_motion(false);
        assert!(draft.document["widgets"][0].get("motion").is_none());
        c6_ui::validate_document(draft.document.to_string().as_bytes()).unwrap();
        draft.document["widgets"][3]["text"] = "Hello".into();
        draft.set_motion(true);
        expected["widgets"][3]["text"] = "Hello".into();
        assert_eq!(draft.document, expected);
    }

    #[test]
    fn dashboard_tracks_progress_unless_caption_was_changed() {
        let mut caption = serde_json::json!({"text":"Build progress: 72%"});
        update_caption(&mut caption, 72, 100);
        assert_eq!(caption["text"], "Build progress: 100%");
        caption["text"] = "Target: 95%".into();
        update_caption(&mut caption, 100, 0);
        assert_eq!(caption["text"], "Target: 95%");
    }

    #[test]
    fn carousel_centers_the_device_and_keeps_neighbors_in_view_on_resize() {
        let mut studio = Studio::new().unwrap();
        let ctx = egui::Context::default();
        studio_style::install(&ctx);
        for (width, height) in [(740., 570.), (1020., 760.), (740., 960.), (1600., 900.)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                studio.connection_bar(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(14)
                            .show(ui, |ui| studio.overview(ui));
                    });
                });
            });
            let devices = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == studio_style::INK && rect.rect.width() > 100. =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(devices.len(), 3);
            let [left, center, right] = devices[..] else {
                unreachable!()
            };
            assert!(
                (center.center().x - screen.center().x).abs() < 2.,
                "{screen:?}: {devices:?}"
            );
            assert!(
                devices.iter().all(|r| screen.contains_rect(*r)),
                "{screen:?}: {devices:?}"
            );
            assert!(left.right() < center.left() && center.right() < right.left());
        }
    }

    #[test]
    fn narrow_window_fits_overview_and_preserves_drafts_on_render() {
        let mut studio = Studio::new().unwrap();
        assert_eq!(image::load_from_memory(CLOCK_PREVIEW).unwrap().width(), 480);
        let ctx = egui::Context::default();
        studio_style::install(&ctx);
        for view in 0..=TEMPLATES.len() + 2 {
            let uuid = "AB123456-789A-4BCD-8EF0-123456789ABC";
            studio.scanning = view == 1;
            studio.pending = studio.scanning.then(|| mpsc::channel().1);
            if view >= 2 {
                studio.devices = vec![uuid.into()];
                studio.selected = uuid.into();
            }
            studio.editing = (1..=TEMPLATES.len()).contains(&view);
            studio.draft = if studio.editing { view - 1 } else { 0 };
            if view > TEMPLATES.len() {
                let mut list = AppList {
                    current: 1,
                    ..Default::default()
                };
                if view == TEMPLATES.len() + 2 {
                    list.legacy = true;
                    list.current = 5;
                    list.slots[2] = Some(("review-12345".into(), Lifetime::Timed));
                }
                complete(&mut studio, Ok(Update::Refreshed(uuid.into(), list)));
            }
            let original = studio.drafts[studio.draft].document.clone();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(740., 570.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let bar = studio.connection_bar(ctx);
                let bounds = bar.response.rect.intersect(ctx.screen_rect()).shrink(14.);
                let (combo, scan) = bar.inner;
                assert!(
                    bounds.contains_rect(combo) && bounds.contains_rect(scan),
                    "view {view}: {bounds:?}, combo {combo:?}, scan {scan:?}"
                );
                assert!(
                    combo.right() < scan.left(),
                    "view {view}: {combo:?} overlaps {scan:?}"
                );
                assert!(scan.width() >= 158. && scan.height() >= 38.);
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(ui.available_width() - 28.);
                    let available = ui.available_width();
                    if studio.editing {
                        studio.editor(ui);
                    } else {
                        studio.overview(ui);
                    }
                    assert!(
                        ui.min_rect().width() <= available + 1.,
                        "view {view}: {:?}",
                        ui.min_rect()
                    );
                });
            });
            assert_eq!(studio.drafts[studio.draft].document, original);
        }
    }
}
