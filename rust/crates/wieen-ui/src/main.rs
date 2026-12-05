//! wieen-ui — the Wieen injector interface, in Rust (egui).
//!
//! Phantom-style single window: a code editor, a scripts sidebar, the
//! console floor, and the attach/launch/execute controls.  It talks to the
//! real backend: EXECUTE writes the buffer to a temp file and runs the
//! `wieen run` binary; LAUNCH starts Sober through the python launcher.

use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

use eframe::egui;

const ACCENT: egui::Color32 = egui::Color32::from_rgb(0xd9, 0x77, 0x57);
const ACCENT_HI: egui::Color32 = egui::Color32::from_rgb(0xed, 0xa0, 0x7f);
const BG: egui::Color32 = egui::Color32::from_rgb(0x14, 0x13, 0x11);
const PANEL: egui::Color32 = egui::Color32::from_rgb(0x1f, 0x1d, 0x1b);
const TEXT: egui::Color32 = egui::Color32::from_rgb(0xed, 0xe9, 0xe0);
const DIM: egui::Color32 = egui::Color32::from_rgb(0xb9, 0xad, 0x9a);
const FAINT: egui::Color32 = egui::Color32::from_rgb(0x8f, 0x89, 0x7d);
const OK: egui::Color32 = egui::Color32::from_rgb(0x9f, 0xd4, 0x9a);
const ERR: egui::Color32 = egui::Color32::from_rgb(0xe0, 0x8a, 0x72);

fn repo() -> PathBuf {
    // Prefer an explicit override (used by the .desktop launcher), then the
    // location of this binary: <repo>/rust/target/release/wieen-ui, and only
    // then the build-time path.
    if let Ok(p) = std::env::var("WIEEN_REPO") {
        return PathBuf::from(p);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(r) = exe.parent().and_then(|p| p.parent())
            .and_then(|p| p.parent()).and_then(|p| p.parent())
        {
            let r = r.to_path_buf();
            if r.join("examples").is_dir() || r.join("src/cli/wieen.py").exists() {
                return r;
            }
        }
    }
    // crates/wieen-ui -> crates -> rust -> repo root
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent().and_then(|p| p.parent()).and_then(|p| p.parent())
        .map(PathBuf::from).unwrap_or_default()
}

fn cli_bin() -> PathBuf { repo().join("rust/target/release/wieen") }

fn wieen_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".var/app/org.vinegarhq.Sober/data/wieen")
}

fn agent_path() -> PathBuf { wieen_dir().join("wieen_agent.so") }

const APP_ID: &str = "org.vinegarhq.Sober";

fn socket_path() -> PathBuf {
    if let Ok(p) = std::env::var("WIEEN_SOCKET") { return PathBuf::from(p); }
    wieen_dir().join("wieen.sock")
}

type ExecResult = Result<String, String>;

struct App {
    code: String,
    current: String,
    current_path: Option<PathBuf>,
    log: Vec<(egui::Color32, String)>,
    busy: bool,
    rx: Option<Receiver<ExecResult>>,
    scripts: Vec<(String, PathBuf)>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style(&cc.egui_ctx);
        let scripts = collect_scripts();
        let first = scripts.first().cloned();
        let code = first.as_ref()
            .and_then(|(_, p)| std::fs::read_to_string(p).ok())
            .unwrap_or_else(|| "-- wieen\nprint(\"hello from\", game.PlaceId)\n".to_string());
        Self {
            code,
            current: first.as_ref().map(|(_, p)| p.file_name().unwrap().to_string_lossy().to_string())
                .unwrap_or_else(|| "untitled.luau".into()),
            current_path: first.map(|(_, p)| p),
            log: vec![(FAINT, "система готова".into())],
            busy: false,
            rx: None,
            scripts,
        }
    }

    fn say(&mut self, color: egui::Color32, text: impl Into<String>) {
        let t = text.into();
        if !t.trim().is_empty() {
            for line in t.lines() { self.log.push((color, line.to_string())); }
        }
    }

    fn execute(&mut self) {
        if self.busy { return; }
        if self.code.trim().is_empty() { self.say(ERR, "скрипт пуст"); return; }
        let tmp = std::env::temp_dir().join("wieen_ui_run.luau");
        if let Err(e) = std::fs::write(&tmp, &self.code) {
            self.say(ERR, format!("не записать скрипт: {e}")); return;
        }
        self.busy = true;
        self.say(DIM, format!("» выполнение {}", self.current));
        let (tx, rx) = channel();
        let cli = cli_bin();
        std::thread::spawn(move || {
            let out = Command::new(&cli).arg("run").arg(&tmp).output();
            let res = match out {
                Ok(o) => {
                    let mut s = String::from_utf8_lossy(&o.stdout).to_string();
                    s.push_str(&String::from_utf8_lossy(&o.stderr));
                    if o.status.success() { Ok(s) } else { Err(s) }
                }
                Err(e) => Err(format!("не запустить wieen: {e}")),
            };
            let _ = tx.send(res);
        });
        self.rx = Some(rx);
    }

    fn launch(&mut self) {
        if !agent_path().exists() {
            self.say(ERR, "агент не установлен (make deploy)");
            return;
        }
        let mut cmd = Command::new("flatpak");
        cmd.arg("run");
        for (k, v) in std::env::vars() {
            if k.starts_with("WIEEN_") && k != "WIEEN_SOCKET" {
                cmd.arg(format!("--env={k}={v}"));
            }
        }
        cmd.arg(APP_ID);
        match cmd.spawn() {
            Ok(_) => self.say(DIM, "запуск Sober…"),
            Err(e) => self.say(ERR, format!("не запустить flatpak: {e}")),
        }
    }

    fn save(&mut self) {
        let path = self.current_path.clone()
            .unwrap_or_else(|| repo().join("examples").join(&self.current));
        match std::fs::write(&path, &self.code) {
            Ok(_) => {
                self.current_path = Some(path.clone());
                self.say(OK, format!("+ сохранён {}", path.display()));
            }
            Err(e) => self.say(ERR, format!("не сохранить: {e}")),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                self.busy = false;
                match res {
                    Ok(s) => self.say(OK, if s.trim().is_empty() { "готово" } else { &s }),
                    Err(s) => self.say(ERR, if s.trim().is_empty() { "ошибка" } else { &s }),
                }
                self.rx = None;
            } else {
                ctx.request_repaint();
            }
        }
    }
}

