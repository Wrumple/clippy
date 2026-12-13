//! `clippy_ghost.dll`: clippy's helper INSIDE a ghost app (`clippy-desktop` `ghost.rs`).
//!
//! A ghost app runs on the owner's own desktop with every window CLOAKED: Windows keeps
//! drawing the window's picture (so a graphics-card app has one to capture) and shows it
//! nowhere, takes no click for it and gives it no taskbar button. Only a window's own process
//! may cloak it (from outside: access denied), and it has to be done before the window shows:
//! from outside, with transparency, Character Map was measured on the owner's screen for
//! 60 ms, an Electron editor for 46 ms, a Qt slicer for 236 ms. In here it is a plain call on
//! the window's own thread, made
//! as Windows reports the window created.
//!
//! Tried first and dropped (on a Qt + OpenGL app): transparency (a layered window
//! at alpha 0) kept on through Qt's own style changes draws the 3D view BLACK; a window kept
//! off every monitor is never painted (white). Both stay as the fallback where the cloak is
//! refused, which is no worse than no picture.
//!
//! Windows loads this file into a process only through the keeper's in-context WinEvent hook,
//! which names the process: the app the agent started and what that app starts. A process id
//! can be taken again by another program once its process ends, so the file acts only in a
//! process whose environment carries [`MARKER`], which the keeper puts in the app's environment
//! as it starts it (and the app's children inherit): in any other process it does nothing. No
//! dependency, no state but a re-entry flag and that answer, no file, no network.

#![cfg(windows)]
#![allow(non_snake_case, clippy::missing_safety_doc)]

use core::ffi::c_void;
use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// The environment variable the keeper starts a ghost app with (`ghost.rs` `MARKER`).
pub const MARKER: &str = "CLIPPY_GHOST_APP";

/// Whether this process is a ghost app's: 0 not asked yet, 1 yes, 2 no.
static IS_APP: AtomicU8 = AtomicU8::new(0);

/// Whether this process was started as (or by) a ghost app: its environment has [`MARKER`].
fn is_app() -> bool {
    match IS_APP.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let name: Vec<u16> = MARKER.encode_utf16().chain(Some(0)).collect();
            let mut buf = [0u16; 16];
            // SAFETY: a NUL-terminated name and a buffer of the length given.
            let n = unsafe { GetEnvironmentVariableW(name.as_ptr(), buf.as_mut_ptr(), 16) };
            let yes = n > 0;
            IS_APP.store(if yes { 1 } else { 2 }, Ordering::Relaxed);
            yes
        }
    }
}

type Hwnd = *mut c_void;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongPtrW(h: Hwnd, index: i32) -> isize;
    fn SetWindowLongPtrW(h: Hwnd, index: i32, value: isize) -> isize;
    fn SetLayeredWindowAttributes(h: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
    fn SetPropW(h: Hwnd, name: *const u16, value: *mut c_void) -> i32;
    fn GetPropW(h: Hwnd, name: *const u16) -> *mut c_void;
    fn GetWindowThreadProcessId(h: Hwnd, pid: *mut u32) -> u32;
    fn GetAncestor(h: Hwnd, flags: u32) -> Hwnd;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetWindowRect(h: Hwnd, r: *mut Rect) -> i32;
    fn IsWindowUnicode(h: Hwnd) -> i32;
    fn CallWindowProcW(old: *mut c_void, h: Hwnd, msg: u32, w: usize, l: isize) -> isize;
    fn DefWindowProcW(h: Hwnd, msg: u32, w: usize, l: isize) -> isize;
    fn RemovePropW(h: Hwnd, name: *const u16) -> *mut c_void;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(h: Hwnd, attribute: u32, value: *const c_void, size: u32) -> i32;
}

/// DWMWA_CLOAK: Windows keeps drawing the window's picture and shows it nowhere. Only the
/// window's own process may set it.
const DWMWA_CLOAK: u32 = 13;

/// "ClippyGhostCloak": on a ghost window Windows took the cloak for.
const PROP_CLOAK: [u16; 17] = wide(b"ClippyGhostCloak\0");

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleExW(flags: u32, address: *const c_void, module: *mut *mut c_void) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
}

const GWLP_WNDPROC: i32 = -4;
const WM_STYLECHANGING: u32 = 0x007C;
const WM_NCDESTROY: u32 = 0x0082;
/// GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS.
const PIN_FROM_ADDRESS: u32 = 0x1 | 0x4;

/// A RECT.
#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// WM_STYLECHANGING's `lParam`.
#[repr(C)]
struct StyleStruct {
    old: u32,
    new: u32,
}

