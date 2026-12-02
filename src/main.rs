mod annotation;
mod capture;
mod clipboard;
mod editor;
mod overlay;
mod theme;
mod window_control;

use std::time::Duration;

use anyhow::Result;
use eframe::egui;

fn print_help() {
    println!(
        "pop-snip — Minimal Windows-style Snipping Tool for Pop!_OS (COSMIC / Wayland)\n\
         \n\
         USAGE:\n\
         \tpop-snip [OPTIONS]\n\
         \n\
         OPTIONS:\n\
         \t-n, --new              Start immediately in capture overlay mode\n\
         \t-d, --delay <SECS>     Wait <SECS> seconds before capturing (0, 3, 5, 10)\n\
         \t-h, --help             Print this help message"
    );
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut start_new = false;
    let mut delay_secs: u64 = 0;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--serve-clipboard" => {
                return clipboard::serve_clipboard_from_stdin();
            }
            "-n" | "--new" => start_new = true,
            "-d" | "--delay" => {
                if let Some(val) = args.next() {
                    delay_secs = val.parse().unwrap_or(0);
                }
            }
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            _ => {}
        }
    }

    let cosmic_theme = theme::CosmicTheme::load_from_cosmic();

    // If launched with `--new` (e.g. from `+ New` or a COSMIC keyboard shortcut),
    // capture first and only open the editor window if the user didn't press Esc.
    let initial_snip = if start_new {
        let wait = Duration::from_secs(delay_secs);
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        let outputs = capture::capture_all_outputs()?;
        match overlay::select_region(outputs, cosmic_theme.accent_bgra())? {
            Some(snip) => Some(snip),
            None => return Ok(()), // User pressed Esc / right-click — exit silently.
        }
    } else {
        None
    };

    let win_size = if let Some(ref s) = initial_snip {
        // Fit the window comfortably around the snip, clamped to sensible bounds.
        let w = (s.width as f32 + 64.0).clamp(720.0, 1280.0);
        let h = (s.height as f32 + 136.0).clamp(440.0, 860.0);
        [w, h]
    } else {
        [780.0, 480.0]
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pop Snip")
            .with_app_id("pop-snip")
            .with_transparent(cosmic_theme.frosted_windows)
            .with_inner_size(win_size)
            .with_min_inner_size([630.0, 280.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Pop Snip",
        native_options,
        Box::new(move |cc| {
            cosmic_theme.apply_to_egui(&cc.egui_ctx);
            let frosted = if cosmic_theme.frosted_windows {
                window_control::enable_frosted_glass(cc).ok()
            } else {
                None
            };
            Ok(Box::new(editor::SnipApp::new(
                initial_snip,
                delay_secs,
                cosmic_theme,
                frosted,
            )))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {e}"))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a live Wayland session (image-copy-capture)"]
    fn live_capture_and_annotation_pipeline() {
        let outputs =
            capture::capture_all_outputs().expect("Wayland output capture should succeed");
        assert!(!outputs.is_empty(), "expected at least one Wayland output");
        let first = &outputs[0];
        assert!(first.width > 0 && first.height > 0);
        assert_eq!(first.rgba.len(), (first.width * first.height * 4) as usize);

        let snip =
            capture::SnipImage::crop_from(first, 0, 0, 200.min(first.width), 150.min(first.height));
        let anns = vec![
            annotation::Annotation::Freehand {
                points: vec![(10.0, 10.0), (80.0, 50.0), (140.0, 30.0)],
                color: [239, 68, 68, 255],
                width: 4.0,
                is_highlighter: false,
            },
            annotation::Annotation::Arrow {
                start: (20.0, 100.0),
                end: (160.0, 80.0),
                color: [56, 189, 248, 255],
                width: 4.0,
            },
        ];
        let flat = annotation::flatten_to_rgba(snip.width, snip.height, &snip.rgba, &anns)
            .expect("flatten_to_rgba should succeed");
        let png = annotation::encode_png(snip.width, snip.height, &flat)
            .expect("encode_png should succeed");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "valid PNG header");
    }
}