fn collect_scripts() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for sub in ["examples", "scripts"] {
        let d = repo().join(sub);
        let mut entries: Vec<PathBuf> = std::fs::read_dir(&d)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        entries.sort();
        for p in entries {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext != "luau" && ext != "lua" { continue; }
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
            if seen.insert(name.clone()) { out.push((name, p)); }
        }
    }
    out
}

fn style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = PANEL;
    v.faint_bg_color = PANEL;
    v.override_text_color = Some(TEXT);
    v.widgets.inactive.bg_fill = PANEL;
    v.widgets.inactive.weak_bg_fill = PANEL;
    v.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(0x2c, 0x28, 0x24);
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    v.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT_HI);
    ctx.set_visuals(v);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 8.0);
    ctx.set_style(style);
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);

        let attached = socket_path().exists();
        if ctx.input(|i| i.key_pressed(egui::Key::Enter) && (i.modifiers.command || i.modifiers.ctrl))
            && !self.busy && attached
        {
            self.execute();
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("✻").size(20.0).color(ACCENT));
                ui.label(egui::RichText::new("WIEEN").size(20.0).strong().color(TEXT));
                ui.add_space(10.0);
                let (dot, word, col) = if attached {
                    ("●", "подключено", OK)
                } else {
                    ("●", "не подключено", FAINT)
                };
                ui.label(egui::RichText::new(format!("{dot} {word}")).color(col));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(&self.current).color(FAINT));
                });
            });
            ui.add_space(4.0);
        });

        egui::SidePanel::right("scripts").default_width(224.0).resizable(true).min_width(160.0).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("СКРИПТЫ").size(11.0).color(FAINT));
            ui.add_space(4.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let names: Vec<(String, PathBuf)> = self.scripts.clone();
                for (name, path) in names {
                    if ui.add_sized([ui.available_width(), 30.0],
                        egui::Button::new(egui::RichText::new(&name).color(TEXT))
                            .fill(PANEL)).clicked()
                    {
                        match std::fs::read_to_string(&path) {
                            Ok(t) => {
                                self.code = t;
                                self.current_path = Some(path.clone());
                                self.current = path.file_name().unwrap().to_string_lossy().to_string();
                                self.say(DIM, format!("+ загружен {name}"));
                            }
                            Err(e) => self.say(ERR, format!("не читается {name}: {e}")),
                        }
                    }
                }
            });
        });

        egui::TopBottomPanel::bottom("console").resizable(true)
            .default_height(150.0).show(ctx, |ui| {
            ui.add_space(2.0);
            ui.label(egui::RichText::new("КОНСОЛЬ").size(11.0).color(FAINT));
            egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                for (c, line) in &self.log {
                    ui.label(egui::RichText::new(line).monospace().color(*c));
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let avail = ui.available_size();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_sized([avail.x, avail.y - 52.0],
                    egui::TextEdit::multiline(&mut self.code).code_editor()
                        .desired_width(f32::INFINITY)
                        .hint_text("-- wieen"));
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if self.busy {
                    ui.spinner();
                    ui.label(egui::RichText::new("выполняется…").color(DIM));
                } else {
                    ui.label(egui::RichText::new(" ").color(FAINT));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(egui::RichText::new("CLEAR").color(DIM)).fill(PANEL)).clicked() {
                        self.code.clear();
                    }
                    let ex = egui::Button::new(egui::RichText::new("EXECUTE").strong().color(egui::Color32::WHITE))
                        .fill(ACCENT);
                    if ui.add_enabled(!self.busy && attached, ex).clicked() { self.execute(); }
                    if ui.add(egui::Button::new(egui::RichText::new("SAVE").color(TEXT)).fill(PANEL)).clicked() {
                        self.save();
                    }
                    if ui.add(egui::Button::new(egui::RichText::new("LAUNCH").color(TEXT)).fill(PANEL)).clicked() {
                        self.launch();
                    }
                });
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 640.0])
            .with_min_inner_size([440.0, 520.0])
            .with_title("Wieen"),
        ..Default::default()
    };
    eframe::run_native("Wieen", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