/// "ClippyGhostProc": the window procedure a ghost window had before [`keep_ghost`].
const PROP_PROC: [u16; 16] = wide(b"ClippyGhostProc\0");

/// WM_WINDOWPOSCHANGING's `lParam`.
#[repr(C)]
struct WindowPos {
    hwnd: Hwnd,
    after: Hwnd,
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: u32,
}

const WM_WINDOWPOSCHANGING: u32 = 0x0046;
const SWP_NOMOVE: u32 = 0x2;

/// How far right of where its app puts it a ghost window is kept: past every monitor (three 4K
/// screens side by side end at 11520), and with a window's width still inside the 16 bits a
/// mouse message has for a screen coordinate (`ghost.rs` `OFF`).
pub const OFF: i32 = 16000;

/// Whether a left edge is where a ghost window is kept.
const fn away(x: i32) -> bool {
    x >= OFF - 8000
}

/// A ghost window's procedure: the app's own, but the window stays without a taskbar button
/// and is never activated, and one Windows took no cloak for is, wherever the app puts it,
/// [`OFF`] to the right of there.
///
/// Qt writes a window's styles anew as it sets its flags (a Qt slicer's main window, 1.3 s
/// after it opened, had lost every style given it at creation). The cloak is no
/// style: it holds.
unsafe extern "system" fn keep_ghost(h: Hwnd, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: `l` is Windows' own STYLESTRUCT / WINDOWPOS for these messages; `old` is the
    // procedure this window had, kept on the window itself.
    unsafe {
        let old = GetPropW(h, PROP_PROC.as_ptr());
        if msg == WM_STYLECHANGING && w as isize == GWL_EXSTYLE as isize && l != 0 {
            let s = l as *mut StyleStruct;
            (*s).new = ((*s).new | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
        }
        if msg == WM_WINDOWPOSCHANGING && l != 0 {
            let p = l as *mut WindowPos;
            if (*p).flags & SWP_NOMOVE == 0
                && !away((*p).x)
                && GetPropW(h, PROP_CLOAK.as_ptr()).is_null()
            {
                (*p).x += OFF;
            }
        }
        if msg == WM_NCDESTROY {
            RemovePropW(h, PROP_PROC.as_ptr());
        }
        if old.is_null() {
            DefWindowProcW(h, msg, w, l)
        } else {
            CallWindowProcW(old, h, msg, w, l)
        }
    }
}

const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;
const WS_CHILD: u32 = 0x4000_0000;
const WS_EX_TRANSPARENT: u32 = 0x20;
const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x4_0000;
const WS_EX_LAYERED: u32 = 0x8_0000;
const WS_EX_NOACTIVATE: u32 = 0x800_0000;
const GA_ROOT: u32 = 2;
const LWA_ALPHA: u32 = 2;
const SWP_NOSIZE_NOZORDER_NOACTIVATE: u32 = 0x1 | 0x4 | 0x10;

/// The extended styles of a ghost window (`ghost.rs` `GHOST_EX`).
pub const GHOST_EX: u32 = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;

/// "ClippyGhost": the mark of a ghost window (`ghost.rs` `PROP`).
const PROP: [u16; 12] = wide(b"ClippyGhost\0");
/// "ClippyGhostEx": the window's own extended styles from before (`ghost.rs` `PROP_EX`).
const PROP_EX: [u16; 14] = wide(b"ClippyGhostEx\0");

const fn wide<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut out = [0u16; N];
    let mut i = 0;
    while i < N {
        out[i] = s[i] as u16;
        i += 1;
    }
    out
}

