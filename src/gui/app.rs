//! egui-Oberflaeche im Aufbau und in den Farben der Qt-Fassung: Karten mit
//! runden Ecken, blaue Hauptknoepfe, "ghost"-Knoepfe mit Rand, Abschnittstitel
//! in Indigo. Jede langsame Arbeit (Datei lesen, Umwandeln, Installieren) laeuft
//! in einem Thread und meldet sich ueber einen Kanal; der UI-Thread blockiert nie.

use crate::core::convert::{self, Converted, Output, Preview, Request};
use crate::core::deps::{SystemRepo, Tables};
use crate::core::i18n::{fmt, t, Lang};
use crate::core::settings::Settings;
use crate::core::system;
use crate::core::verify::Status;
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Hoechstbreite des Logos (Original: 360 px).
const LOGO_MAX_WIDTH: f32 = 360.0;

/// Hoechstbreite des "Made for Linux"-Abzeichens.
const BADGE_MAX_WIDTH: f32 = 200.0;

/// Farben aus dem Stylesheet der Qt-Fassung (`applyTheme`).
#[derive(Clone, Copy)]
struct Palette {
    bg: Color32,
    card: Color32,
    card_border: Color32,
    input: Color32,
    input_border: Color32,
    text: Color32,
    sub: Color32,
    heading: Color32,
    primary: Color32,
    primary_text: Color32,
    primary_hover: Color32,
    disabled: Color32,
    disabled_text: Color32,
    ghost_border: Color32,
    ghost_hover: Color32,
    ok: Color32,
    bad: Color32,
    warn: Color32,
    selected: Color32,
}

