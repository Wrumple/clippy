//! Window-targeted input for a hidden desktop: messages posted to the window under a point or
//! the window holding the keyboard focus, never SendInput. The owner's pointer, keyboard and
//! foreground are not involved at all (SendInput would go to the input desktop, their screen).
//!
//! What it can't do: anything an app reads from the global input state instead of the message
//! (GetKeyState for Ctrl+S accelerators, GetCursorPos for hover effects), and apps that read raw
//! input. UI Automation (`act`) comes first for that reason; this is for canvases, menus and
//! custom controls that take plain mouse and key messages.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW};
use windows::Win32::UI::WindowsAndMessaging::*;

fn post(h: HWND, m: u32, w: usize, l: isize) -> Result<(), String> {
    // SAFETY: a window message to a handle on this thread's desktop; failure is reported.
    unsafe { PostMessageW(Some(h), m, WPARAM(w), LPARAM(l)) }
        .map_err(|e| format!("couldn't post to the window: {}", e.message()))
}

fn pt_lparam(x: i32, y: i32) -> isize {
    (((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF)) as i32 as isize
}

/// The innermost window at a screen point (on this thread's desktop).
pub fn window_at(x: i32, y: i32) -> Option<HWND> {
    // SAFETY: a pure query.
    let h = unsafe { WindowFromPoint(POINT { x, y }) };
    (!h.0.is_null()).then_some(h)
}

/// The innermost window of top-level window `top` at a screen point. For a ghost app: its
/// windows are click-through, so [`window_at`] answers with the OWNER's window under the point.
pub fn window_in(top: HWND, x: i32, y: i32) -> HWND {
    let mut h = top;
    for _ in 0..32 {
        let (cx, cy) = client(h, x, y);
        // SAFETY: a pure query on a window handle.
        let c = unsafe {
            ChildWindowFromPointEx(
                h,
                POINT { x: cx, y: cy },
                CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
            )
        };
        if c.0.is_null() || c == h {
            break;
        }
        h = c;
    }
    h
}

fn client(h: HWND, x: i32, y: i32) -> (i32, i32) {
    let mut p = POINT { x, y };
    // SAFETY: converts a point against a window handle; failure leaves it unchanged.
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut p);
    }
    (p.x, p.y)
}

fn buttons(which: &str) -> Result<(u32, u32, usize, u32), String> {
    Ok(match which {
        "left" => (WM_LBUTTONDOWN, WM_LBUTTONUP, 0x0001, WM_LBUTTONDBLCLK),
        "right" => (WM_RBUTTONDOWN, WM_RBUTTONUP, 0x0002, WM_RBUTTONDBLCLK),
        "middle" => (WM_MBUTTONDOWN, WM_MBUTTONUP, 0x0010, WM_MBUTTONDBLCLK),
        o => return Err(format!("button {o:?}: left, right or middle")),
    })
}

pub fn click(h: HWND, x: i32, y: i32, button: &str, count: u32) -> Result<(), String> {
    let (down, up, mk, dbl) = buttons(button)?;
    let (cx, cy) = client(h, x, y);
    let l = pt_lparam(cx, cy);
    post(h, WM_MOUSEMOVE, 0, l)?;
    for i in 0..count.clamp(1, 2) {
        post(h, if i == 0 { down } else { dbl }, mk, l)?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        post(h, up, 0, l)?;
    }
    Ok(())
}

pub fn hover(h: HWND, x: i32, y: i32) -> Result<(), String> {
    let (cx, cy) = client(h, x, y);
    post(h, WM_MOUSEMOVE, 0, pt_lparam(cx, cy))
}

pub fn drag(h: HWND, from: (i32, i32), to: (i32, i32)) -> Result<(), String> {
    let l = |p: (i32, i32)| {
        let (cx, cy) = client(h, p.0, p.1);
        pt_lparam(cx, cy)
    };
    post(h, WM_MOUSEMOVE, 0, l(from))?;
    post(h, WM_LBUTTONDOWN, 1, l(from))?;
    for s in 1..=10 {
        let p = (
            from.0 + (to.0 - from.0) * s / 10,
            from.1 + (to.1 - from.1) * s / 10,
        );
        post(h, WM_MOUSEMOVE, 1, l(p))?;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    post(h, WM_LBUTTONUP, 0, l(to))
}

pub fn scroll(h: HWND, x: i32, y: i32, dy: i32, dx: i32) -> Result<(), String> {
    let l = pt_lparam(x, y);
    let wheel = |notches: i32| ((notches.clamp(-50, 50) * 120) as i16 as u16 as usize) << 16;
    if dy != 0 {
        post(h, WM_MOUSEWHEEL, wheel(dy), l)?;
    }
    if dx != 0 {
        post(h, WM_MOUSEHWHEEL, wheel(dx), l)?;
    }
    Ok(())
}

/// The window that should get keys: the focus inside `top`'s thread, else `top` itself.
pub fn key_target(top: HWND) -> HWND {
    let mut gti = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized out-struct; the thread id comes from the window.
    unsafe {
        let tid = GetWindowThreadProcessId(top, None);
        if GetGUIThreadInfo(tid, &mut gti).is_ok() && !gti.hwndFocus.0.is_null() {
            return gti.hwndFocus;
        }
    }
    top
}

pub fn type_text(h: HWND, text: &str) -> Result<(), String> {
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => post(h, WM_CHAR, 13, 1)?,
            _ => {
                let mut b = [0u16; 2];
                for u in ch.encode_utf16(&mut b).iter() {
                    post(h, WM_CHAR, *u as usize, 1)?;
                }
            }
        }
    }
    Ok(())
}

fn key_lparam(vk: u16, up: bool, alt: bool) -> isize {
    // SAFETY: a pure lookup.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) };
    let mut l: u32 = 1 | (scan << 16);
    if alt {
        l |= 1 << 29;
    }
    if up {
        l |= (1 << 30) | (1 << 31);
    }
    l as i32 as isize
}

/// A combo as key messages: modifiers down, the key, then up in reverse. The key's character
/// is NOT sent as well: the app's own message loop (TranslateMessage) makes it from the key
/// message. As built, Enter, Tab and Backspace were posted as a character too, and every
/// Backspace took two characters (and every Enter was two).
pub fn press_combo(h: HWND, combo: &str) -> Result<(), String> {
    let vks = crate::input::parse_combo(combo)?;
    let alt = vks.contains(&0x12);
    let (dn, up) = if alt {
        (WM_SYSKEYDOWN, WM_SYSKEYUP)
    } else {
        (WM_KEYDOWN, WM_KEYUP)
    };
    for v in &vks {
        post(h, dn, *v as usize, key_lparam(*v, false, alt))?;
    }
    for v in vks.iter().rev() {
        post(h, up, *v as usize, key_lparam(*v, true, alt))?;
    }
    Ok(())
}
