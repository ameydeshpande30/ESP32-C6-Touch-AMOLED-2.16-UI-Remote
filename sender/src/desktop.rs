use super::{discover, load_document, send_to};
use anyhow::Result;
use btleplug::api::Peripheral as _;
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::Value;
use std::{collections::HashMap, sync::mpsc, time::Instant};

const READY: &str = include_str!("../../examples/waiting.json");
const CLOCK_PREVIEW: &str = r##"{"version":1,"background":"#151A17","widgets":[
    {"type":"text","x":24,"y":146,"width":432,"height":28,"font_size":20,"align":"center","text":"LOCAL TIME","color":"#D6ED87"},
    {"type":"text","x":24,"y":214,"width":432,"height":56,"font_size":48,"align":"center","text":"14:35","color":"#F2F5ED"}
]}"##;
const TEMPLATES: [(&str, &str); 3] = [
    ("Agent", include_str!("../../examples/attention.json")),
    ("Ready", READY),
    ("Dashboard", include_str!("../../examples/dashboard.json")),
];
const ACCENT: Color32 = Color32::from_rgb(26, 87, 166);

struct Draft {
    name: &'static str,
    document: Value,
    paused: Vec<(usize, Value)>,
}

impl Draft {
    fn new(name: &'static str, source: &str) -> Result<Self> {
        c6_ui::validate_document(source.as_bytes())?;
        Ok(Self {
            name,
            document: serde_json::from_str(source)?,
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
        ui.label("One line per field · up to 128 printable ASCII characters");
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

struct Sent {
    name: &'static str,
    json: String,
}

enum Update {
    Devices(Vec<String>),
    Applied(String, Sent),
}

struct Studio {
    drafts: Vec<Draft>,
    draft: usize,
    editing: bool,
    started: Instant,
    devices: Vec<String>,
    selected: String,
    sent: HashMap<String, Sent>,
    focus: usize,
    pause_preview: bool,
    status: String,
    pending: Option<mpsc::Receiver<Result<Update>>>,
}

pub fn launch() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1020., 760.])
            .with_min_inner_size([740., 570.]),
        ..Default::default()
    };
    let studio = Studio::new()?;
    eframe::run_native(
        "C6 Studio",
        options,
        Box::new(move |_| Ok(Box::new(studio))),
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

    fn neighbors(&self) -> (usize, usize) {
        let count = if self.sent.contains_key(&self.selected) {
            3
        } else {
            2
        };
        ((self.focus + count - 1) % count, (self.focus + 1) % count)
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
            sent: HashMap::new(),
            focus: 0,
            pause_preview: false,
            status: "Browse offline or scan for a nearby display.".into(),
            pending: None,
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
            Ok(Ok(Update::Applied(id, sent))) => {
                self.sent.insert(id, sent);
                self.focus = 2;
                self.editing = false;
                self.started = Instant::now();
                "Screen applied. The display confirmed this send.".into()
            }
            Ok(Ok(Update::Devices(ids))) => {
                self.devices = ids;
                if self.devices.is_empty() {
                    "No displays found. Check power and Bluetooth permissions, then scan again."
                        .into()
                } else {
                    "Choose a display to send a screen.".into()
                }
            }
        };
        self.pending = None;
    }