fn hex(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

impl Palette {
    fn new(dark: bool) -> Palette {
        if dark {
            Palette {
                bg: hex(0x1e1e2e),
                card: hex(0x313244),
                card_border: hex(0x313244),
                input: hex(0x181825),
                input_border: hex(0x45475a),
                text: hex(0xcdd6f4),
                sub: hex(0xa6adc8),
                heading: hex(0xb4befe),
                primary: hex(0x89b4fa),
                primary_text: hex(0x11111b),
                primary_hover: hex(0x74a0f0),
                disabled: hex(0x45475a),
                disabled_text: hex(0x6c7086),
                ghost_border: hex(0x585b70),
                ghost_hover: hex(0x45475a),
                ok: hex(0xa6e3a1),
                bad: hex(0xf38ba8),
                warn: hex(0xf9e2af),
                selected: hex(0x45475a),
            }
        } else {
            Palette {
                bg: hex(0xf5f6fa),
                card: hex(0xffffff),
                card_border: hex(0xe2e4ec),
                input: hex(0xffffff),
                input_border: hex(0xc8ccd8),
                text: hex(0x2e2e3a),
                sub: hex(0x5a5a6e),
                heading: hex(0x5b5bd6),
                primary: hex(0x3b82f6),
                primary_text: hex(0xffffff),
                primary_hover: hex(0x2563eb),
                disabled: hex(0xc8ccd8),
                disabled_text: hex(0x8a8a9a),
                ghost_border: hex(0xa8adbd),
                ghost_hover: hex(0xeceef4),
                ok: hex(0x2e9e4f),
                bad: hex(0xd83a5a),
                warn: hex(0xb7791f),
                selected: hex(0xdfe3ee),
            }
        }
    }

    fn apply(&self, ctx: &egui::Context, dark: bool) {
        let mut visuals = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = self.bg;
        visuals.window_fill = self.card;
        visuals.window_stroke = Stroke::new(1.0_f32, self.card_border);
        visuals.extreme_bg_color = self.input;
        visuals.override_text_color = Some(self.text);
        visuals.selection.bg_fill = self.selected;
        visuals.selection.stroke = Stroke::new(1.0_f32, self.heading);
        let round = CornerRadius::same(8);
        for widget in [
            &mut visuals.widgets.noninteractive,
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = round;
        }
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.input_border);
        visuals.widgets.inactive.weak_bg_fill = self.input;
        visuals.widgets.hovered.weak_bg_fill = self.ghost_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.ghost_border);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.card_border);
        ctx.set_visuals(visuals);
        ctx.style_mut(|style| {
            style.spacing.item_spacing = Vec2::new(8.0, 8.0);
            style.spacing.button_padding = Vec2::new(18.0, 10.0);
            style.spacing.interact_size.y = 20.0;
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Ok,
    Bad,
    Warn,
}

enum Msg {
    Picked(Option<PathBuf>),
    PickedOut(Option<PathBuf>),
    Preview(PathBuf, Result<Preview, String>),
    Converted(Box<Result<Converted, String>>),
    Installed(String, system::Outcome),
    Uninstalled(String, system::Outcome),
    ToolsInstalled(system::Outcome),
}

/// Rueckfragen des Originals (`QMessageBox`), in der Reihenfolge ihres Auftretens.
#[derive(Clone, PartialEq, Eq)]
enum Dialog {
    Missing,
    BuildWarn,
    BuildKind,
    InstallHint,
    InstallAsk,
    UninstallAsk(String),
}

pub struct App {
    settings: Settings,
    lang: Lang,
    dark: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    file: Option<PathBuf>,
    file_text: String,
    preview: Option<Result<Preview, String>>,
    out_dir: Option<PathBuf>,
    awaiting_dir: bool,
    busy: Option<String>,
    deps_view: Vec<(Tone, String)>,
    status: Option<(Tone, String)>,
    result: Option<Converted>,
    dialog: Option<Dialog>,
    selected_installed: Option<String>,
    missing: Vec<(&'static str, &'static str, &'static str)>,
    primary: super::primary::Primary,
    show_info: bool,
}

fn theme_is_dark(settings: &Settings) -> bool {
    match settings.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => matches!(dark_light::detect(), dark_light::Mode::Dark),
    }
}

fn start_dir(settings: &Settings) -> Option<PathBuf> {
    settings.last_out_dir.clone().or_else(|| {
        let downloads = crate::core::util::home_dir().join("Downloads");
        downloads.is_dir().then_some(downloads)
    })
}

impl App {
    pub fn new() -> Self {
        let settings = Settings::load();
        let lang = Lang::from_code(&settings.lang).unwrap_or_else(Lang::detect);
        let (tx, rx) = channel();
        let missing = convert::missing_tools();
        App {
            dark: theme_is_dark(&settings),
            out_dir: None,
            settings,
            lang,
            tx,
            rx,
            file: None,
            file_text: String::new(),
            preview: None,
            awaiting_dir: false,
            busy: None,
            deps_view: Vec::new(),
            status: None,
            result: None,
            dialog: if missing.is_empty() {
                None
            } else {
                Some(Dialog::Missing)
            },
            selected_installed: None,
            missing,
            primary: super::primary::Primary::default(),
            show_info: false,
        }
    }

    fn tr(&self, key: &str) -> String {
        t(self.lang, key)
    }

    fn set_status(&mut self, tone: Tone, text: String) {
        self.status = Some((tone, text));
    }

    fn set_file(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.file_text = path.display().to_string();
        self.file = Some(path.clone());
        self.preview = None;
        self.result = None;
        self.deps_view.clear();
        self.status = None;
        if let Some(parent) = path.parent() {
            self.settings.last_src_dir = Some(parent.to_path_buf());
        }
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = convert::preview(&path);
            let _ = tx.send(Msg::Preview(path, result));
            ctx.request_repaint();
        });
    }

    fn pick_file(&self, ctx: &egui::Context) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let start = self.settings.last_src_dir.clone();
        let (title, filter) = (self.tr("choosePkg"), self.tr("pkgsFilter"));
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title(title)
                .add_filter(filter, &["deb", "rpm"]);
            if let Some(dir) = start {
                dialog = dialog.set_directory(dir);
            }
            let _ = tx.send(Msg::Picked(dialog.pick_file()));
            ctx.request_repaint();
        });
    }

    fn pick_out(&self, ctx: &egui::Context) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let start = start_dir(&self.settings);
        let name = match &self.preview {
            Some(Ok(p)) => p.name.clone(),
            _ => String::new(),
        };
        let title = format!("{}{name}", self.tr("targetDir"));
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(title);
            if let Some(dir) = start {
                dialog = dialog.set_directory(dir);
            }
            let _ = tx.send(Msg::PickedOut(dialog.pick_folder()));
            ctx.request_repaint();
        });
    }

    fn start_build(&mut self, output: Output, ctx: &egui::Context) {
        let (Some(file), Some(out)) = (self.file.clone(), self.out_dir.clone()) else {
            return;
        };
        self.busy = Some(self.tr("working"));
        self.result = None;
        self.deps_view.clear();
        self.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let verify = self.settings.auto_verify;
        std::thread::spawn(move || {
            let tables = Tables::builtin();
            let repo = SystemRepo::default();
            let request = Request {
                input: &file,
                out_dir: &out,
                output,
                verify,
            };
            let result = convert::convert(&request, &tables, &repo, &mut |_| {});
            let _ = tx.send(Msg::Converted(Box::new(result)));
            ctx.request_repaint();
        });
    }

    fn run_system(
        &mut self,
        label: String,
        ctx: &egui::Context,
        job: impl FnOnce() -> Msg + Send + 'static,
    ) {
        self.busy = Some(label);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn handle(&mut self, msg: Msg, ctx: &egui::Context) {
        match msg {
            Msg::Picked(Some(path)) => self.set_file(path, ctx),
            Msg::Picked(None) => {}
            Msg::PickedOut(choice) => {
                if !self.awaiting_dir {
                    return;
                }
                self.awaiting_dir = false;
                match choice {
                    Some(dir) => {
                        self.settings.last_out_dir = Some(dir.clone());
                        self.settings.save();
                        self.out_dir = Some(dir);
                        self.dialog = Some(Dialog::BuildKind);
                    }
                    None => {
                        let text = self.tr("errNoTarget");
                        self.set_status(Tone::Bad, text);
                    }
                }
            }
            Msg::Preview(path, result) => {
                // Eine spaetere Auswahl ueberholt eine langsame Vorschau.
                if self.file.as_deref() == Some(path.as_path()) {
                    self.preview = Some(result);
                }
            }
            Msg::Converted(result) => {
                self.busy = None;
                match *result {
                    Ok(done) => {
                        self.report(&done);
                        let text = format!("{}{}", self.tr("msgPkgBuilt"), done.package.display());
                        self.set_status(Tone::Ok, text);
                        self.result = Some(done);
                    }
                    Err(error) => {
                        let text = format!("{} {error}", self.tr("msgBuildFail"));
                        self.set_status(Tone::Bad, text);
                    }
                }
            }
            Msg::Installed(name, outcome) => {
                self.busy = None;
                match outcome {
                    Ok(_) => {
                        self.settings.remember_installed(&name);
                        self.settings.save();
                        let text = format!("{}{name}", self.tr("msgInstalled"));
                        self.set_status(Tone::Ok, text);
                    }
                    Err(error) => self.system_error("msgInstallFail", "msgInstAborted", &error),
                }
            }
            Msg::Uninstalled(name, outcome) => {
                self.busy = None;
                match outcome {
                    Ok(_) => {
                        self.settings.forget_installed(&name);
                        self.selected_installed = None;
                        self.settings.save();
                        let text = format!("{}{name}", self.tr("msgUninstallDone"));
                        self.set_status(Tone::Ok, text);
                    }
                    Err(error) => self.system_error("msgUninstallFail", "msgRmAborted", &error),
                }
            }
            Msg::ToolsInstalled(outcome) => {
                self.busy = None;
                match outcome {
                    Ok(_) => self.missing = convert::missing_tools(),
                    Err(error) => self.system_error("msgInstallFail", "msgInstAborted", &error),
                }
            }
        }
    }

    fn system_error(&mut self, failed: &str, aborted: &str, error: &str) {
        if error == "pkexec" {
            let command = self
                .result
                .as_ref()
                .map(|r| r.package.display().to_string())
                .unwrap_or_default();
            let text = format!("{}{command}", self.tr("noPkexec"));
            self.set_status(Tone::Bad, text);
            return;
        }
        // pkexec meldet "abgebrochen" mit leerer Ausgabe oder Exit 126/127.
        let key = if error.trim().is_empty() || error.contains("dismissed") {
            aborted
        } else {
            failed
        };
        let text = if error.trim().is_empty() {
            self.tr(key)
        } else {
            format!("{}\n{}", self.tr(key), error.lines().last().unwrap_or(""))
        };
        self.set_status(Tone::Bad, text);
    }

    /// Pruefmeldung in der Sprache der Oberflaeche; ohne Schluessel die Rohausgabe.
    fn check_text(&self, check: &crate::core::verify::Check) -> String {
        if check.notes.is_empty() {
            return check.detail.clone();
        }
        let parts: Vec<String> = check
            .notes
            .iter()
            .map(|note| {
                let args: Vec<&str> = note.args.iter().map(String::as_str).collect();
                fmt(&self.tr(note.key), &args)
            })
            .collect();
        parts.join("; ")
    }

    /// Fuellt die Abhaengigkeitsanzeige aus dem Ergebnis einer Umwandlung.
    fn report(&mut self, done: &Converted) {
        let mut lines: Vec<(Tone, String)> = Vec::new();
        if !done.depends.is_empty() {
            let labels: Vec<String> = done.depends.iter().map(|d| d.label()).collect();
            lines.push((
                Tone::Plain,
                format!("{}: {}", self.tr("mapped"), labels.join(", ")),
            ));
        } else {
            lines.push((Tone::Plain, self.tr("noRepoDeps")));
        }
        if !done.unresolved_libs.is_empty() {
            lines.push((
                Tone::Bad,
                format!(
                    "{}{}\n{}",
                    self.tr("notSatisfiable"),
                    done.unresolved_libs.join(", "),
                    self.tr("notSatisfiableNote")
                ),
            ));
        }
        if !done.extra_packages.is_empty() {
            lines.push((
                Tone::Warn,
                format!(
                    "{}{}\n{}",
                    self.tr("extraDeps"),
                    done.extra_packages.join(", "),
                    self.tr("extraDepsNote")
                ),
            ));
        }
        if !done.moved_games.is_empty() {
            lines.push((
                Tone::Plain,
                format!("{}{}", self.tr("movedGames"), done.moved_games.join(", ")),
            ));
        }
        if done.no_program {
            lines.push((Tone::Warn, self.tr("noProgram")));
        }
        if let Some(report) = &done.report {
            let warn = report.checks.iter().any(|c| c.status == Status::Warn);
            if !report.passed() {
                lines.push((Tone::Bad, self.tr("verifyFail")));
            } else if warn {
                lines.push((Tone::Warn, self.tr("verifyWarn")));
            } else {
                let n = report.checks.len().to_string();
                lines.push((Tone::Ok, fmt(&self.tr("verifyOk"), &[&n])));
            }
            for check in &report.checks {
                let name = match check.name {
                    "archive" => self.tr("checkArchive"),
                    "dependencies" => self.tr("checkDependencies"),
                    _ => self.tr("checkElf"),
                };
                let tone = match check.status {
                    Status::Fail => Tone::Bad,
                    Status::Warn => Tone::Warn,
                    _ => Tone::Plain,
                };
                lines.push((tone, format!("   {name}: {}", self.check_text(check))));
            }
        }
        self.deps_view = lines;
    }
}