thread_local! {
    /// A style change tells the app, and what the app does then can report more events.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// The keeper's in-context WinEvent callback (`SetWinEventHook`, the app's process named): every
/// top-level window of this thread that is not a ghost now becomes one. An event Windows hands
/// over out of context (an app of the other bitness: the callback then runs in the keeper) is
/// left to the keeper's own hook.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn clippy_ghost_event(
    _hook: *mut c_void,
    _event: u32,
    h: Hwnd,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if h.is_null() || object != 0 || child != 0 || !is_app() {
        return;
    }
    // SAFETY: plain window calls on a window of this very thread.
    unsafe {
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(h, &mut pid);
        if pid != GetCurrentProcessId() || tid != GetCurrentThreadId() {
            return;
        }
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        if style & WS_CHILD != 0 || GetAncestor(h, GA_ROOT) != h {
            return;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let marked = !GetPropW(h, PROP.as_ptr()).is_null();
        if marked {
            // made a ghost once: from then on its own procedure keeps it one ([`keep_ghost`])
            return;
        }
        if BUSY.with(|b| b.replace(true)) {
            return;
        }
        SetPropW(h, PROP_EX.as_ptr(), (ex as usize | 1 << 32) as *mut c_void);
        let on: i32 = 1;
        let cloaked =
            DwmSetWindowAttribute(h, DWMWA_CLOAK, (&raw const on).cast::<c_void>(), 4) == 0;
        if cloaked {
            // Windows draws it and shows it nowhere: the app's own drawing is left as it is
            SetPropW(h, PROP_CLOAK.as_ptr(), core::ptr::without_provenance_mut(1));
            let quiet = (ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW;
            SetWindowLongPtrW(h, GWL_EXSTYLE, quiet as isize);
        } else {
            // no cloak (no compositor on this desktop): transparent and click-through for as
            // long as the app leaves that be, and kept off every monitor
            SetWindowLongPtrW(
                h,
                GWL_EXSTYLE,
                ((ex | GHOST_EX) & !WS_EX_APPWINDOW) as isize,
            );
            SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        }
        SetPropW(
            h,
            PROP.as_ptr(),
            GetCurrentProcessId() as usize as *mut c_void,
        );
        if IsWindowUnicode(h) != 0 && GetPropW(h, PROP_PROC.as_ptr()).is_null() {
            // the procedure lives in this file: it must never be unloaded under the window
            let mut pinned = core::ptr::null_mut();
            if GetModuleHandleExW(PIN_FROM_ADDRESS, keep_ghost as *const c_void, &mut pinned) != 0 {
                let own = GetWindowLongPtrW(h, GWLP_WNDPROC);
                if own != 0 && SetPropW(h, PROP_PROC.as_ptr(), own as *mut c_void) != 0 {
                    SetWindowLongPtrW(h, GWLP_WNDPROC, keep_ghost as *const () as isize);
                }
            }
        }
        // and off every monitor from now on
        let mut r = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if !cloaked && GetWindowRect(h, &mut r) != 0 && !away(r.left) {
            SetWindowPos(
                h,
                core::ptr::null_mut(),
                r.left + OFF,
                r.top,
                0,
                0,
                SWP_NOSIZE_NOZORDER_NOACTIVATE,
            );
        }
        BUSY.with(|b| b.set(false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            inst: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(h: Hwnd) -> i32;
        fn CreateDesktopW(
            name: *const u16,
            device: *const u16,
            mode: *const c_void,
            flags: u32,
            access: u32,
            sa: *const c_void,
        ) -> *mut c_void;
        fn SetThreadDesktop(desk: *mut c_void) -> i32;
        fn CloseDesktop(desk: *mut c_void) -> i32;
    }

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// The helper does nothing in a process started without the marker (another program that
    /// took an ended app's pid), and makes a window a ghost in one started with it. On a
    /// desktop of the test's own, with a window never shown.
    #[test]
    fn the_helper_acts_only_in_a_process_with_the_marker() {
        let t = std::thread::spawn(|| {
            // SAFETY: a desktop and a window of this thread, closed before it ends.
            unsafe {
                let desk = CreateDesktopW(
                    w("clippy-ghost-test").as_ptr(),
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    0x01FF, // DESKTOP_ALL_ACCESS less what isn't needed
                    core::ptr::null(),
                );
                assert!(!desk.is_null());
                assert!(SetThreadDesktop(desk) != 0);
                let make = || {
                    CreateWindowExW(
                        0,
                        w("Static").as_ptr(),
                        w("ghost test").as_ptr(),
                        0x8000_0000, // WS_POPUP, never shown
                        0,
                        0,
                        100,
                        100,
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                    )
                };
                let a = make();
                assert!(!a.is_null());
                IS_APP.store(0, Ordering::Relaxed);
                clippy_ghost_event(core::ptr::null_mut(), 0x8000, a, 0, 0, 0, 0);
                let unmarked = GetPropW(a, PROP.as_ptr()).is_null();
                // the same process, as one started with the marker
                IS_APP.store(1, Ordering::Relaxed);
                let b = make();
                clippy_ghost_event(core::ptr::null_mut(), 0x8000, b, 0, 0, 0, 0);
                let marked = !GetPropW(b, PROP.as_ptr()).is_null();
                IS_APP.store(0, Ordering::Relaxed);
                DestroyWindow(a);
                DestroyWindow(b);
                CloseDesktop(desk);
                (unmarked, marked)
            }
        });
        let (unmarked, marked) = t.join().unwrap();
        assert!(unmarked, "acted in a process without the marker");
        assert!(marked, "did not act in a process with the marker");
        // and the marker is read from the environment: this test process has none
        assert!(std::env::var_os(MARKER).is_none());
        assert!(!is_app());
    }
}
