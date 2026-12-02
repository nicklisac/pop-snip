use std::io::{Read, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use wl_clipboard_rs::copy::{MimeType, Options, Source};

/// Copy PNG bytes to the Wayland clipboard reliably.
///
/// Spawns a tiny detached `pop-snip --serve-clipboard` child process so the clipboard
/// remains valid even after the main editor window is closed (until another app
/// replaces the clipboard selection, at which point the helper exits automatically).
pub fn copy_png_to_clipboard(png_bytes: &[u8]) -> Result<()> {
    let exe = std::env::current_exe().context("failed to locate current executable")?;
    let mut child = Command::new(exe)
        .arg("--serve-clipboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("failed to spawn clipboard helper")?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(png_bytes)?;
        // Explicitly drop stdin so the child receives EOF and starts serving immediately.
    }
    // Reap the helper asynchronously when it eventually exits (once superseded by another copy)
    // so we never leave `<defunct>` zombie entries while the editor is open.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Entrypoint for `--serve-clipboard`: reads PNG bytes from stdin and serves `image/png`
/// on the Wayland clipboard until another client takes ownership of the selection.
pub fn serve_clipboard_from_stdin() -> Result<()> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        return Ok(());
    }

    let mut opts = Options::new();
    opts.foreground(true);
    opts.copy(
        Source::Bytes(bytes.into_boxed_slice()),
        MimeType::Specific("image/png".to_string()),
    )
    .context("wl-clipboard-rs failed to serve image/png")?;
    Ok(())
}
