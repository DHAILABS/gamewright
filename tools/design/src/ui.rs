use crate::model::Document;
use eframe::egui::{self, *};
use gw_design_link::*;
use std::{io, sync::mpsc, time::Instant};
mod art;
mod canvas;
mod catalog;
mod catalog_order;
mod edit;
mod files;
mod notes;
mod panels;
mod picture;
mod place;
mod preview;
mod unlocks;
mod zone;

const PAGE: Color32 = rgb(17, 20, 26);
const PANEL: Color32 = rgb(25, 29, 37);
const SURFACE: Color32 = rgb(34, 39, 49);
const STROKE: Color32 = rgb(52, 59, 72);
const WHITE: Color32 = rgb(236, 239, 246);
const MUTED: Color32 = rgb(154, 165, 184);
const ACCENT: Color32 = rgb(255, 180, 103);
const MINT: Color32 = rgb(108, 219, 188);
const ERROR: Color32 = rgb(255, 130, 123);
const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}
fn label(id: &str) -> String {
    if id == "@spawn" {
        return "Spawn".into();
    }
    let mut text = id.replace('_', " ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase()
    }
    text
}
fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.).color(MUTED)
}
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(9.);
    ui.label(RichText::new(text).strong().size(11.5).color(MUTED));
    ui.add_space(3.);
}
fn button(ui: &mut Ui, text: impl Into<String>, active: bool) -> Response {
    ui.add(
        Button::new(
            RichText::new(text)
                .color(if active { PAGE } else { WHITE })
                .size(14.)
                .strong(),
        )
        .corner_radius(6)
        .stroke(Stroke::NONE)
        .fill(if active { ACCENT } else { SURFACE })
        .min_size(vec2(0., 32.)),
    )
}
fn panel() -> Frame {
    Frame::new().fill(PANEL).inner_margin(16)
}
fn configure(ctx: &Context) {
    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.));
    style.spacing.item_spacing = vec2(8., 7.);
    style.spacing.button_padding = vec2(11., 6.);
    style.spacing.interact_size.y = 28.;
    let v = &mut style.visuals;
    v.dark_mode = true;
    v.override_text_color = Some(WHITE);
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = PAGE;
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, STROKE);
    v.widgets.hovered.bg_stroke = Stroke::new(1_f32, MUTED);
    v.widgets.active.bg_stroke = Stroke::new(1_f32, ACCENT);
    v.selection.bg_fill = rgb(89, 67, 49);
    v.selection.stroke = Stroke::new(1_f32, ACCENT);
    ctx.set_style(style);
}

pub fn run() -> anyhow::Result<()> {
    if let Some(out) = std::env::var_os("GW_DESIGN_PICTURE") {
        return picture::run(out.into());
    }
    let opts = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1340., 820.])
            .with_min_inner_size([960., 620.]),
        // The editor's GL setup is X11 only. The game renderer's winit also
        // builds Wayland, which winit would otherwise pick on a Wayland desktop.
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            builder.with_x11();
        })),
        ..Default::default()
    };
    eframe::run_native(
        "Gamewright Design Mode",
        opts,
        Box::new(|cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(Editor::new(cc.egui_ctx.clone())))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(PartialEq, Copy, Clone)]
enum Drawer {
    Flags,
    Versions,
    Tests,
}
#[derive(PartialEq, Copy, Clone)]
enum Dialog {
    Progression,
    Save,
    Close,
    Reload,
}

enum Answer {
    Project(Document),
    Reply(Reply),
}