fn tone_color(pal: &Palette, tone: Tone) -> Color32 {
    match tone {
        Tone::Plain => pal.text,
        Tone::Ok => pal.ok,
        Tone::Bad => pal.bad,
        Tone::Warn => pal.warn,
    }
}

fn primary_button(ui: &mut egui::Ui, pal: &Palette, text: &str, enabled: bool, width: f32) -> bool {
    let (fill, color) = if enabled {
        (pal.primary, pal.primary_text)
    } else {
        (pal.disabled, pal.disabled_text)
    };
    let button = egui::Button::new(RichText::new(text).size(14.0).strong().color(color))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(width, 40.0));
    let response = ui.add_enabled(enabled, button);
    if enabled && response.hovered() {
        ui.painter().rect_filled(
            response.rect,
            CornerRadius::same(8),
            pal.primary_hover.gamma_multiply(0.35),
        );
    }
    response.clicked()
}

fn ghost_button(ui: &mut egui::Ui, pal: &Palette, text: &str, enabled: bool, width: f32) -> bool {
    let button = egui::Button::new(RichText::new(text).size(14.0).strong().color(pal.text))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(1.0_f32, pal.ghost_border))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(width, 40.0));
    ui.add_enabled(enabled, button).clicked()
}

fn card<R>(
    ui: &mut egui::Ui,
    pal: &Palette,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
}

