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
        if GetGUIThreadInfo(tid, &mut gti).is_ok()
            && !gti.hwndFocus.0.is_null()
            // (the shared browser's windows have one thread: its focus may be in another agent's)
            && !crate::share::foreign(gti.hwndFocus)
        {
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

/// A dialog's command (`IDOK` 1, `IDCANCEL` 2) posted to it, as its button sends it when
/// pressed: the dialog does it in its own time (a message it shows then waits on nobody here).
pub fn post_command(dialog: HWND, id: usize) -> Result<(), String> {
    // SAFETY: a pure query of the dialog's child by its id.
    let button = unsafe { GetDlgItem(Some(dialog), id as i32) }
        .map(|h| h.0 as isize)
        .unwrap_or(0);
    // BN_CLICKED (0) in the high word, the button's handle as a press sends it
    post(dialog, WM_COMMAND, id, button)
}

/// The text box with control id `id` in `dialog` (the box itself, or the edit inside a combo
/// box of that id), by its windows: no UI Automation.
pub fn dialog_box(dialog: HWND, id: i32) -> Option<HWND> {
    let mut all: Vec<isize> = Vec::new();
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        // SAFETY: l is the Vec passed below, alive for the call.
        unsafe { (*(l.0 as *mut Vec<isize>)).push(h.0 as isize) };
        true.into()
    }
    // SAFETY: the callback only pushes into the Vec, alive until it returns.
    unsafe {
        let _ = EnumChildWindows(
            Some(dialog),
            Some(each),
            LPARAM(&mut all as *mut Vec<isize> as isize),
        );
    }
    let id_of = |h: HWND| unsafe { GetDlgCtrlID(h) };
    let is_edit = |h: HWND| crate::win::class_of(h).eq_ignore_ascii_case("Edit");
    let edits = all
        .iter()
        .map(|h| HWND(*h as *mut _))
        .filter(|h| is_edit(*h));
    let mut fallback = None;
    for e in edits {
        if id_of(e) == id {
            return Some(e);
        }
        // the edit of a combo box (or a ComboBoxEx's combo box) of that id
        let mut up = e;
        for _ in 0..3 {
            // SAFETY: a pure query.
            up = match unsafe { GetParent(up) } {
                Ok(p) if p != dialog => p,
                _ => break,
            };
            if id_of(up) == id {
                fallback.get_or_insert(e);
                break;
            }
        }
    }
    fallback
}

/// `text` put in the text box `h` (`WM_SETTEXT`), waited on up to `ms`: a file dialog that is
/// still filling its folder view takes a moment. Ok once the box has it.
pub fn set_text_waiting(h: HWND, text: &str, ms: u32) -> Result<(), String> {
    let w = crate::util::wide(text);
    // SAFETY: a NUL-terminated buffer alive for the call; bounded by the timeout.
    let r = unsafe {
        SendMessageTimeoutW(
            h,
            WM_SETTEXT,
            WPARAM(0),
            LPARAM(w.as_ptr() as isize),
            SMTO_NORMAL,
            ms,
            None,
        )
    };
    if r.0 == 0 {
        Err("it didn't take the text in time (busy or hung)".into())
    } else {
        Ok(())
    }
}

/// How many characters the text box `h` holds (`WM_GETTEXTLENGTH`: GetWindowText reads no box
/// of another process); None when it didn't answer.
pub fn text_length(h: HWND) -> Option<usize> {
    let mut out = 0usize;
    // SAFETY: a query message, bounded by the timeout.
    let r = unsafe {
        SendMessageTimeoutW(
            h,
            WM_GETTEXTLENGTH,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            1000,
            Some(&mut out),
        )
    };
    (r.0 != 0).then_some(out)
}

/// Ask a window to close, as its Close button does (a dialog takes it as Cancel).
pub fn post_close(h: HWND) -> Result<(), String> {
    post(h, WM_CLOSE, 0, 0)
}