struct Editor {
    opening: world_viewer::waiting::Progress,
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<Answer>,
    doc: Option<Document>,
    busy: Option<Instant>,
    notice: String,
    problem: bool,
    drawer: Option<Drawer>,
    dialog: Option<Dialog>,
    grant_plan: Option<Result<Parts, String>>,
    case: String,
    results: Vec<Checkpoint>,
    summary: String,
    search: String,
    reveal: bool,
    flag: String,
    canvas: canvas::Canvas,
    map: zone::ZoneView,
    art: art::Browser,
    zone: bool,
    collection: Option<String>,
    last_selection: std::collections::BTreeMap<Option<String>, String>,
    editing: Option<Id>,
    close: bool,
    browser: Option<files::Browser>,
    /// The place open in the place view, kept while other views show.
    place: Option<place::PlaceView>,
    placing: bool,
}
impl Editor {
    fn new(ctx: Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let (out, answers) = mpsc::channel();
        let opening = world_viewer::waiting::Progress::new();
        opening.title("Opening Design Mode");
        opening.step("Reading the project");
        let progress = opening.clone();
        let errors = out.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            while let Ok(req) = rx.recv() {
                if let Err(e) = send_request(&mut io::stdout().lock(), &req) {
                    let _ = errors.send(Answer::Reply(Reply::Error(e.to_string())));
                    repaint.request_repaint();
                    break;
                }
            }
        });
        // Keep reading even when the editor is idle. The host owns the write
        // end of this pipe, so EOF also covers an abruptly killed launcher.
        std::thread::spawn(move || {
            let mut reader = io::stdin().lock();
            loop {
                match receive_reply(&mut reader) {
                    Ok(None) => std::process::exit(0),
                    Ok(Some(reply)) => {
                        let answer = match reply {
                            Reply::Project(project) => {
                                progress.step("Preparing the catalog");
                                match Document::new(*project) {
                                    Ok(doc) => Answer::Project(doc),
                                    Err(e) => Answer::Reply(Reply::Error(e)),
                                }
                            }
                            other => Answer::Reply(other),
                        };
                        if out.send(answer).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        eprintln!("Design Mode lost its host: {e}");
                        std::process::exit(1);
                    }
                }
                ctx.request_repaint();
            }
        });
        let mut editor = Self {
            opening,
            tx,
            rx: answers,
            doc: None,
            busy: None,
            notice: String::new(),
            problem: false,
            drawer: None,
            dialog: None,
            grant_plan: None,
            case: String::new(),
            results: vec![],
            summary: String::new(),
            search: String::new(),
            reveal: false,
            flag: String::new(),
            canvas: Default::default(),
            map: Default::default(),
            art: Default::default(),
            zone: false,
            collection: None,
            last_selection: Default::default(),
            editing: None,
            close: false,
            browser: None,
            place: None,
            placing: false,
        };
        editor.send(Request::Open);
        editor
    }
    fn send(&mut self, req: Request) {
        if self.busy.is_some() {
            return;
        }
        if self.tx.send(req).is_err() {
            self.error("Game disconnected".into());
            return;
        }
        self.busy = Some(Instant::now());
    }
    fn error(&mut self, msg: String) {
        self.notice = msg;
        self.problem = true;
    }
    fn edited(&mut self, result: Result<(), String>) {
        self.results.clear();
        self.editing = None;
        self.problem = false;
        self.notice.clear();
        if let Err(e) = result {
            self.error(e);
        }
    }
    fn poll(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            let elapsed = self
                .busy
                .take()
                .map(|s| s.elapsed().as_millis())
                .unwrap_or(0);
            self.problem = false;
            match reply {
                Answer::Project(mut d) => {
                    if !d.project.cases.contains(&self.case) {
                        self.case = d
                            .project
                            .cases
                            .iter()
                            .find(|c| *c == "Standard")
                            .or(d.project.cases.first())
                            .cloned()
                            .unwrap_or_default();
                    }

                    if let Some(old) = &self.doc {
                        d.select(&old.selected, false)
                    }
                    if self
                        .doc
                        .as_ref()
                        .is_none_or(|old| old.project.source != d.project.source)
                    {
                        self.map = Default::default();
                        self.last_selection.clear();
                        self.canvas = Default::default();
                        self.drawer = None;
                        self.zone = d.project.zone;
                        self.collection = None;
                        if (!d.project.zone || !d.project.cases.is_empty())
                            && let Some(kind) = catalog::current(&d).or_else(|| catalog::first(&d))
                        {
                            self.switch(&mut d, Some(kind), false);
                        }
                        // A focused record with a place opens on the place.
                        if let Some(i) = d
                            .project
                            .places
                            .iter()
                            .position(|p| p.record == d.project.focus)
                        {
                            self.place = None;
                            self.show_place(&d, i);
                        }
                    }
                    self.art.notes.clear();
                    self.art.preview = None;
                    let offered = self
                        .place
                        .as_ref()
                        .and_then(|v| d.project.places.iter().find(|p| v.matches(p)).cloned());
                    match (&mut self.place, offered) {
                        (Some(view), Some(p)) => view.rename(&p),
                        _ => {
                            self.place = None;
                            self.placing = false;
                        }
                    }
                    self.doc = Some(d);
                    self.notice = format!("Synced in {elapsed} ms");
                    self.summary.clear();
                    self.results.clear();
                    self.search.clear();
                    self.flag.clear();
                    self.editing = None;
                }
                Answer::Reply(reply) => match reply {
                    Reply::Project(_) => unreachable!("projects are prepared on the link worker"),
                    Reply::Notice(msg) => self.notice = msg,
                    Reply::Selection(id) => {
                        if let Some(doc) = &mut self.doc
                            && doc.draft.parts.contains_key(&id)
                        {
                            doc.select(&id, false);
                            self.collection = catalog::current(doc);
                            self.zone = self.collection.is_none() && doc.project.zone;
                            self.map.focus(&doc.draft.parts[&id]);
                            self.search.clear();
                            self.notice = format!("Selected {id} from game");
                        } else {
                            self.error(format!("{id} is not in this draft"));
                        }
                    }
                    Reply::Restored(draft) => {
                        if let Some(doc) = &mut self.doc {
                            let result = doc.update(draft, false);
                            self.edited(result);
                            if !self.problem {
                                self.notice =
                                    "Restored to draft. Save to create a revision.".into();
                            }
                        }
                    }
                    Reply::Report(results) => {
                        self.notice = format!("{} checkpoints in {elapsed} ms", results.len());
                        self.results = results;
                        self.drawer = Some(Drawer::Tests);
                    }
                    Reply::Error(e) => self.error(e),
                },
            }
        }
    }
    fn history(&mut self, doc: &mut Document, redo: bool) {
        if redo {
            doc.redo()
        } else {
            doc.undo()
        }
        self.follow(doc);
        self.edited(Ok(()));
    }
    fn copy(&mut self, ctx: &Context, doc: &Document) {
        ctx.copy_text(doc.copy());
        self.problem = false;
        self.notice = "Copied selection. Paste into a compatible game with Ctrl+V.".into();
    }
    fn test(&mut self, doc: &Document) {
        if self.case.is_empty() && doc.project.walk {
            self.send(Request::Walk {
                revision: doc.project.revision.clone(),
                parts: doc.draft.parts.clone(),
            });
        } else if !self.case.is_empty() {
            self.send(Request::Playtest {
                revision: doc.project.revision.clone(),
                parts: doc.draft.parts.clone(),
                case: self.case.clone(),
            });
        }
    }
}

