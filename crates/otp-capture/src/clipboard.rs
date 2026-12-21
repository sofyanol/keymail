//! Secret clipboard helper with Windows clipboard-history / cloud-sync exclusion
//! and optional automatic clearing after a configurable timeout.

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use std::time::Duration;

/// Copies `text` to the clipboard. When `secret_mode` is true on Windows, excludes the
/// value from Win+V clipboard history, monitoring, and cloud clipboard sync.
/// If `clear_after_secs > 0`, clears the clipboard after that delay only if it still
/// holds the same text.
pub fn copy_code(text: &str, secret_mode: bool, clear_after_secs: u32) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        #[cfg(target_os = "windows")]
        {
            if secret_mode {
                use arboard::SetExtWindows;
                clipboard
                    .set()
                    .exclude_from_monitoring()
                    .exclude_from_cloud()
                    .exclude_from_history()
                    .text(text)
                    .map_err(|e| e.to_string())?;
            } else {
                clipboard.set_text(text).map_err(|e| e.to_string())?;
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = secret_mode;
            clipboard.set_text(text).map_err(|e| e.to_string())?;
        }

        if clear_after_secs > 0 {
            let expected = text.to_owned();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(u64::from(clear_after_secs)));
                if let Ok(mut cb) = arboard::Clipboard::new()
                    && cb.get_text().is_ok_and(|cur| cur == expected)
                {
                    let _ = cb.clear();
                }
            });
        }
        Ok(())
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (secret_mode, clear_after_secs);
        Ok(())
    }
}
