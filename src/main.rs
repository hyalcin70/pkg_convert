use pkg_convert::{core, gui};

mod cli;

/// Fenstersymbol aus dem eingebetteten PNG; ohne Symbol startet das Fenster trotzdem.
fn window_icon() -> Option<eframe::egui::IconData> {
    let bytes = include_bytes!("../assets/created_by_sattnek.png");
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = image.dimensions();
    Some(eframe::egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

fn run_gui() -> eframe::Result {
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([760.0, 640.0])
        .with_min_inner_size([560.0, 480.0])
        .with_app_id("pkg_convert");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    eframe::run_native(
        "pkg_convert",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| {
            gui::fonts::install(&cc.egui_ctx);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(gui::app::App::new()))
        }),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let _ = core::i18n::Lang::detect();
    if args.is_empty() {
        if let Err(error) = run_gui() {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
        return;
    }
    match cli::parse(&args) {
        Ok(parsed) => std::process::exit(cli::run(parsed)),
        Err(error) => {
            eprintln!("error: {error}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    }
}