impl eframe::App for Editor {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll();
        let waiting = if self.doc.is_none() && !self.problem {
            Some(self.opening.snapshot())
        } else if self.placing
            && self.dialog.is_none()
            && !ctx.input(|i| i.viewport().close_requested())
        {
            // Let the normal close path protect unsaved work during a read.
            self.place.as_mut().and_then(|view| view.opening(ctx))
        } else {
            None
        };
        if let Some(snapshot) = waiting {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                world_viewer::waiting::egui(ui, &snapshot);
            });
            return;
        }
        let Some(mut doc) = self.doc.take() else {
            CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.label(&self.notice);
                });
            });
            return;
        };
        if ctx.input(|i| i.viewport().close_requested())
            && !self.close
            && (self.unsaved(&doc) || self.busy.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Close);
        }
        if self.browser.is_none()
            && self.dialog.is_none()
            && self.busy.is_none()
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S))
            && self.unsaved(&doc)
        {
            self.prepare_save(&mut doc);
        }
        if !self.placing
            && self.browser.is_none()
            && self.dialog.is_none()
            && self.busy.is_none()
            && !ctx.wants_keyboard_input()
        {
            let clipboard = ctx.input(|i| {
                i.events
                    .iter()
                    .find(|ev| matches!(ev, Event::Copy | Event::Paste(_)))
                    .cloned()
            });
            match clipboard {
                Some(Event::Copy) if self.has_selection(&doc) => self.copy(ctx, &doc),
                Some(Event::Paste(text)) => {
                    self.edited(doc.paste(&text));
                    self.follow(&doc);
                    self.canvas = Default::default();
                }
                _ => {}
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)) {
                self.history(&mut doc, true)
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.history(&mut doc, false)
            }
            if self.has_selection(&doc)
                && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D))
            {
                self.edited(doc.duplicate());
            }
            if self.has_selection(&doc) && ctx.input(|i| i.key_pressed(Key::Delete)) {
                self.edited(doc.delete());
            }
            if ctx.input(|i| i.key_pressed(Key::F5)) {
                self.test(&doc);
            }
        }
        let enabled = self.browser.is_none() && self.busy.is_none() && self.dialog.is_none();
        TopBottomPanel::top("header")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(18, 0)),
            )
            .exact_height(64.)
            .show(ctx, |ui| {
                ui.add_enabled_ui(enabled, |ui| self.header(ui, &mut doc));
            });
        TopBottomPanel::bottom("status")
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(16, 0)),
            )
            .exact_height(39.)
            .show(ctx, |ui| {
                ui.add_enabled_ui(enabled, |ui| self.status(ui, &doc));
            });
        self.repair_view(&mut doc);
        if doc.project.zone || catalog::first(&doc).is_some() {
            TopBottomPanel::top("navigation")
                .exact_height(50.)
                .frame(
                    Frame::new()
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(16, 0)),
                )
                .show(ctx, |ui| {
                    ui.add_enabled_ui(enabled, |ui| self.navigation(ui, &mut doc));
                });
        }
        SidePanel::left("library")
            .resizable(false)
            .exact_width(if self.collection.is_some() || self.placing {
                252.
            } else {
                214.
            })
            .frame(panel())
            .show(ctx, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    if self.placing
                        && let Some(view) = &mut self.place
                    {
                        view.list(ui);
                    } else if self.collection.as_deref() == Some(art::KIND) {
                        self.art_library(ui, &doc);
                    } else if let Some(kind) = self.collection.clone() {
                        self.catalog_list(ui, &mut doc, &kind);
                    } else {
                        self.library(ui, &mut doc);
                    }
                });
            });
        self.repair_view(&mut doc);
        SidePanel::right("inspect")
            .resizable(false)
            .exact_width(if self.collection.as_deref() == Some(art::KIND) {
                360.
            } else {
                290.
            })
            .frame(panel())
            .show(ctx, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    if self.placing
                        && let Some(view) = &mut self.place
                    {
                        view.inspector(ui);
                    } else if self.collection.as_deref() == Some(art::KIND) {
                        self.art_inspector(ui, &mut doc);
                    } else if self.collection.is_some() {
                        self.usage(ui, &mut doc);
                    } else {
                        self.inspector(ui, &mut doc);
                    }
                });
            });
        if let Some(tab) = self.drawer {
            TopBottomPanel::bottom("activity")
                .resizable(true)
                .default_height(224.)
                .height_range(155. ..=340.)
                .frame(panel())
                .show(ctx, |ui| {
                    ui.add_enabled_ui(enabled, |ui| self.activity(ui, &mut doc, tab));
                });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(PAGE))
            .show(ctx, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    if self.placing
                        && let Some(view) = &mut self.place
                    {
                        view.show(ui);
                        return;
                    }
                    if let Some(kind) = self.collection.clone() {
                        if kind == art::KIND {
                            self.gallery(ui, &mut doc);
                        } else {
                            self.sheet(ui, &mut doc, &kind);
                        }
                        return;
                    }
                    let action = if self.zone {
                        self.map.show(ui, &mut doc)
                    } else {
                        self.canvas.show(ui, &mut doc)
                    };
                    if let Some(res) = action {
                        self.edited(res);
                    }
                });
            });
        if self.busy.is_none() {
            self.modal(ctx, &mut doc);
            if let Some(browser) = &mut self.browser
                && let Some(request) = browser.show(ctx)
            {
                self.browser = None;
                if let Some(req) = request {
                    self.send(req);
                }
            }
        }
        self.doc = Some(doc);
    }
}

#[test]
fn idle_editor_exits_on_host_eof() -> anyhow::Result<()> {
    use std::{env, io::Write, process::Stdio, time::Duration};
    if env::var_os("GW_TEST_IDLE_EDITOR").is_some() {
        let _editor = Editor::new(Context::default());
        std::thread::sleep(Duration::from_secs(5));
        anyhow::bail!("editor survived host disconnect");
    }
    let mut child = std::process::Command::new(env::current_exe()?)
        .args(["--exact", "ui::idle_editor_exits_on_host_eof"])
        .env("GW_TEST_IDLE_EDITOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    // Reply to Open, then close the pipe without another request.
    writeln!(child.stdin.take().unwrap(), r#"[1,{{"Notice":"ready"}}]"#)?;
    assert!(child.wait()?.success());
    Ok(())
}