/// One message sent (not posted) to `h`: handled by the window before this returns, so what
/// is sent next comes after it. A hung app is said, not waited on.
fn send(h: HWND, m: u32, w: usize, l: isize) -> Result<(), String> {
    // SAFETY: a message to a window handle of this thread's desktop, bounded by the timeout.
    let r = unsafe {
        SendMessageTimeoutW(
            h,
            m,
            WPARAM(w),
            LPARAM(l),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            2000,
            None,
        )
    };
    if r.0 == 0 {
        Err("the window didn't take the keys in time (busy or hung)".into())
    } else {
        Ok(())
    }
}

/// `text` as characters sent to `h` one at a time, each handled before the next (a line break
/// sent with [`shift_enter`] stays in its place among them). A page hears each as a typed
/// character (its `input` event); `\r` is dropped.
pub fn send_text(h: HWND, text: &str) -> Result<(), String> {
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => shift_enter(h)?,
            _ => {
                let mut b = [0u16; 2];
                for u in ch.encode_utf16(&mut b).iter() {
                    send(h, WM_CHAR, *u as usize, 1)?;
                }
            }
        }
    }
    Ok(())
}

/// A key with no modifier (Delete, Backspace), sent: down, then up.
pub fn send_key(h: HWND, vk: u16) -> Result<(), String> {
    send(h, WM_KEYDOWN, vk as usize, key_lparam(vk, false, false))?;
    send(h, WM_KEYUP, vk as usize, key_lparam(vk, true, false))
}

/// A line break as Shift+Enter, never a bare Enter (in a chat box Enter sends). A browser reads
/// Shift from its thread's key state, not from the message: this thread's input is joined to
/// the window's thread for the key, Shift is down in that shared state while the Enter is
/// handled, and the state is put back before they part. Refused (nothing sent) when the
/// threads can't be joined. For a window on a hidden desktop only: on the owner's desktop that
/// shared state would be their own keyboard's.
pub fn shift_enter(h: HWND) -> Result<(), String> {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardState, SetKeyboardState, VK_LSHIFT, VK_RETURN, VK_SHIFT,
    };
    if !crate::desktop::on_hidden() {
        return Err("a line break is typed as Shift+Enter only on a hidden desktop (on the owner's screen Shift would be their keyboard's)".into());
    }
    // SAFETY: the input states are joined only for the key and parted on every path; the key
    // state is read, changed for Shift, and put back as it was.
    unsafe {
        let theirs = GetWindowThreadProcessId(h, None);
        let mine = GetCurrentThreadId();
        if theirs == 0 || theirs == mine || !AttachThreadInput(mine, theirs, true).as_bool() {
            return Err("the line break was not typed: Shift+Enter could not be given to the window (a bare Enter may send)".into());
        }
        let mut was = [0u8; 256];
        let got = GetKeyboardState(&mut was).is_ok();
        let mut keys = was;
        keys[VK_SHIFT.0 as usize] = 0x80;
        keys[VK_LSHIFT.0 as usize] = 0x80;
        let set = got && SetKeyboardState(&keys).is_ok();
        let done = if set {
            let shift = VK_SHIFT.0;
            let enter = VK_RETURN.0;
            send(
                h,
                WM_KEYDOWN,
                shift as usize,
                key_lparam(shift, false, false),
            )
            .and_then(|_| {
                send(
                    h,
                    WM_KEYDOWN,
                    enter as usize,
                    key_lparam(enter, false, false),
                )
            })
            .and_then(|_| send(h, WM_CHAR, 13, key_lparam(enter, false, false)))
            .and_then(|_| send(h, WM_KEYUP, enter as usize, key_lparam(enter, true, false)))
        } else {
            Err("the line break was not typed: Shift could not be held for it (a bare Enter may send)".into())
        };
        if got {
            let _ = SetKeyboardState(&was);
        }
        if set {
            let shift = VK_SHIFT.0;
            let _ = send(h, WM_KEYUP, shift as usize, key_lparam(shift, true, false));
        }
        let _ = AttachThreadInput(mine, theirs, false);
        done
    }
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
