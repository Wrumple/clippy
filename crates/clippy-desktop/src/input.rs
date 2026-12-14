//! Real input (SendInput): the owner's own pointer and keyboard, so it comes last - after
//! UI Automation's patterns. The pointer is put back where the owner left it after a click
//! (unless asked not to). Refused outright: anything aimed at a private window (a password
//! manager, an app listed as private), and anything while the session's screen isn't showing
//! (locked, disconnected, a saver, the secure desktop: lockstate.rs). A fullscreen game in front
//! refuses too unless `force` (the owner may be playing).

use crate::util::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON, SetCursorPos};

fn send(inputs: &[INPUT]) -> Result<(), String> {
    crate::desktop::guard_real("SendInput")?;
    // SAFETY: an array of fully built INPUT records.
    let n = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() {
        // said by its cause: the session's state, else an administrator's window in front (UIPI)
        let front = crate::win::foreground();
        let pid = crate::win::pid_of(windows::Win32::Foundation::HWND(
            front as *mut core::ffi::c_void,
        ));
        let elevated = front != 0 && crate::win::runs_elevated(pid) == Some(true);
        return Err(crate::lockstate::input_blocked(
            crate::win::state(),
            elevated,
        ));
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                mouseData: data as u32,
                ..Default::default()
            },
        },
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if EXTENDED.contains(&vk.0) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn unit(c: u16, up: bool) -> INPUT {
    let flags = KEYEVENTF_UNICODE
        | if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: c,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Keys that need the extended flag to mean the navigation key, not the keypad one.
const EXTENDED: &[u16] = &[
    0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x5B, 0x5C, 0xA3, 0xA5, 0x6F, 0x90,
];

pub fn vk_of(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_lowercase();
    let v = match n.as_str() {
        "ctrl" | "control" => 0x11,
        "shift" => 0x10,
        "alt" | "menu" => 0x12,
        "win" | "windows" | "meta" | "super" | "cmd" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "backspace" | "back" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "capslock" => 0x14,
        "printscreen" | "prtsc" => 0x2C,
        "apps" | "contextmenu" => 0x5D,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "volumemute" | "mute" => 0xAD,
        "playpause" => 0xB3,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "comma" => 0xBC,
        "period" => 0xBE,
        _ => {
            if let Some(f) = n
                .strip_prefix('f')
                .and_then(|d| d.parse::<u16>().ok())
                .filter(|d| (1..=24).contains(d))
            {
                return Some(0x6F + f);
            }
            let mut cs = n.chars();
            let (Some(c), None) = (cs.next(), cs.next()) else {
                return None;
            };
            if c.is_ascii_alphanumeric() {
                return Some(c.to_ascii_uppercase() as u16);
            }
            // SAFETY: a pure keyboard-layout lookup.
            let r = unsafe { VkKeyScanW(c as u16) };
            if r == -1 {
                return None;
            }
            (r as u16) & 0xFF
        }
    };
    Some(v)
}

/// "ctrl+shift+s" into its keys, modifiers first.
pub fn parse_combo(combo: &str) -> Result<Vec<u16>, String> {
    let c = combo.trim();
    let parts: Vec<&str> = if c == "+" {
        vec!["plus"]
    } else {
        c.split('+').filter(|p| !p.is_empty()).collect()
    };
    if parts.is_empty() {
        return Err("empty key".into());
    }
    parts
        .iter()
        .map(|p| vk_of(p).ok_or_else(|| format!("unknown key {p:?}")))
        .collect()
}

pub fn press_combo(combo: &str) -> Result<(), String> {
    let vks = parse_combo(combo)?;
    let mut ins: Vec<INPUT> = vks.iter().map(|v| key(VIRTUAL_KEY(*v), false)).collect();
    ins.extend(vks.iter().rev().map(|v| key(VIRTUAL_KEY(*v), true)));
    send(&ins)
}

/// Type text as characters (layout-independent): each UTF-16 unit down and up; newlines as
/// Enter, tabs as Tab.
pub fn type_text(text: &str) -> Result<(), String> {
    let mut ins = Vec::with_capacity(text.len() * 2);
    for ch in text.chars() {
        match ch {
            '\n' => {
                ins.push(key(VK_RETURN, false));
                ins.push(key(VK_RETURN, true));
            }
            '\r' => {}
            '\t' => {
                ins.push(key(VK_TAB, false));
                ins.push(key(VK_TAB, true));
            }
            _ => {
                let mut buf = [0u16; 2];
                for u in ch.encode_utf16(&mut buf).iter() {
                    ins.push(unit(*u, false));
                    ins.push(unit(*u, true));
                }
            }
        }
    }
    // in chunks: a very long SendInput can be cut short by the input queue
    for chunk in ins.chunks(200) {
        send(chunk)?;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    Ok(())
}

fn buttons(which: &str) -> Result<(MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS), String> {
    // SAFETY: a pure metric. Swapped buttons: SendInput's "left" is the physical left, which the
    // owner set to mean right-click; flip so "left" means primary.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (l, r) = (
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    );
    Ok(match which {
        "left" | "primary" | "" => {
            if swapped {
                r
            } else {
                l
            }
        }
        "right" | "secondary" => {
            if swapped {
                l
            } else {
                r
            }
        }
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        o => return Err(format!("button {o:?}: left, right or middle")),
    })
}

pub fn move_to(x: i32, y: i32) -> Result<(), String> {
    crate::desktop::guard_real("moving the pointer")?;
    // SAFETY: moves the cursor (physical pixels: the process is per-monitor DPI aware).
    unsafe { SetCursorPos(x, y) }.map_err(|e| e.message())
}

pub fn click(x: i32, y: i32, button: &str, count: u32) -> Result<(), String> {
    let (down, up) = buttons(button)?;
    move_to(x, y)?;
    std::thread::sleep(std::time::Duration::from_millis(15));
    for i in 0..count.clamp(1, 3) {
        send(&[mouse(down, 0), mouse(up, 0)])?;
        if i + 1 < count {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    Ok(())
}

pub fn drag(from: (i32, i32), to: (i32, i32), button: &str) -> Result<(), String> {
    let (down, up) = buttons(button)?;
    move_to(from.0, from.1)?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    send(&[mouse(down, 0)])?;
    let steps = 12;
    for s in 1..=steps {
        let x = from.0 + (to.0 - from.0) * s / steps;
        let y = from.1 + (to.1 - from.1) * s / steps;
        move_to(x, y)?;
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    send(&[mouse(up, 0)])
}

/// Wheel at a point: `dy` notches (positive = up, like the wheel), `dx` sideways.
pub fn scroll(x: i32, y: i32, dy: i32, dx: i32) -> Result<(), String> {
    move_to(x, y)?;
    if dy != 0 {
        send(&[mouse(MOUSEEVENTF_WHEEL, dy.clamp(-50, 50) * 120)])?;
    }
    if dx != 0 {
        send(&[mouse(MOUSEEVENTF_HWHEEL, dx.clamp(-50, 50) * 120)])?;
    }
    Ok(())
}

/// The point must lie on a monitor.
pub fn on_screen(x: i32, y: i32) -> bool {
    let v = crate::win::virtual_screen();
    Rect::new(v.l, v.t, v.r, v.b).contains(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_parse_modifiers_and_keys() {
        assert_eq!(parse_combo("ctrl+s").unwrap(), vec![0x11, b'S' as u16]);
        assert_eq!(
            parse_combo("Ctrl+Shift+Esc").unwrap(),
            vec![0x11, 0x10, 0x1B]
        );
        assert_eq!(parse_combo("f5").unwrap(), vec![0x74]);
        assert_eq!(parse_combo("+").unwrap(), vec![0xBB]);
        assert!(parse_combo("ctrl+nonsense").is_err());
    }
}
