//! Smooth Unicode-safe auto-typing engine using Windows `SendInput`.

use crate::config::AutoTypeSpeed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoTypeOutcome {
    Typed,
    Cancelled,
    BlockedByAppFilter(String),
    BlockedByElevation,
    Unsupported,
}

const ALLOWED_BROWSER_EXES: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "arc.exe",
    "vivaldi.exe",
    "chromium.exe",
    "librewolf.exe",
    "waterfox.exe",
    "zen.exe",
    // Allow our own host apps so the in-app Interactive Test Playground works seamlessly.
    "keymail.exe",
    "velo.exe",
    "flectar-mail.exe",
];

pub fn is_allowed_process_name(exe_name: &str) -> bool {
    let lower = exe_name.trim().to_ascii_lowercase();
    ALLOWED_BROWSER_EXES.iter().any(|allowed| *allowed == lower)
}

/// Types `text` smoothly character-by-character into the currently focused field.
/// Uses `KEYEVENTF_UNICODE` so it is 100% immune to Arabic/English keyboard layout.
#[cfg(target_os = "windows")]
pub fn type_text(
    text: &str,
    speed: AutoTypeSpeed,
    browsers_only: bool,
    press_enter: bool,
) -> AutoTypeOutcome {
    use std::time::Duration;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, SendInput, VK_ESCAPE, VK_RETURN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    if text.is_empty() {
        return AutoTypeOutcome::Typed;
    }

    if browsers_only {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return AutoTypeOutcome::BlockedByAppFilter("no active window".into());
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !handle.is_null() {
                    let mut buf = [0_u16; 512];
                    let mut len = buf.len() as u32;
                    let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
                    CloseHandle(handle);
                    if ok != 0 {
                        let full = String::from_utf16_lossy(&buf[..len as usize]);
                        let exe = full.rsplit(['\\', '/']).next().unwrap_or(&full);
                        if !is_allowed_process_name(exe) {
                            return AutoTypeOutcome::BlockedByAppFilter(exe.to_owned());
                        }
                    }
                }
            }
        }
    }

    let delay = Duration::from_millis(speed.delay_ms());
    // Tiny initial pause ensures the user's click/release has settled.
    std::thread::sleep(Duration::from_millis(65));

    for code_unit in text.encode_utf16() {
        // Instant Esc abort.
        if unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) } < 0 {
            return AutoTypeOutcome::Cancelled;
        }
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: code_unit,
                    dwFlags: KEYEVENTF_UNICODE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: 0,
                    wScan: code_unit,
                    dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let pair = [down, up];
        let sent = unsafe { SendInput(2, pair.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            return AutoTypeOutcome::BlockedByElevation;
        }
        std::thread::sleep(delay);
    }

    if press_enter {
        let down = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_RETURN,
                    wScan: 0,
                    dwFlags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let up = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_RETURN,
                    wScan: 0,
                    dwFlags: KEYEVENTF_KEYUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let pair = [down, up];
        unsafe {
            SendInput(2, pair.as_ptr(), std::mem::size_of::<INPUT>() as i32);
        }
    }

    AutoTypeOutcome::Typed
}

#[cfg(not(target_os = "windows"))]
pub fn type_text(
    _text: &str,
    _speed: AutoTypeSpeed,
    _browsers_only: bool,
    _press_enter: bool,
) -> AutoTypeOutcome {
    AutoTypeOutcome::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_filter_allows_browsers_and_self_only() {
        assert!(is_allowed_process_name("chrome.exe"));
        assert!(is_allowed_process_name("msedge.exe"));
        assert!(is_allowed_process_name("keymail.exe"));
        assert!(is_allowed_process_name("flectar-mail.exe"));
        assert!(!is_allowed_process_name("discord.exe"));
        assert!(!is_allowed_process_name("WhatsApp.exe"));
    }
}
