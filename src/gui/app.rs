//! egui-Oberflaeche. Jede langsame Arbeit (Datei lesen, Umwandeln,
//! Installieren) laeuft in einem Thread und meldet sich ueber einen Kanal;
//! der UI-Thread blockiert nie.

use crate::core::convert::{self, Converted, Output, Preview, Request};
use crate::core::deps::{SystemRepo, Tables};
use crate::core::i18n::{fmt, t, Lang};
use crate::core::settings::Settings;
use crate::core::system;
use crate::core::verify::Status;
use eframe::egui::{self, Color32, RichText};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

enum Msg {
    Picked(Option<PathBuf>),
    PickedOut(Option<PathBuf>),
    Preview(PathBuf, Result<Preview, String>),
    Step(String),
    Converted(Box<Result<Converted, String>>),
    Installed(String, system::Outcome),
    Uninstalled(String, system::Outcome),
    ToolsInstalled(system::Outcome),
}

#[derive(Clone, PartialEq, Eq)]
enum Confirm {
    Install,
    Uninstall(String),
}

pub struct App {
    settings: Settings,
    lang: Lang,
    dark: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    file: Option<PathBuf>,
    preview: Option<Result<Preview, String>>,
    out_dir: Option<PathBuf>,
    output: Output,
    busy: Option<String>,
    steps: Vec<String>,
    result: Option<Converted>,
    notice: Vec<(bool, String)>,
    confirm: Option<Confirm>,
    selected_installed: Option<String>,
    missing: Vec<(&'static str, &'static str, &'static str)>,
    show_missing: bool,
}

fn theme_is_dark(settings: &Settings) -> bool {
    match settings.theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => matches!(dark_light::detect(), dark_light::Mode::Dark),
    }
}

impl App {
    pub fn new() -> Self {
        let settings = Settings::load();
        let lang = Lang::from_code(&settings.lang).unwrap_or_else(Lang::detect);
        let (tx, rx) = channel();
        let missing = convert::missing_tools();
        App {
            dark: theme_is_dark(&settings),
            out_dir: settings.last_out_dir.clone(),
            settings,
            lang,
            tx,
            rx,
            file: None,
            preview: None,
            output: Output::PackageOnly,
            busy: None,
            steps: Vec::new(),
            result: None,
            notice: Vec::new(),
            confirm: None,
            selected_installed: None,
            show_missing: !missing.is_empty(),
            missing,
        }
    }

    fn tr(&self, key: &str) -> String {
        t(self.lang, key)
    }

    fn say(&mut self, ok: bool, text: String) {
        self.notice.push((ok, text));
    }

