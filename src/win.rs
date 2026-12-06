//! Thin wrappers around Win32: keyboard input, window focus, shell launch,
//! autostart registry entry.

use std::path::Path;

use windows::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR};

// ── Keyboard ────────────────────────────────────────────────────────────────

pub const VK_MEDIA_PLAY_PAUSE_: u16 = 0xB3;
pub const VK_MEDIA_NEXT: u16 = 0xB0;
pub const VK_MEDIA_PREV: u16 = 0xB1;
pub const VK_MEDIA_STOP_: u16 = 0xB2;
pub const VK_VOL_MUTE: u16 = 0xAD;
pub const VK_VOL_DOWN: u16 = 0xAE;
pub const VK_VOL_UP: u16 = 0xAF;

/// Keys that need KEYEVENTF_EXTENDEDKEY. ConsoleDeck set the flag for *every*
/// key, which makes some applications see e.g. "right ctrl" or ignore letters.
fn is_extended(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PageUp, PageDown, End, Home, arrows
            | 0x2C | 0x2D | 0x2E // PrintScreen, Insert, Delete
            | 0x5B | 0x5C | 0x5D // Win keys, Apps
            | 0x6F // Numpad divide
            | 0x90 // NumLock
            | 0xA3 | 0xA5 // right ctrl / alt
            | 0xA6..=0xB7 // browser, volume and media keys
    )
}

fn key_input(vk: u16, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// Press and release a single virtual key.
pub fn tap_key(vk: u16) {
    send_chord(&[vk]);
}

/// Presses keys in order, then releases them in reverse order.
pub fn send_chord(vks: &[u16]) {
    let mut inputs: Vec<INPUT> = vks.iter().map(|&vk| key_input(vk, false)).collect();
    inputs.extend(vks.iter().rev().map(|&vk| key_input(vk, true)));
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Parses a combination like `ctrl+shift+m`, `win+left`, `alt+f4`, `ctrl+plus`.
/// Unknown keys are an error instead of being silently skipped.
pub fn parse_hotkey(combo: &str) -> Result<Vec<u16>, String> {
    let mut modifiers: Vec<u16> = Vec::new();
    let mut keys: Vec<u16> = Vec::new();
    let parts: Vec<&str> = combo.split('+').map(str::trim).collect();
    if parts.iter().all(|p| p.is_empty()) {
        return Err("Keine Taste angegeben".into());
    }
    for part in parts {
        if part.is_empty() {
            return Err("Leerer Tastenteil – für „+“ bitte „plus“ schreiben".into());
        }
        let lower = part.to_lowercase();
        let modifier = match lower.as_str() {
            "ctrl" | "control" | "strg" => Some(0x11),
            "shift" | "umschalt" => Some(0x10),
            "alt" => Some(0x12),
            "altgr" => Some(0xA5),
            "win" | "windows" | "super" | "meta" => Some(0x5B),
            _ => None,
        };
        if let Some(m) = modifier {
            if !modifiers.contains(&m) {
                modifiers.push(m);
            }
            continue;
        }
        let vk = named_key(&lower).or_else(|| char_key(part, &mut modifiers));
        match vk {
            Some(vk) => keys.push(vk),
            None => return Err(format!("Unbekannte Taste „{part}“")),
        }
    }
    if keys.is_empty() {
        return Err("Nur Modifier angegeben – es fehlt eine Taste".into());
    }
    modifiers.extend(keys);
    Ok(modifiers)
}

fn named_key(k: &str) -> Option<u16> {
    let vk = match k {
        "space" | "leertaste" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "backspace" | "back" => 0x08,
        "del" | "delete" | "entf" => 0x2E,
        "ins" | "insert" | "einfg" => 0x2D,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "home" | "pos1" => 0x24,
        "end" | "ende" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "print" | "printscreen" | "druck" => 0x2C,
        "pause" => 0x13,
        "capslock" => 0x14,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "apps" | "menu" => 0x5D,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "volumeup" => VK_VOL_UP,
        "volumedown" => VK_VOL_DOWN,
        "volumemute" => VK_VOL_MUTE,
        "playpause" => VK_MEDIA_PLAY_PAUSE_,
        "nexttrack" => VK_MEDIA_NEXT,
        "prevtrack" => VK_MEDIA_PREV,
        _ => {
            if let Some(n) = k.strip_prefix("num").and_then(|n| n.parse::<u16>().ok()) {
                return (n <= 9).then_some(0x60 + n);
            }
            if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
                return (1..=24).contains(&n).then_some(0x70 + n - 1);
            }
            return None;
        }
    };
    Some(vk)
}

/// Maps a single character through the active keyboard layout (so `z`, `ß`,
/// `#` work on non-US layouts too). Adds shift/ctrl/alt if the layout needs them.
fn char_key(part: &str, modifiers: &mut Vec<u16>) -> Option<u16> {
    let mut chars = part.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let mut buf = [0u16; 2];
    let units = c.encode_utf16(&mut buf);
    if units.len() != 1 {
        return None;
    }
    let res = unsafe { VkKeyScanW(units[0]) };
    if res == -1 {
        return None;
    }
    let vk = (res as u16) & 0xFF;
    let shift_state = ((res as u16) >> 8) & 0xFF;
    // Letters are given lower case; only add shift for symbols that need it.
    if shift_state & 1 != 0 && !c.is_alphabetic() && !modifiers.contains(&0x10) {
        modifiers.push(0x10);
    }
    if shift_state & 6 == 6 && !modifiers.contains(&0xA5) {
        modifiers.push(0xA5); // AltGr
    }
    Some(vk)
}

// ── Windows / shell ────────────────────────────────────────────────────────

/// Brings the first visible top-level window whose title contains `hint`
/// (case-insensitive) to the foreground. Returns false if none was found.
pub fn focus_window(hint: &str) -> bool {
    struct Search {
        hint: String,
        own_pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(lparam.0 as *mut Search);
            if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok_and(|h| !h.is_invalid()) {
                return TRUE;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == search.own_pid {
                return TRUE;
            }
            let mut buf = [0u16; 512];
            let len = GetWindowTextW(hwnd, &mut buf);
            if len <= 0 {
                return TRUE;
            }
            let title = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            if title.contains(&search.hint) {
                search.found = Some(hwnd);
                return BOOL(0);
            }
            TRUE
        }
    }

    let mut search = Search {
        hint: hint.trim().to_lowercase(),
        own_pid: unsafe { GetCurrentProcessId() },
        found: None,
    };
    if search.hint.is_empty() {
        return false;
    }
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut search as *mut _ as isize));
    }
    let Some(hwnd) = search.found else { return false };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // Windows refuses SetForegroundWindow from a background process unless
        // it "received the last input". A synthetic ALT tap satisfies that –
        // without it ConsoleDeck's focus feature often just flashed the taskbar.
        send_chord(&[0x12]);
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