    fn connection(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("C6 Studio");
            ui.add_space(18.);
            if ui.button("Scan for displays").clicked() {
                self.selected.clear();
                self.focus = 0;
                self.devices.clear();
                self.status = "Scanning for Bluetooth displays…".into();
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
            ui.add_enabled_ui(!self.devices.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("display")
                    .width(320.)
                    .selected_text(if self.selected.is_empty() {
                        "Choose display"
                    } else {
                        &self.selected
                    })
                    .show_ui(ui, |ui| {
                        for id in &self.devices {
                            if ui
                                .selectable_value(&mut self.selected, id.clone(), id)
                                .changed()
                            {
                                self.focus = 0;
                                self.status =
                                    "Display selected. Bluetooth connects only when you send."
                                        .into();
                            }
                        }
                    });
            });
        });
    }

    fn overview(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Device apps");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.checkbox(&mut self.pause_preview, "Pause preview motion");
            });
        });
        ui.label("Local preview only · The display’s current app is unknown. Clock shows an example time.");
        let remote = self.sent.get(&self.selected);
        let (previous, next_app) = self.neighbors();
        let center = (ui.available_width() * 0.42)
            .min(360.)
            .min((ui.available_height() - 215.).max(230.));
        let side = ((ui.available_width() - center - 110.) / 2.).min(center * 0.58);
        ui.add_space(12.);
        let mut next = self.focus;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), center + 112.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add_space(((ui.available_width() - center - 2. * side - 86.) / 2.).max(0.));
                for (index, width, gesture) in [
                    (previous, side, "Swipe right →"),
                    (self.focus, center, "Local preview"),
                    (next_app, side, "← Swipe left"),
                ] {
                    let (name, source, detail) = match index {
                        0 => ("Ready", READY, "Built in"),
                        1 => ("Clock", CLOCK_PREVIEW, "Built in · Example"),
                        _ => {
                            let sent = remote.unwrap();
                            (sent.name, sent.json.as_str(), "Last confirmed send")
                        }
                    };
                    let mut frame = egui::Frame::group(ui.style())
                        .inner_margin(10)
                        .corner_radius(14);
                    if index == self.focus {
                        frame = frame.stroke((2., ui.visuals().hyperlink_color));
                    }
                    let card = frame.show(ui, |ui| {
                        ui.set_width(width);
                        ui.vertical_centered(|ui| {
                            if index == self.focus {
                                ui.strong(gesture);
                            } else if ui
                                .button(gesture)
                                .on_hover_text(format!("Preview {name}"))
                                .clicked()
                            {
                                next = index;
                            }
                            if let Err(e) =
                                c6_ui::preview::draw(ui, source.as_bytes(), self.preview_time())
                            {
                                ui.colored_label(ui.visuals().error_fg_color, format!("{e:#}"));
                            }
                            ui.heading(name);
                            ui.label(detail);
                        });
                    });
                    if index != self.focus && card.response.interact(egui::Sense::click()).clicked()
                    {
                        next = index;
                    }
                }
            },
        );
        self.focus = next;
        ui.add_space(12.);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if primary(ui, "Edit remote screen").clicked() {
                self.editing = true;
                self.started = Instant::now();
            }
            if let Some(sent) = remote {
                ui.label(format!(
                    "Remote screen: {} · Last confirmed here this session",
                    sent.name
                ));
            } else {
                ui.label(
                    "No confirmed send here this session. The first send adds a remote screen.",
                );
            }
        });
        ui.label("Sending again replaces the remote screen. Browsing never changes the display.");
    }

    fn editor(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("← Device apps").clicked() {
                self.editing = false;
            }
            ui.heading("Remote screen");
            ui.checkbox(&mut self.pause_preview, "Pause preview motion");
        });
        ui.add_space(10.);
        ui.columns(2, |columns| {
            let ui = &mut columns[1];
            ui.heading("Template");
            ui.horizontal_wrapped(|ui| {
                for (index, draft) in self.drafts.iter().enumerate() {
                    let label = if self.draft == index {
                        format!("✓ {}", draft.name)
                    } else {
                        draft.name.to_owned()
                    };
                    let button = egui::Button::new(RichText::new(label).strong())
                        .selected(self.draft == index)
                        .min_size(egui::vec2(90., 42.));
                    if ui.add(button).clicked() {
                        self.draft = index;
                        self.started = Instant::now();
                    }
                }
            });
            ui.add_space(8.);
            let draft = &mut self.drafts[self.draft];
            if draft.controls(ui) {
                self.started = Instant::now();
            }
            ui.add_space(10.);
            ui.label("Custom screen? Drop a screen file into this window.");
            let json = draft.document.to_string();
            let name = draft.name;
            let ui = &mut columns[0];
            ui.heading("Draft preview");
            ui.label("480 × 480 · Approximate fonts");
            match c6_ui::preview::draw(ui, json.as_bytes(), self.preview_time()) {
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, format!("Cannot send: {e:#}"));
                }
                Ok(()) => {
                    ui.label("Sending replaces the display’s only remote screen.");
                    if ui
                        .add_enabled_ui(!self.selected.is_empty(), |ui| primary(ui, "Send screen"))
                        .inner
                        .clicked()
                    {
                        let id = self.selected.clone();
                        self.status = "Connecting and sending… Waiting for confirmation.".into();
                        self.run(ui.ctx(), async move {
                            send_to(&id, json.as_bytes()).await?;
                            Ok(Update::Applied(id, Sent { name, json }))
                        });
                    }
                    if self.selected.is_empty() {
                        ui.label("Scan and choose a display to send.");
                    }
                }
            }
        });
    }
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
            .fill(ACCENT)
            .min_size(egui::vec2(158., 38.)),
    )
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        if self.pending.is_none()
            && let Some(path) = ctx.input(|i| i.raw.dropped_files.first()?.path.clone())
        {
            match load_document(&path).and_then(|b| Draft::new("Custom", std::str::from_utf8(&b)?))
            {
                Ok(draft) => {
                    self.drafts.truncate(TEMPLATES.len());
                    self.draft = self.drafts.len();
                    self.drafts.push(draft);
                    self.editing = true;
                    self.started = Instant::now();
                    self.status = format!("Loaded {}. Nothing sent.", path.display());
                }
                Err(e) => self.status = format!("Could not import: {e:#}"),
            }
        }
        egui::TopBottomPanel::top("connection").show(ctx, |ui| {
            ui.add_space(10.);
            ui.spacing_mut().interact_size.y = 32.;
            ui.add_enabled_ui(self.pending.is_none(), |ui| self.connection(ui));
            ui.horizontal_wrapped(|ui| {
                if self.pending.is_some() {
                    ui.spinner();
                }
                ui.label(&self.status);
            });
            ui.add_space(6.);
        });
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
    fn confirmed_slot_is_per_display_and_replaced_only_on_success() {
        let mut studio = Studio::new().unwrap();
        studio.selected = "A".into();
        assert_eq!(studio.neighbors(), (1, 1));
        for (name, source) in TEMPLATES {
            let (tx, rx) = mpsc::channel();
            studio.pending = Some(rx);
            let sent = Sent {
                name,
                json: source.into(),
            };
            tx.send(Ok(Update::Applied("A".into(), sent))).unwrap();
            studio.poll();
            assert_eq!(studio.sent.len(), 1);
            assert_eq!(studio.sent["A"].json, source);
            assert_eq!(studio.focus, 2);
            assert_eq!(studio.neighbors(), (1, 0));
            studio.focus = 0;
            assert_eq!(studio.neighbors(), (2, 1));
            studio.focus = 1;
            assert_eq!(studio.neighbors(), (0, 2));
        }
        let (tx, rx) = mpsc::channel();
        studio.pending = Some(rx);
        tx.send(Err(anyhow::anyhow!("timeout"))).unwrap();
        studio.poll();
        assert_eq!(studio.sent["A"].name, "Dashboard");
        studio.selected = "B".into();
        assert_eq!(studio.neighbors(), (0, 0));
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
    fn narrow_window_fits_overview_and_preserves_drafts_on_render() {
        let mut studio = Studio::new().unwrap();
        c6_ui::validate_document(CLOCK_PREVIEW.as_bytes()).unwrap();
        let ctx = egui::Context::default();
        for view in 0..=TEMPLATES.len() {
            studio.editing = view > 0;
            studio.draft = view.saturating_sub(1);
            let original = studio.drafts[studio.draft].document.clone();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(740., 570.),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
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