    fn set_file(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.file = Some(path.clone());
        self.preview = None;
        self.result = None;
        self.notice.clear();
        self.steps.clear();
        if let Some(parent) = path.parent() {
            self.settings.last_src_dir = Some(parent.to_path_buf());
            if self.out_dir.is_none() {
                self.out_dir = Some(parent.to_path_buf());
            }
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
        let filter = self.tr("pkgsFilter");
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new().add_filter(filter, &["deb", "rpm"]);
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
        let start = self.out_dir.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = start {
                dialog = dialog.set_directory(dir);
            }
            let _ = tx.send(Msg::PickedOut(dialog.pick_folder()));
            ctx.request_repaint();
        });
    }

    fn start_build(&mut self, ctx: &egui::Context) {
        let (Some(file), Some(out)) = (self.file.clone(), self.out_dir.clone()) else {
            return;
        };
        self.busy = Some(self.tr("working"));
        self.result = None;
        self.notice.clear();
        self.steps.clear();
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let (output, verify) = (self.output, self.settings.auto_verify);
        std::thread::spawn(move || {
            let tables = Tables::builtin();
            let repo = SystemRepo::default();
            let request = Request {
                input: &file,
                out_dir: &out,
                output,
                verify,
            };
            let result = convert::convert(&request, &tables, &repo, &mut |step| {
                let _ = tx.send(Msg::Step(step.to_string()));
                ctx.request_repaint();
            });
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
            Msg::PickedOut(Some(dir)) => {
                self.settings.last_out_dir = Some(dir.clone());
                self.out_dir = Some(dir);
                self.settings.save();
            }
            Msg::PickedOut(None) => {}
            Msg::Preview(path, result) => {
                // Eine spaetere Auswahl ueberholt eine langsame Vorschau.
                if self.file.as_deref() == Some(path.as_path()) {
                    self.preview = Some(result);
                }
            }
            Msg::Step(step) => self.steps.push(step),
            Msg::Converted(result) => {
                self.busy = None;
                match *result {
                    Ok(done) => {
                        self.report(&done);
                        self.result = Some(done);
                    }
                    Err(error) => {
                        let text = format!("{} {error}", self.tr("msgBuildFail"));
                        self.say(false, text);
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
                        self.say(true, text);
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
                        self.say(true, text);
                    }
                    Err(error) => self.system_error("msgUninstallFail", "msgRmAborted", &error),
                }
            }
            Msg::ToolsInstalled(outcome) => {
                self.busy = None;
                match outcome {
                    Ok(_) => {
                        self.missing = convert::missing_tools();
                        self.show_missing = !self.missing.is_empty();
                    }
                    Err(error) => self.system_error("msgInstallFail", "msgInstAborted", &error),
                }
            }
        }
    }

    fn system_error(&mut self, failed: &str, aborted: &str, error: &str) {
        if error == "pkexec" {
            let text = self.tr("noPkexec");
            let command = self
                .result
                .as_ref()
                .map(|r| r.package.display().to_string())
                .unwrap_or_default();
            self.say(false, format!("{text}{command}"));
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
        self.say(false, text);
    }

    /// Fasst das Ergebnis einer Umwandlung in Meldungen zusammen.
    fn report(&mut self, done: &Converted) {
        let mut lines: Vec<(bool, String)> = Vec::new();
        lines.push((
            true,
            format!("{}{}", self.tr("msgPkgBuilt"), done.package.display()),
        ));
        if self.output == Output::WithSources {
            lines.push((
                true,
                format!(
                    "{}{}",
                    self.tr("pkgbuildLabel"),
                    done.dir.join("PKGBUILD").display()
                ),
            ));
        }
        if !done.depends.is_empty() {
            let labels: Vec<String> = done.depends.iter().map(|d| d.label()).collect();
            lines.push((
                true,
                format!("{}: {}", self.tr("mapped"), labels.join(", ")),
            ));
        }
        if !done.unresolved_libs.is_empty() {
            lines.push((
                false,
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
                false,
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
                true,
                format!("{}{}", self.tr("movedGames"), done.moved_games.join(", ")),
            ));
        }
        if done.no_program {
            lines.push((false, self.tr("noProgram")));
        }
        if let Some(report) = &done.report {
            let warn = report.checks.iter().any(|c| c.status == Status::Warn);
            if !report.passed() {
                lines.push((false, self.tr("verifyFail")));
            } else if warn {
                lines.push((false, self.tr("verifyWarn")));
            } else {
                let n = report.checks.len().to_string();
                lines.push((true, fmt(&self.tr("verifyOk"), &[&n])));
            }
            for check in &report.checks {
                let name = match check.name {
                    "archive" => self.tr("checkArchive"),
                    "dependencies" => self.tr("checkDependencies"),
                    _ => self.tr("checkElf"),
                };
                let ok = matches!(check.status, Status::Ok | Status::Skipped);
                lines.push((ok, format!("   {name}: {}", check.detail)));
            }
        }
        self.notice.extend(lines);
    }

    fn ui_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(self.tr("title"));
                ui.label(RichText::new(self.tr("subtitle")).weak());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Taste zeigt das Ziel-Theme.
                let label = if self.dark {
                    self.tr("themeLight")
                } else {
                    self.tr("themeDark")
                };
                if ui.button(label).clicked() {
                    self.dark = !self.dark;
                    self.settings.theme = if self.dark { "dark" } else { "light" }.into();
                    self.settings.save();
                }
                let mut chosen = self.lang;
                egui::ComboBox::from_id_salt("lang")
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
                ui.label(self.tr("langLabel"));
            });
        });
    }

    fn ui_missing(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if !self.show_missing || self.missing.is_empty() {
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.label(RichText::new(self.tr("missingToolsTitle")).strong());
            ui.label(self.tr("missingToolsHint").replace("\\n", "\n"));
            let mut packages: Vec<String> = Vec::new();
            for (command, package, why) in &self.missing {
                ui.label(format!("• {command} ({package}) – {why}"));
                if !packages.iter().any(|p| p == package) {
                    packages.push(package.to_string());
                }
            }
            ui.horizontal(|ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    if ui.button(self.tr("installMissing")).clicked() {
                        let label = self.tr("installing");
                        self.run_system(label, ctx, move || {
                            Msg::ToolsInstalled(system::install_repo_packages(&packages))
                        });
                    }
                });
                if ui.button(self.tr("skip")).clicked() {
                    self.show_missing = false;
                }
            });
        });
        ui.add_space(6.0);
    }

    fn ui_file(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let stroke = if hovering {
            ui.visuals().selection.stroke
        } else {
            ui.visuals().widgets.noninteractive.bg_stroke
        };
        egui::Frame::group(ui.style())
            .stroke(stroke)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(self.tr("dropHint"));
                ui.horizontal(|ui| {
                    if ui.button(self.tr("browse")).clicked() {
                        self.pick_file(ctx);
                    }
                    match &self.file {
                        Some(path) => {
                            ui.label(format!(
                                "{}{}",
                                self.tr("fileLabel"),
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ));
                        }
                        None => {
                            ui.label(RichText::new(self.tr("noFile")).weak());
                        }
                    }
                });
                match &self.preview {
                    Some(Ok(p)) => {
                        ui.label(format!(
                            "{}{}    {}{}    {}{}    {}{}",
                            self.tr("formatLabel"),
                            p.format.label(),
                            self.tr("chosen"),
                            p.name,
                            self.tr("versionLabel"),
                            p.version,
                            self.tr("archLabel"),
                            p.arch
                        ));
                    }
                    Some(Err(error)) => {
                        ui.colored_label(
                            Color32::LIGHT_RED,
                            format!("{}{error}", self.tr("previewFail")),
                        );
                    }
                    None => {}
                }
            });
    }

    fn ui_build(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let ready = matches!(self.preview, Some(Ok(_))) && self.out_dir.is_some();
        ui.add_space(4.0);
        ui.label(RichText::new(self.tr("buildAsk")).strong());
        let (only, with_src) = (self.tr("buildOnly"), self.tr("buildSrc"));
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.output, Output::PackageOnly, only);
            ui.radio_value(&mut self.output, Output::WithSources, with_src);
        });
        ui.horizontal(|ui| {
            ui.label(self.tr("outDirLabel"));
            let text = self
                .out_dir
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| self.tr("noOutDir"));
            ui.label(RichText::new(text).monospace());
            if ui.button(self.tr("browse")).clicked() {
                self.pick_out(ctx);
            }
        });
        let mut verify = self.settings.auto_verify;
        if ui.checkbox(&mut verify, self.tr("autoVerify")).changed() {
            self.settings.auto_verify = verify;
            self.settings.save();
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let idle = self.busy.is_none();
            if ui
                .add_enabled(ready && idle, egui::Button::new(self.tr("build")))
                .clicked()
            {
                self.start_build(ctx);
            }
            let can_install = idle && self.result.is_some();
            if ui
                .add_enabled(can_install, egui::Button::new(self.tr("install")))
                .clicked()
            {
                self.confirm = Some(Confirm::Install);
            }
            if let Some(done) = &self.result {
                if ui.button(self.tr("openFolder")).clicked() {
                    system::open_folder(&done.dir);
                }
            }
            if let Some(label) = &self.busy {
                ui.spinner();
                ui.label(label);
            }
        });
    }

    fn ui_installed(&mut self, ui: &mut egui::Ui) {
        if self.settings.installed.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.label(RichText::new(self.tr("installed")).strong());
        ui.horizontal_wrapped(|ui| {
            for name in self.settings.installed.clone() {
                let selected = self.selected_installed.as_deref() == Some(name.as_str());
                if ui.selectable_label(selected, &name).clicked() {
                    self.selected_installed = if selected { None } else { Some(name) };
                }
            }
        });
        let idle = self.busy.is_none();
        if ui
            .add_enabled(
                idle && self.selected_installed.is_some(),
                egui::Button::new(self.tr("uninstall")),
            )
            .clicked()
        {
            if let Some(name) = self.selected_installed.clone() {
                self.confirm = Some(Confirm::Uninstall(name));
            }
        }
    }

    fn ui_notices(&self, ui: &mut egui::Ui) {
        if self.notice.is_empty() && self.steps.is_empty() {
            return;
        }
        ui.add_space(6.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, true])
            .max_height(ui.available_height() - 28.0)
            .show(ui, |ui| {
                for (ok, text) in &self.notice {
                    let color = if *ok {
                        ui.visuals().text_color()
                    } else {
                        Color32::from_rgb(230, 170, 60)
                    };
                    ui.label(RichText::new(text).color(color));
                }
            });
    }

    fn ui_confirm(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.clone() else {
            return;
        };
        let (title, body, name) = match &confirm {
            Confirm::Install => {
                let name = self
                    .result
                    .as_ref()
                    .map(|r| r.spec.name.clone())
                    .unwrap_or_default();
                (
                    self.tr("confirmInstallTitle"),
                    self.tr("confirmInstallBody"),
                    name,
                )
            }
            Confirm::Uninstall(name) => (
                self.tr("confirmUninstallTitle"),
                self.tr("confirmUninstallBody"),
                name.clone(),
            ),
        };
        let mut decision: Option<bool> = None;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!("{}{name}", body.replace("\\n", "\n")));
                ui.add_space(6.0);
                ui.label(RichText::new(self.tr("rootHint")).weak());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        decision = Some(true);
                    }
                    if ui.button(self.tr("cancel")).clicked() {
                        decision = Some(false);
                    }
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            decision = Some(false);
        }
        let Some(go) = decision else {
            return;
        };
        self.confirm = None;
        if !go {
            return;
        }
        match confirm {
            Confirm::Install => {
                if let Some(done) = &self.result {
                    let (package, name) = (done.package.clone(), done.spec.name.clone());
                    let label = self.tr("installing");
                    self.run_system(label, ctx, move || {
                        let outcome = system::install(&package);
                        Msg::Installed(name, outcome)
                    });
                }
            }
            Confirm::Uninstall(name) => {
                let label = self.tr("uninstalling");
                self.run_system(label, ctx, move || {
                    let outcome = system::uninstall(&name);
                    Msg::Uninstalled(name, outcome)
                });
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
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.set_visuals(if self.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg, ctx);
        }
        if self.busy.is_none() {
            if let Some(path) = dropped_path(ctx) {
                self.set_file(path, ctx);
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            self.ui_header(ui);
            ui.separator();
            self.ui_missing(ui, ctx);
            self.ui_file(ui, ctx);
            self.ui_build(ui, ctx);
            self.ui_installed(ui);
            self.ui_notices(ui);
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                ui.add(
                    egui::Image::new(egui::include_image!("../../assets/created_by_sattnek.png"))
                        .max_height(34.0),
                );
            });
        });
        self.ui_confirm(ctx);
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
}