/// Opens a file, program, shortcut or URL with the shell.
/// For files the working directory is set to the file's folder (many programs
/// expect that; ConsoleDeck started them in its own directory).
pub fn shell_open(target: &str) -> Result<(), String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("Kein Ziel angegeben".into());
    }
    let dir = Path::new(target)
        .parent()
        .filter(|p| p.is_dir())
        .map(|p| HSTRING::from(p.as_os_str()));
    let file = HSTRING::from(target);
    let res = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &file,
            PCWSTR::null(),
            dir.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null()),
            SW_SHOWNORMAL,
        )
    };
    if res.0 as isize > 32 { Ok(()) } else { Err(format!("„{target}“ konnte nicht geöffnet werden")) }
}

/// Adds `https://` when the user typed just a domain.
pub fn normalize_url(url: &str) -> String {
    let url = url.trim();
    if url.is_empty() || url.contains("://") || url.starts_with("mailto:") {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

// ── Autostart ───────────────────────────────────────────────────────────────

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "RustDeck";

pub fn autostart_enabled() -> bool {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    hkcu.open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

pub fn set_autostart(enable: bool) -> std::io::Result<()> {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(RUN_KEY)?;
    if enable {
        let exe = std::env::current_exe()?;
        key.set_value(RUN_VALUE, &format!("\"{}\" --silent", exe.display()))
    } else {
        match key.delete_value(RUN_VALUE) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys() {
        assert_eq!(parse_hotkey("ctrl+shift+f5").unwrap(), vec![0x11, 0x10, 0x74]);
        assert_eq!(parse_hotkey("Win + Left").unwrap(), vec![0x5B, 0x25]);
        assert!(parse_hotkey("ctrl+").is_err());
        assert!(parse_hotkey("ctrl+shift").is_err());
        assert!(parse_hotkey("ctrl+blub").is_err());
        assert_eq!(normalize_url("example.com"), "https://example.com");
    }
}
