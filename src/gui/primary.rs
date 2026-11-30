//! Linux-Markierung ("PRIMARY"): Text, der mit der Maus markiert wurde, liegt
//! sofort zum Einfuegen per Mittelklick (Mausrad-Taste) bereit, ohne Strg+C.
//!
//! egui-winit kennt nur die normale Zwischenablage. Dieses Modul gibt nach dem
//! Loslassen einer Maus-Markierung egui ein `Copy`-Ereignis und leitet den dabei
//! entstehenden Text in die PRIMARY-Auswahl um; die normale Zwischenablage bleibt
//! unberuehrt. Fehler (zum Beispiel unter Wayland ohne Unterstuetzung) werden
//! ignoriert: die Oberflaeche funktioniert dann wie zuvor.

use eframe::egui::{self, Event, OutputCommand, PointerButton, Pos2};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Mindestweg in Bildpunkten, ab dem ein Mausdruck als Ziehen (Markieren) gilt.
const DRAG_DISTANCE: f32 = 3.0;

static CLIPBOARD: OnceLock<Mutex<Option<arboard::Clipboard>>> = OnceLock::new();

fn with_clipboard<R>(job: impl FnOnce(&mut arboard::Clipboard) -> R) -> Option<R> {
    let cell = CLIPBOARD.get_or_init(|| Mutex::new(arboard::Clipboard::new().ok()));
    let mut guard = cell.lock().ok()?;
    guard.as_mut().map(job)
}

/// Schreibt `text` in die PRIMARY-Auswahl (Fehler werden verschluckt).
pub fn set_primary(text: &str) {
    use arboard::SetExtLinux;
    with_clipboard(|clipboard| {
        let _ = clipboard
            .set()
            .clipboard(arboard::LinuxClipboardKind::Primary)
            .text(text.to_string());
    });
}

/// Liest die PRIMARY-Auswahl.
pub fn get_primary() -> Option<String> {
    use arboard::GetExtLinux;
    with_clipboard(|clipboard| {
        clipboard
            .get()
            .clipboard(arboard::LinuxClipboardKind::Primary)
            .text()
            .ok()
    })
    .flatten()
    .filter(|text| !text.is_empty())
}

/// True, wenn ein Mausweg ein Ziehen war und nicht nur ein Klick.
pub fn is_drag(from: Pos2, to: Pos2) -> bool {
    from.distance(to) >= DRAG_DISTANCE
}

#[derive(Default)]
pub struct Primary {
    installed: bool,
    press: Option<Pos2>,
    /// Gesetzt, solange ein von uns erzeugtes `Copy` unterwegs ist.
    injected: Arc<AtomicBool>,
}

impl Primary {
    /// Haengt den Abfangpunkt an das Ende jedes Durchlaufs (einmalig).
    pub fn install(&mut self, ctx: &egui::Context) {
        if self.installed {
            return;
        }
        self.installed = true;
        let injected = self.injected.clone();
        ctx.on_end_pass(
            "pkg_convert_primary",
            Arc::new(move |ctx: &egui::Context| {
                if !injected.swap(false, Ordering::SeqCst) {
                    return;
                }
                // Der Kopiertext gehoert in die PRIMARY-Auswahl, nicht in die
                // normale Zwischenablage: aus der Ausgabe herausnehmen.
                let mut texts = Vec::new();
                ctx.output_mut(|output| {
                    output.commands.retain(|command| match command {
                        OutputCommand::CopyText(text) => {
                            texts.push(text.clone());
                            false
                        }
                        _ => true,
                    });
                });
                if let Some(text) = texts.last() {
                    set_primary(text);
                }
            }),
        );
    }

    /// Wird vor jedem Durchlauf mit den rohen Eingaben aufgerufen.
    pub fn on_raw_input(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        let mut copy = false;
        for event in &raw.events {
            if let Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                ..
            } = event
            {
                if *pressed {
                    self.press = Some(*pos);
                } else if let Some(start) = self.press.take() {
                    copy |= is_drag(start, *pos)
                        && egui::text_selection::LabelSelectionState::load(ctx).has_selection();
                }
            }
        }
        if copy {
            self.injected.store(true, Ordering::SeqCst);
            raw.events.push(Event::Copy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn klick_ist_kein_ziehen_und_ein_weg_schon() {
        let a = Pos2::new(10.0, 10.0);
        assert!(!is_drag(a, Pos2::new(11.0, 10.0)));
        assert!(!is_drag(a, a));
        assert!(is_drag(a, Pos2::new(40.0, 10.0)));
        assert!(is_drag(a, Pos2::new(10.0, 14.0)));
    }
}