fn heading(pal: &Palette, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .size(13.0)
        .strong()
        .color(pal.heading)
}

fn sub(pal: &Palette, text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(12.0).color(pal.sub)
}

impl App {
    fn ui_header(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.horizontal(|ui| {
            ui.add(
                egui::Image::new(egui::include_image!("../../assets/logo_header.svg"))
                    .fit_to_exact_size(Vec2::splat(60.0)),
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(
                    RichText::new(self.tr("title"))
                        .size(22.0)
                        .strong()
                        .color(pal.text),
                );
                ui.label(sub(pal, self.tr("subtitle")));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                // Taste zeigt das Ziel-Theme (Original: 110 px, ghost).
                let label = if self.dark {
                    self.tr("themeLight")
                } else {
                    self.tr("themeDark")
                };
                if ghost_button(ui, pal, &self.tr("info"), true, 70.0) {
                    self.show_info = !self.show_info;
                }
                if ghost_button(ui, pal, &label, true, 110.0) {
                    self.dark = !self.dark;
                    self.settings.theme = if self.dark { "dark" } else { "light" }.into();
                    self.settings.save();
                }
                let mut chosen = self.lang;
                egui::ComboBox::from_id_salt("lang")
                    .width(90.0)
                    .selected_text(chosen.code().to_uppercase())
                    .show_ui(ui, |ui| {
                        for lang in Lang::ALL {
                            ui.selectable_value(&mut chosen, lang, lang.code().to_uppercase());
                        }
                    });
                if chosen != self.lang {
                    self.lang = chosen;
                    self.settings.lang = chosen.code().to_string();
                    self.settings.save();
                }
                ui.label(sub(pal, self.tr("langLabel")));
            });
        });
    }

    /// Schmales Band: Eingabeformate -> Arch-Paket, gezeichnet mit dem Painter.
    fn ui_flow_banner(&self, ui: &mut egui::Ui, pal: &Palette) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        let round = CornerRadius::same(12);
        painter.rect_filled(rect, round, pal.heading.gamma_multiply(0.12));
        painter.rect_stroke(
            rect,
            round,
            Stroke::new(1.0_f32, pal.heading.gamma_multiply(0.35)),
            egui::StrokeKind::Inside,
        );
        let pill = |text: &str, center: egui::Pos2, fill: Color32, color: Color32| {
            let font = egui::FontId::proportional(14.0);
            let galley = painter.layout_no_wrap(text.to_string(), font, color);
            let size = galley.size() + Vec2::new(26.0, 10.0);
            let pill_rect = egui::Rect::from_center_size(center, size);
            painter.rect_filled(pill_rect, CornerRadius::same(255), fill);
            painter.galley(pill_rect.center() - galley.size() / 2.0, galley, color);
            pill_rect
        };
        let mid = rect.center();
        let step = (width / 6.0).clamp(70.0, 140.0);
        let white = Color32::WHITE;
        let deb = pill(
            ".deb",
            mid + Vec2::new(-step * 1.5, 0.0),
            hex(0xd70a53),
            white,
        );
        let rpm = pill(
            ".rpm",
            mid + Vec2::new(-step * 0.55, 0.0),
            hex(0xee0000),
            white,
        );
        let arch = pill(
            "Arch Linux",
            mid + Vec2::new(step * 1.35, 0.0),
            hex(0x1793d1),
            white,
        );
        // Pfeil von den Formaten zum Ziel.
        let from = egui::pos2(rpm.right() + 14.0, mid.y);
        let to = egui::pos2(arch.left() - 14.0, mid.y);
        let stroke = Stroke::new(3.0_f32, hex(0xff8c00));
        painter.line_segment([from, to], stroke);
        painter.line_segment([to, to + Vec2::new(-9.0, -7.0)], stroke);
        painter.line_segment([to, to + Vec2::new(-9.0, 7.0)], stroke);
        let _ = deb;
    }

    fn ui_file_card(&mut self, ui: &mut egui::Ui, pal: &Palette, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        card(ui, pal, |ui| {
            let total = ui.available_width();
            let browse_w = ((total - 8.0) / 4.0).max(110.0);
            let mut submitted: Option<PathBuf> = None;
            ui.horizontal(|ui| {
                let hint = self.tr("dropHint");
                let field = egui::TextEdit::singleline(&mut self.file_text)
                    .hint_text(hint)
                    .desired_width(total - browse_w - 8.0)
                    .margin(Margin::symmetric(8, 12))
                    .font(egui::TextStyle::Monospace);
                let response = ui.add(field);
                // Mittelklick fuegt die Maus-Markierung (PRIMARY) ein, wie unter Linux ueblich.
                if response.hovered()
                    && ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Middle))
                {
                    if let Some(text) = super::primary::get_primary() {
                        self.file_text.push_str(text.trim());
                        response.request_focus();
                    }
                }
                if hovering {
                    ui.painter().rect_stroke(
                        response.rect,
                        CornerRadius::same(8),
                        Stroke::new(2.0_f32, pal.heading),
                        egui::StrokeKind::Outside,
                    );
                }
                // Ein eingetippter oder eingefuegter Pfad gilt mit Enter.
                if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submitted = Some(PathBuf::from(self.file_text.trim()));
                }
                if ghost_button(ui, pal, &self.tr("browse"), true, browse_w) {
                    self.pick_file(ctx);
                }
            });
            if let Some(path) = submitted {
                if path.is_file() && has_package_extension(&path) {
                    self.set_file(path, ctx);
                } else {
                    let text = self.tr("errNoDebRpm");
                    self.set_status(Tone::Bad, text);
                }
            }
            let meta = match &self.preview {
                Some(Ok(p)) => format!(
                    "Name: {}   Version: {}   Arch: {}   Format: {}",
                    p.name,
                    p.version,
                    p.arch,
                    p.format.label()
                ),
                Some(Err(error)) => format!("{}{error}", self.tr("previewFail")),
                None => self.tr("noFile"),
            };
            let failed = matches!(self.preview, Some(Err(_)));
            ui.label(if failed {
                RichText::new(meta).size(13.0).strong().color(pal.bad)
            } else {
                heading(pal, meta)
            });
            if let Some(path) = &self.file {
                ui.label(sub(pal, path.display().to_string()));
            }
        });
    }

    fn ui_deps(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.label(heading(pal, self.tr("deps")));
        egui::Frame::new()
            .fill(pal.input)
            .stroke(Stroke::new(1.0_f32, pal.input_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(150.0);
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .scroll_source(egui::scroll_area::ScrollSource {
                        drag: false,
                        ..Default::default()
                    })
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (tone, text) in &self.deps_view {
                            ui.label(
                                RichText::new(text)
                                    .monospace()
                                    .size(13.0)
                                    .color(tone_color(pal, *tone)),
                            );
                        }
                    });
            });
    }

    fn ui_build_card(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        card(ui, pal, |ui| {
            if let Some(label) = self.busy.clone() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(sub(pal, label));
                });
            }
            let total = ui.available_width();
            let build_w = (total - 8.0) * 2.0 / 3.0;
            let install_w = (total - 8.0) / 3.0;
            let idle = self.busy.is_none();
            let ready = matches!(self.preview, Some(Ok(_)));
            ui.horizontal(|ui| {
                if primary_button(ui, pal, &self.tr("build"), ready && idle, build_w) {
                    self.dialog = Some(Dialog::BuildWarn);
                }
                let can_install = idle && self.result.is_some();
                if primary_button(ui, pal, &self.tr("install"), can_install, install_w) {
                    self.dialog = Some(Dialog::InstallHint);
                }
            });
            egui::Frame::new()
                .stroke(Stroke::new(1.0_f32, pal.input_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut verify = self.settings.auto_verify;
                    if ui.checkbox(&mut verify, self.tr("autoVerify")).changed() {
                        self.settings.auto_verify = verify;
                        self.settings.save();
                    }
                });
        });
    }

    fn ui_installed_card(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        card(ui, pal, |ui| {
            ui.label(heading(pal, self.tr("installed")));
            egui::Frame::new()
                .fill(pal.input)
                .stroke(Stroke::new(1.0_f32, pal.input_border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(90.0);
                    egui::ScrollArea::vertical()
                        .id_salt("installed")
                        .max_height(140.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for name in self.settings.installed.clone() {
                                let selected =
                                    self.selected_installed.as_deref() == Some(name.as_str());
                                if ui.selectable_label(selected, &name).clicked() {
                                    self.selected_installed =
                                        if selected { None } else { Some(name) };
                                }
                            }
                        });
                });
            let width = ui.available_width();
            if ghost_button(ui, pal, &self.tr("uninstall"), self.busy.is_none(), width) {
                match self.selected_installed.clone() {
                    Some(name) => self.dialog = Some(Dialog::UninstallAsk(name)),
                    None => {
                        let text = self.tr("msgChooseFirst");
                        self.set_status(Tone::Bad, text);
                    }
                }
            }
        });
    }

    /// Zeigt ein Meldungsfenster und liefert den Index des gedrueckten Knopfes.
    fn dialog_window(
        ctx: &egui::Context,
        pal: &Palette,
        title: String,
        body: String,
        buttons: &[String],
    ) -> Option<usize> {
        let mut clicked = None;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .max_width(460.0)
            .show(ctx, |ui| {
                ui.label(RichText::new(body.replace("\\n", "\n")).color(pal.text));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    for (index, text) in buttons.iter().enumerate() {
                        let click = if index == 0 {
                            primary_button(ui, pal, text, true, 110.0)
                        } else {
                            ghost_button(ui, pal, text, true, 110.0)
                        };
                        if click {
                            clicked = Some(index);
                        }
                    }
                });
            });
        clicked
    }

    /// Info-Fenster: Signatur, Version, Lizenz.
    fn ui_info(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.show_info {
            return;
        }
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut close = escape;
        egui::Window::new(self.tr("infoTitle"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .max_width(420.0)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(egui::include_image!("../../assets/logo_header.svg"))
                            .fit_to_exact_size(Vec2::splat(72.0)),
                    );
                    ui.label(
                        RichText::new(self.tr("title"))
                            .size(20.0)
                            .strong()
                            .color(pal.text),
                    );
                    let version = fmt(&self.tr("infoVersion"), &[env!("CARGO_PKG_VERSION")]);
                    ui.label(sub(pal, version));
                    ui.add_space(6.0);
                    ui.label(RichText::new(self.tr("infoDesc")).color(pal.text));
                    ui.add_space(6.0);
                    ui.label(sub(
                        pal,
                        fmt(&self.tr("infoLicense"), &[env!("CARGO_PKG_LICENSE")]),
                    ));
                    ui.add_space(10.0);
                    ui.add(
                        egui::Image::new(egui::include_image!(
                            "../../assets/created_by_sattnek.png"
                        ))
                        .max_width(LOGO_MAX_WIDTH),
                    );
                    ui.add_space(10.0);
                    if primary_button(ui, pal, &self.tr("close"), true, 120.0) {
                        close = true;
                    }
                });
            });
        if close {
            self.show_info = false;
        }
    }

    fn abort_build(&mut self) {
        self.dialog = None;
        let text = self.tr("msgBuildAborted");
        self.set_status(Tone::Bad, text);
    }

    fn ui_dialogs(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let (ok, cancel) = ("OK".to_string(), self.tr("cancel"));
        match dialog {
            Dialog::Missing => {
                let list: Vec<String> = self
                    .missing
                    .iter()
                    .map(|(command, package, why)| format!("• {command} ({package}) – {why}"))
                    .collect();
                let body = format!("{}\n\n{}", self.tr("missingToolsHint"), list.join("\n"));
                let buttons = [self.tr("installMissing"), self.tr("skip")];
                match Self::dialog_window(ctx, pal, self.tr("missingToolsTitle"), body, &buttons) {
                    Some(0) => {
                        let mut packages: Vec<String> = Vec::new();
                        for (_, package, _) in &self.missing {
                            if !packages.iter().any(|p| p == package) {
                                packages.push(package.to_string());
                            }
                        }
                        self.dialog = None;
                        let label = self.tr("installing");
                        self.run_system(label, ctx, move || {
                            Msg::ToolsInstalled(system::install_repo_packages(&packages))
                        });
                    }
                    Some(_) => self.dialog = None,
                    None if escape => self.dialog = None,
                    None => {}
                }
            }
            Dialog::BuildWarn => {
                let body = format!("{}\n\n{}", self.tr("warnIntro"), self.tr("warnContinue"));
                match Self::dialog_window(ctx, pal, self.tr("warnIntroTitle"), body, &[ok, cancel])
                {
                    Some(0) => {
                        self.dialog = None;
                        self.awaiting_dir = true;
                        self.pick_out(ctx);
                    }
                    Some(_) => self.abort_build(),
                    None if escape => self.abort_build(),
                    None => {}
                }
            }
            Dialog::BuildKind => {
                let name = match &self.preview {
                    Some(Ok(p)) => p.name.clone(),
                    _ => String::new(),
                };
                let title = format!("{}{name}", self.tr("buildTitle"));
                let buttons = [self.tr("buildOnly"), self.tr("buildSrc")];
                if let Some(choice) =
                    Self::dialog_window(ctx, pal, title, self.tr("buildAsk"), &buttons)
                {
                    self.dialog = None;
                    let output = if choice == 0 {
                        Output::PackageOnly
                    } else {
                        Output::WithSources
                    };
                    self.start_build(output, ctx);
                }
            }
            Dialog::InstallHint => {
                let shown = Self::dialog_window(
                    ctx,
                    pal,
                    self.tr("hintInstallTitle"),
                    self.tr("hintInstallBody"),
                    &[ok],
                );
                if shown.is_some() || escape {
                    self.dialog = Some(Dialog::InstallAsk);
                }
            }
            Dialog::InstallAsk => {
                let (name, file) = self
                    .result
                    .as_ref()
                    .map(|r| (r.spec.name.clone(), r.package.display().to_string()))
                    .unwrap_or_default();
                let body = format!(
                    "{}{name}\n({file})\n\n{}",
                    self.tr("confirmInstallBody"),
                    self.tr("rootHint")
                );
                let buttons = [self.tr("yes"), self.tr("no")];
                match Self::dialog_window(ctx, pal, self.tr("confirmInstallTitle"), body, &buttons)
                {
                    Some(0) => {
                        self.dialog = None;
                        if let Some(done) = &self.result {
                            let (package, name) = (done.package.clone(), done.spec.name.clone());
                            let label = self.tr("installing");
                            self.run_system(label, ctx, move || {
                                let outcome = system::install(&package);
                                Msg::Installed(name, outcome)
                            });
                        }
                    }
                    Some(_) => self.dialog = None,
                    None if escape => self.dialog = None,
                    None => {}
                }
            }
            Dialog::UninstallAsk(name) => {
                let body = format!(
                    "{}{name}\n\n{}",
                    self.tr("confirmUninstallBody"),
                    self.tr("rootHint")
                );
                let buttons = [self.tr("yes"), self.tr("no")];
                match Self::dialog_window(
                    ctx,
                    pal,
                    self.tr("confirmUninstallTitle"),
                    body,
                    &buttons,
                ) {
                    Some(0) => {
                        self.dialog = None;
                        let label = self.tr("uninstalling");
                        self.run_system(label, ctx, move || {
                            let outcome = system::uninstall(&name);
                            Msg::Uninstalled(name, outcome)
                        });
                    }
                    Some(_) => self.dialog = None,
                    None if escape => self.dialog = None,
                    None => {}
                }
            }
        }
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

fn dropped_path(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .filter_map(|f| f.path.clone())
            .find(|p| has_package_extension(p))
    })
}

