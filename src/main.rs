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
        .with_inner_size([783.0, 990.0])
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

/// Standard ist X11 (auch XWayland), sobald ein X-Server erreichbar ist: nur dort
/// liefert winit abgelegte Dateien. Natives Wayland gibt es mit `--wayland` oder
/// `PKG_CONVERT_WAYLAND=1`.
fn wants_x11(args: &[String], env_flag: Option<&str>, has_display: bool) -> bool {
    let wayland = args.iter().any(|a| a == "--wayland") || matches!(env_flag, Some("1"));
    has_display && !wayland
}

/// winit waehlt Wayland, sobald `WAYLAND_DISPLAY` gesetzt ist. Dessen Wayland-Teil
/// liefert keine abgelegten Dateien; ohne die Variable nimmt winit X11.
fn force_x11() {
    std::env::remove_var("WAYLAND_DISPLAY");
    std::env::remove_var("WAYLAND_SOCKET");
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let x11 = wants_x11(
        &args,
        std::env::var("PKG_CONVERT_WAYLAND").ok().as_deref(),
        std::env::var_os("DISPLAY").is_some(),
    );
    args.retain(|a| a != "--wayland" && a != "--x11");
    if x11 {
        force_x11();
    }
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

#[cfg(test)]
mod tests {
    use super::wants_x11;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn x11_ist_standard_wayland_nur_auf_wunsch() {
        assert!(wants_x11(&args(&[]), None, true));
        assert!(!wants_x11(&args(&["--wayland"]), None, true));
        assert!(!wants_x11(&args(&[]), Some("1"), true));
        assert!(wants_x11(&args(&[]), Some("0"), true));
        assert!(!wants_x11(&args(&[]), None, false));
    }
}