pub fn has_package_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("deb") || e.eq_ignore_ascii_case("rpm"))
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.primary.install(ctx);
        self.primary.on_raw_input(ctx, raw_input);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let pal = Palette::new(self.dark);
        pal.apply(ctx, self.dark);
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg, ctx);
        }
        if self.busy.is_none() && self.dialog.is_none() {
            if let Some(path) = dropped_path(ctx) {
                self.set_file(path, ctx);
            }
        }
        let frame = egui::Frame::new()
            .fill(pal.bg)
            .inner_margin(Margin::same(24));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .scroll_source(egui::scroll_area::ScrollSource {
                    drag: false,
                    ..Default::default()
                })
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 16.0;
                    self.ui_header(ui, &pal);
                    self.ui_flow_banner(ui, &pal);
                    self.ui_file_card(ui, &pal, ctx);
                    self.ui_deps(ui, &pal);
                    self.ui_build_card(ui, &pal);
                    self.ui_installed_card(ui, &pal);
                    if let Some((tone, text)) = &self.status {
                        ui.label(
                            RichText::new(text)
                                .size(12.0)
                                .color(tone_color(&pal, *tone)),
                        );
                    }
                    // Wie im Original: mittig, hoechstens 360 px breit.
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Image::new(egui::include_image!(
                                "../../assets/made_for_linux.png"
                            ))
                            .max_width(BADGE_MAX_WIDTH),
                        );
                    });
                });
        });
        self.ui_dialogs(ctx, &pal);
        self.ui_info(ctx, &pal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_deb_und_rpm_werden_angenommen() {
        assert!(has_package_extension(Path::new("/x/a.deb")));
        assert!(has_package_extension(Path::new("/x/a.RPM")));
        assert!(!has_package_extension(Path::new("/x/a.zip")));
        assert!(!has_package_extension(Path::new("/x/deb")));
    }

    #[test]
    fn farben_stimmen_mit_dem_original_ueberein() {
        let light = Palette::new(false);
        assert_eq!(light.bg, Color32::from_rgb(0xf5, 0xf6, 0xfa));
        assert_eq!(light.primary, Color32::from_rgb(0x3b, 0x82, 0xf6));
        assert_eq!(light.heading, Color32::from_rgb(0x5b, 0x5b, 0xd6));
        let dark = Palette::new(true);
        assert_eq!(dark.bg, Color32::from_rgb(0x1e, 0x1e, 0x2e));
        assert_eq!(dark.primary, Color32::from_rgb(0x89, 0xb4, 0xfa));
    }
}
