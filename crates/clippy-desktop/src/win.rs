//! Windows and monitors: the top-level window list front to back (facts read without sending
//! the window a message, so a hung app can't hold a call up), the monitors with their scale,
//! picking a window from what an agent says ("Notepad", "chrome.exe", "0x1A2B", "foreground"),
//! window actions, and the session's state (locked, idle, a fullscreen game in front).

use crate::private::{self, Private};
use crate::util::{Rect, clip, hwnd_hex, q};
use serde_json::{Value, json};
use std::collections::HashMap;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

#[derive(Clone, Debug)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub class: String,
    pub pid: u32,
    pub process: String,
    /// The visible frame (DWM's bounds: no invisible resize borders).
    pub rect: Rect,
    pub minimized: bool,
    pub maximized: bool,
    pub topmost: bool,
    pub tool: bool,
    /// Layered or click-through: what lies behind can show through it.
    pub see_through: bool,
    pub private: bool,
    pub private_why: String,
}

impl Win {
    pub fn h(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
    /// The window as one line of the text answers.
    pub fn line(&self) -> String {
        let mut s = format!("{}  {}", hwnd_hex(self.hwnd), self.process);
        if self.private {
            s.push_str(&format!("  [private: {}]", self.private_why));
        } else {
            s.push_str(&format!("  {}", q(&clip(&self.title, 90))));
        }
        if self.minimized {
            s.push_str("  minimized");
        } else {
            s.push_str(&format!("  [{}]", self.rect.short()));
            if self.maximized {
                s.push_str(" max");
            }
        }
        if self.topmost {
            s.push_str(" topmost");
        }
        s
    }
    pub fn json(&self) -> Value {
        if self.private {
            return json!({"hwnd": hwnd_hex(self.hwnd), "process": self.process, "private": self.private_why, "rect": self.rect.json(), "minimized": self.minimized});
        }
        json!({
            "hwnd": hwnd_hex(self.hwnd), "title": self.title, "process": self.process, "pid": self.pid,
            "class": self.class, "rect": self.rect.json(), "minimized": self.minimized,
            "maximized": self.maximized, "topmost": self.topmost,
        })
    }
}

/// A window's title. A console's title is its command line (`cmd /k tool -pS3cret` shows as
/// such), so a console host's title is masked as a process's command line is
/// ([`crate::util::redact_cmdline`]).
pub fn text_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: a buffer we own. For another process's top-level window GetWindowTextW reads the
    // caption Windows keeps itself; it sends no message there.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    let t = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if console_class(&class_of(h)) {
        crate::util::redact_cmdline(&t)
    } else {
        t
    }
}

/// A window class whose title is a command line: the console host's, Windows Terminal's and a
/// pseudo console's.
pub fn console_class(class: &str) -> bool {
    matches!(
        class,
        "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "PseudoConsoleWindow"
    )
}

/// A title as clippy prints it: masked when its window is a console ([`text_of`]); for titles
/// read another way (UI Automation's name of a window).
pub fn shown_title(class: &str, title: &str) -> String {
    if console_class(class) {
        crate::util::redact_cmdline(title)
    } else {
        title.to_string()
    }
}

/// Whether a window of this class gives ONE STILL PICTURE on a hidden desktop: Chromium's
/// (Edge, Chrome, Electron apps, a WebView2 host). Edge on a
/// hidden desktop keeps running (its title counts on, UI Automation reads the page) while every
/// picture of it is the one from its first second - with the GPU on or off, PrintWindow with
/// every flag, redrawn or layered. Windows composes only the desktop that is shown.
pub fn still_on_hidden(class: &str) -> bool {
    class.starts_with("Chrome_WidgetWin")
}

/// What an agent is told about such a window when the browser can't be asked for its picture.
pub const STILL: &str = "its PICTURE here is a STILL of its first moment (Windows does not redraw a Chromium / Edge / Electron / WebView2 window on a hidden desktop): read and drive it with ui_tree and act, which are live. For a LIVE picture start a browser with --remote-debugging-port=0 on its own --user-data-dir=<folder> (clippy then has the browser itself picture the page); an app that takes no such switch needs the AI session (desktop=session; session action=status) or the owner's screen (desktop=real, only on their say-so)";

/// Where a Chromium window's page shows, on the screen: its visible render child window. None
/// when it has none (not Chromium, or a page not yet up).
pub fn page_rect(h: HWND) -> Option<Rect> {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect, IsWindowVisible};
    let class = crate::util::wide("Chrome_RenderWidgetHostHWND");
    let mut after: Option<HWND> = None;
    for _ in 0..64 {
        // SAFETY: a window handle and a class name that outlives the call; a stale handle fails.
        let child =
            unsafe { FindWindowExW(Some(h), after, windows::core::PCWSTR(class.as_ptr()), None) }
                .ok()?;
        if child.is_invalid() {
            return None;
        }
        let mut r = windows::Win32::Foundation::RECT::default();
        // SAFETY: an out-pointer to a local.
        if unsafe { IsWindowVisible(child) }.as_bool()
            && unsafe { GetWindowRect(child, &mut r) }.is_ok()
        {
            let r = Rect::new(r.left, r.top, r.right, r.bottom);
            if !r.empty() {
                return Some(r);
            }
        }
        after = Some(child);
    }
    None
}

pub fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a buffer we own.
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: an out-pointer to a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

pub fn frame_of(h: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: out-pointers to locals of the asked size.
    unsafe {
        if DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut r as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// The window's outer rectangle (what SetWindowPos places: the visible frame and the invisible
/// resize borders around it).
pub fn outer_of(h: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: an out-pointer to a local.
    let _ = unsafe { GetWindowRect(h, &mut r) };
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// The outer rectangle that puts a window's visible frame at `want`, given its frame and outer
/// rectangle now.
pub fn outer_for(want: Rect, frame: Rect, outer: Rect) -> Rect {
    if frame.empty() || outer.empty() {
        return want;
    }
    Rect::new(
        want.l - (frame.l - outer.l),
        want.t - (frame.t - outer.t),
        want.r + (outer.r - frame.r),
        want.b + (outer.b - frame.b),
    )
}

pub fn cloaked(h: HWND) -> bool {
    let mut c = 0u32;
    // SAFETY: an out-pointer to a local u32.
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&mut c as *mut u32).cast(), 4).is_ok() && c != 0
    }
}

/// Whether a window shows (it and its parents are visible).
pub fn visible(h: HWND) -> bool {
    // SAFETY: a pure query; a stale handle is not visible.
    unsafe { IsWindowVisible(h).as_bool() }
}

pub fn is_window(h: HWND) -> bool {
    // SAFETY: a pure check on any value.
    unsafe { IsWindow(Some(h)).as_bool() }
}

/// The top-level window that owns `h` (a child, a popup) - the one the list shows.
pub fn root_of(h: HWND) -> HWND {
    // SAFETY: a pure query.
    let r = unsafe { GetAncestor(h, GA_ROOTOWNER) };
    if r.0.is_null() { h } else { r }
}

pub fn foreground() -> isize {
    // SAFETY: a pure query.
    unsafe { GetForegroundWindow().0 as isize }
}

/// A top-level window that passed [`shown_windows`]: what [`list`] has read of it so far.
struct Shown {
    h: HWND,
    iconic: bool,
    ex: u32,
    style: u32,
    rect: Rect,
}

/// The top-level windows that show (or are minimized), front to back, read from the windows
/// alone: no process is looked at. `all` keeps windows parked off every monitor.
fn shown_windows(all: bool) -> Vec<Shown> {
    let mut hwnds: Vec<isize> = Vec::new();
    unsafe extern "system" fn visit(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec passed below, alive for the whole EnumWindows call.
        let v = unsafe { &mut *(lp.0 as *mut Vec<isize>) };
        v.push(h.0 as isize);
        BOOL(1)
    }
    // SAFETY: the callback only pushes into the vector whose address is passed.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut hwnds as *mut Vec<isize> as isize));
    }
    let screen = virtual_screen();
    // a call on the ghost apps sees their windows and no other, with the styles the app gave
    // them (every ghost window is a tool window by our own hand)
    let ghost_call = crate::desktop::ghost();
    let mut out = Vec::new();
    for raw in hwnds {
        let h = HWND(raw as *mut _);
        // SAFETY: pure queries on a window handle (a vanished one answers false / 0).
        let (visible, iconic, ex, style) = unsafe {
            (
                IsWindowVisible(h).as_bool(),
                IsIconic(h).as_bool(),
                GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
                GetWindowLongPtrW(h, GWL_STYLE) as u32,
            )
        };
        // (a ghost app's window is cloaked by our own helper: it is there all the same)
        if !visible || (cloaked(h) && !crate::ghost::is_ghost(h)) {
            continue;
        }
        if ghost_call && !crate::ghost::is_ghost(h) {
            continue;
        }
        let ex = match crate::ghost::own_ex(h) {
            Some(own) if ghost_call => own,
            _ => ex,
        };
        let rect = frame_of(h);
        if !iconic && rect.empty() {
            continue;
        }
        // parked off every monitor (overlays waiting to show): not on screen, not listed
        // (a ghost window is kept off every monitor: that is where it lives)
        if !iconic && !all && !ghost_call && rect.intersect(&screen).empty() {
            continue;
        }
        out.push(Shown {
            h,
            iconic,
            ex,
            style,
            rect,
        });
    }
    out
}

/// The handles [`list`]`(true, ..)` lists, front to back, read without a look at any process:
/// what a loop that only asks "did the windows change?" reads (a whole [`list`] with its
/// private scan cost 25-150 ms a time on a busy PC, and the settle after an act read it every
/// 20 ms).
pub fn shown_handles() -> Vec<isize> {
    shown_windows(true)
        .into_iter()
        .map(|s| s.h.0 as isize)
        .collect()
}

/// Every top-level window that shows (or is minimized), front to back. `all` adds tool windows
/// and untitled ones (popups, overlays). Processes are named from the scan's own snapshot
/// (`private.names`); one that started since is looked up once.
pub fn list(all: bool, private: &Private) -> Vec<Win> {
    let mut late: Option<HashMap<u32, String>> = None;
    let mut name_of = |pid: u32| -> String {
        if let Some(n) = private.names.get(&pid) {
            return n.clone();
        }
        late.get_or_insert_with(|| {
            private::snapshot()
                .into_iter()
                .map(|p| (p.pid, p.name))
                .collect()
        })
        .get(&pid)
        .cloned()
        .unwrap_or_else(|| "?".into())
    };
    let mut out = Vec::new();
    for Shown {
        h,
        iconic,
        ex,
        style,
        rect,
    } in shown_windows(all)
    {
        let title = text_of(h);
        let tool = ex & WS_EX_TOOLWINDOW.0 != 0;
        let pid = pid_of(h);
        // a private window still counts: its box must be blacked out of screen pictures
        if !all && (tool || title.trim().is_empty()) && !private.has(pid) {
            continue;
        }
        let class = class_of(h);
        let process = name_of(pid);
        // clippy's own question to the owner is theirs alone to answer
        let prompt = own_prompt(&class, &process);
        let is_private = private.has(pid) || prompt;
        out.push(Win {
            hwnd: h.0 as isize,
            title,
            class,
            pid,
            process,
            rect,
            minimized: iconic,
            maximized: style & WS_MAXIMIZE.0 != 0,
            topmost: ex & WS_EX_TOPMOST.0 != 0,
            tool,
            see_through: ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) != 0,
            private: is_private,
            private_why: if prompt {
                "clippy's question to the owner".to_string()
            } else if is_private {
                private.label(pid).to_string()
            } else {
                String::new()
            },
        });
    }
    out
}

/// The parts of the screen where a private window shows: each private window's frame minus
/// the opaque, non-private windows in front of it. A see-through window in front never hides a
/// private one (it shows through).
pub fn private_areas(wins: &[Win]) -> Vec<Rect> {
    let mut covers: Vec<Rect> = Vec::new();
    let mut out = Vec::new();
    for w in wins {
        if w.minimized {
            continue;
        }
        if w.private {
            out.extend(crate::util::minus_all(vec![w.rect], &covers));
        } else if !w.see_through && !w.tool {
            covers.push(w.rect);
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub index: usize,
    pub rect: Rect,
    pub work: Rect,
    pub primary: bool,
    pub scale: u32,
    pub name: String,
}

pub fn monitors() -> Vec<Monitor> {
    let mut hs: Vec<isize> = Vec::new();
    unsafe extern "system" fn visit(m: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec passed below.
        let v = unsafe { &mut *(lp.0 as *mut Vec<isize>) };
        v.push(m.0 as isize);
        BOOL(1)
    }
    // SAFETY: the callback only pushes into the vector whose address is passed.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(visit),
            LPARAM(&mut hs as *mut Vec<isize> as isize),
        );
    }
    let mut out = Vec::new();
    for raw in hs {
        let m = HMONITOR(raw as *mut _);
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: a sized struct we own.
        if !unsafe { GetMonitorInfoW(m, &mut mi.monitorInfo) }.as_bool() {
            continue;
        }
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: out-pointers to locals.
        let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let r = mi.monitorInfo.rcMonitor;
        let w = mi.monitorInfo.rcWork;
        let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(0);
        out.push(Monitor {
            index: 0,
            rect: Rect::new(r.left, r.top, r.right, r.bottom),
            work: Rect::new(w.left, w.top, w.right, w.bottom),
            primary: mi.monitorInfo.dwFlags & 1 != 0,
            scale: dx * 100 / 96,
            name: String::from_utf16_lossy(&mi.szDevice[..n])
                .trim_start_matches("\\\\.\\")
                .to_string(),
        });
    }
    // primary first, then left to right
    out.sort_by_key(|m| (!m.primary, m.rect.l, m.rect.t));
    for (i, m) in out.iter_mut().enumerate() {
        m.index = i;
    }
    out
}

/// The whole desktop across every monitor.
pub fn virtual_screen() -> Rect {
    // SAFETY: pure metrics.
    unsafe {
        Rect::xywh(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: an out-pointer to a local.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn parse_hwnd(s: &str) -> Option<isize> {
    let t = s.trim();
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<usize>().ok()?
    };
    (v != 0).then_some(v as isize)
}

/// How well `w` answers `want` (0 = not at all). Exact title > title starts > process name >
/// title contains > class.
pub fn score(w: &Win, want: &str) -> u32 {
    let want = want.trim().to_lowercase();
    if want.is_empty() {
        return 0;
    }
    let title = w.title.to_lowercase();
    let proc_ = w.process.to_lowercase();
    let stem = proc_.trim_end_matches(".exe");
    let want_stem = want.trim_end_matches(".exe");
    if title == want {
        100
    } else if title.starts_with(&want) {
        80
    } else if stem == want_stem {
        70
    } else if title.contains(&want) {
        60
    } else if stem.contains(want_stem) && want_stem.len() >= 3 {
        40
    } else if w.class.to_lowercase() == want {
        30
    } else {
        0
    }
}

/// The window an agent named: a handle, "foreground"/"active", or words matched against titles,
/// process names and classes (best match, frontmost first). Private windows are never picked.
pub fn resolve(want: &Value, private: &Private) -> Result<Win, String> {
    let wins = list(true, private);
    let text = match want {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => {
            return Err(
                "window: give a handle, \"foreground\", or words from its title or process".into(),
            );
        }
    };
    // a number that is no window here may be a pid (launch answers with one): that process's
    // front window on this desktop
    let by_pid = |n: isize| -> Option<Win> {
        let pid = u32::try_from(n).ok()?;
        let mine = wins.iter().filter(|w| w.pid == pid && !w.private);
        mine.clone()
            .find(|w| !w.tool && !w.title.trim().is_empty() && !w.minimized)
            .or_else(|| mine.clone().find(|w| !w.tool && !w.title.trim().is_empty()))
            .or_else(|| mine.clone().next())
            .cloned()
    };
    let here = windows_here();
    let by_handle = |h: isize| -> Result<Win, String> {
        let hw = HWND(h as *mut _);
        if !is_window(hw) {
            return by_pid(h).ok_or_else(|| {
                format!(
                    "window {}: no such window (closed?), nor a process with a window here",
                    hwnd_hex(h)
                )
            });
        }
        let pid = pid_of(hw);
        if private.own_page.contains(&pid) {
            return Err(private.refusal(pid));
        }
        if private.has(pid) {
            let mut no = format!(
                "that window is private ({}): it is never shown or touched",
                crate::ext::brand().private_kind()
            );
            // the owner may lend their own browser (grant.rs): said where the ask works
            if private.grantable.contains_key(&pid)
                && let Some(hint) = crate::grant::hint(root_of(hw).0 as isize)
            {
                no.push_str("; ");
                no.push_str(&hint);
            }
            return Err(no);
        }
        // SAFETY: a pure query.
        let root = unsafe { GetAncestor(hw, GA_ROOT) };
        if crate::desktop::ghost() && !crate::ghost::is_ghost(root) {
            return Err(format!(
                "window {}: not a ghost app's window (apps desktop=ghost lists them; the owner's own windows are desktop=real)",
                hwnd_hex(h)
            ));
        }
        // A handle names a window on ANY desktop: one from another desktop is refused here
        // (as built a call on the hidden desktop read the owner's desktop icons by handle)
        let root = if root.0.is_null() { hw } else { root };
        if !crate::desktop::ghost() && !here.contains(&(root.0 as isize)) {
            if let Some(w) = by_pid(h) {
                return Ok(w);
            }
            return Err(elsewhere(h));
        }
        if let Some(w) = wins.iter().find(|w| w.hwnd == h) {
            return Ok(w.clone());
        }
        let pid = pid_of(hw);
        Ok(Win {
            hwnd: h,
            title: text_of(hw),
            class: class_of(hw),
            pid,
            process: private::image_path(pid)
                .and_then(|p| p.rsplit('\\').next().map(str::to_string))
                .unwrap_or_default(),
            rect: frame_of(hw),
            // SAFETY: pure queries.
            minimized: unsafe { IsIconic(hw).as_bool() },
            maximized: false,
            topmost: false,
            tool: false,
            see_through: false,
            private: false,
            private_why: String::new(),
        })
    };
    let lower = text.trim().to_lowercase();
    if lower == "foreground" || lower == "active" || lower == "focused" {
        if crate::desktop::on_hidden() || crate::desktop::ghost() {
            // a hidden desktop has no foreground window (GetForegroundWindow answers for the
            // input desktop only, 0 from here): its top window is what `overview` shows in front
            return match front_here(&wins) {
                Some(w) => Ok(w),
                None => Err("nothing is on this desktop (launch starts an app)".into()),
            };
        }
        let fg = foreground();
        if fg == 0 {
            return Err("no window is in front (the desktop, or the session is locked)".into());
        }
        let root = root_of(HWND(fg as *mut _)).0 as isize;
        return by_handle(root);
    }
    if let Some(h) = parse_hwnd(&text) {
        return by_handle(h);
    }
    let mut best: Option<(u32, &Win)> = None;
    for w in wins.iter().filter(|w| !w.private) {
        let s = score(w, &text);
        // titled windows over untitled helpers, then front to back (the list's order)
        let s = if s > 0 && !w.title.trim().is_empty() && !w.tool {
            s + 5
        } else {
            s
        };
        if s > 0 && best.is_none_or(|(b, _)| s > b) {
            best = Some((s, w));
        }
    }
    match best {
        Some((_, w)) => Ok(w.clone()),
        None => {
            let some: Vec<String> = wins
                .iter()
                .filter(|w| !w.private && !w.tool && !w.title.is_empty())
                .take(12)
                .map(Win::line)
                .collect();
            // the commonest miss: the app runs on the owner's screen, the call looked on the
            // hidden desktop
            let theirs = if crate::desktop::on_hidden() {
                owner_match(&text, private)
            } else {
                None
            };
            Err(no_match(&text, &some, theirs.as_ref()))
        }
    }
}

/// What a window named by words that match nothing here answers (pure): the windows that are
/// here, or that there are none, and where a match on the owner's screen is.
fn no_match(text: &str, here: &[String], theirs: Option<&Win>) -> String {
    let mut s = if here.is_empty() {
        format!(
            "no window matches {}: this desktop has no app windows (launch starts one)",
            q(text)
        )
    } else {
        format!(
            "no window matches {}. Windows now:\n{}",
            q(text),
            here.join("\n")
        )
    };
    if let Some(w) = theirs {
        s.push_str(&format!(
            "\nOn the owner's own screen: {} (desktop=real, only when the owner asked for their screen; or launch it here)",
            w.line()
        ));
    }
    s
}

/// The owner's window that words name best, from a call on a hidden desktop: never a private
/// one, never an untitled helper.
fn owner_match(text: &str, private: &Private) -> Option<Win> {
    let mut best: Option<(u32, Win)> = None;
    for raw in windows_of("Default") {
        let h = HWND(raw as *mut _);
        // SAFETY: pure queries on a window handle (a vanished one answers false / 0).
        let (shows, ex) = unsafe {
            (
                IsWindowVisible(h).as_bool(),
                GetWindowLongPtrW(h, GWL_EXSTYLE) as u32,
            )
        };
        if !shows || ex & WS_EX_TOOLWINDOW.0 != 0 || cloaked(h) {
            continue;
        }
        let pid = pid_of(h);
        let title = text_of(h);
        if title.trim().is_empty() || private.has(pid) {
            continue;
        }
        let class = class_of(h);
        let process = private.names.get(&pid).cloned().unwrap_or_default();
        if own_prompt(&class, &process) {
            continue;
        }
        let w = Win {
            hwnd: raw,
            title,
            class,
            pid,
            process,
            rect: frame_of(h),
            minimized: false,
            maximized: false,
            topmost: false,
            tool: false,
            see_through: false,
            private: false,
            private_why: String::new(),
        };
        let s = score(&w, text);
        if s > 0 && best.as_ref().is_none_or(|(b, _)| s > *b) {
            best = Some((s, w));
        }
    }
    best.map(|(_, w)| w)
}

/// Where window `h` is, said when a call is on another desktop.
fn elsewhere(h: isize) -> String {
    let on = |d: &str| {
        // SAFETY: a pure query.
        let root = unsafe { GetAncestor(HWND(h as *mut _), GA_ROOT) };
        let root = if root.0.is_null() { h } else { root.0 as isize };
        windows_of(d).contains(&root)
    };
    if crate::desktop::on_hidden() && on("Default") {
        return format!(
            "{} is on the owner's desktop: say desktop=real to work there",
            hwnd_hex(h)
        );
    }
    let headless = crate::desktop::headless_name();
    if crate::desktop::thread_desktop().as_deref() != Some(headless.as_str()) && on(&headless) {
        return format!(
            "{} is on the hidden desktop {headless}: say desktop=headless to work there",
            hwnd_hex(h)
        );
    }
    format!(
        "{} is not on this desktop ({}): name the desktop it is on",
        hwnd_hex(h),
        crate::desktop::thread_desktop().unwrap_or_default()
    )
}

/// What is "in front" on a desktop that has no foreground (a hidden one, the ghost apps): the
/// frontmost enabled window an app shows there (an app's dialog sits in front of its main
/// window), titled or a dialog; None when the desktop shows nothing.
pub fn front_here(wins: &[Win]) -> Option<Win> {
    wins.iter()
        .filter(|w| !w.private && !w.minimized && !w.tool)
        .find(|w| {
            // SAFETY: a pure query.
            let enabled =
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(w.h()) }
                    .as_bool();
            enabled && (!w.title.trim().is_empty() || w.class == "#32770")
        })
        .cloned()
}

/// Bring a window to the front. Windows lets only the foreground process do that; a tap of Alt
/// (sent and released at once) is the documented way a background process earns the right.
pub fn focus(h: HWND) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_MENU,
    };
    // SAFETY: plain window calls; the two key events are a press and release of Alt.
    unsafe {
        if crate::desktop::ghost() {
            // a ghost window never comes to the front: the owner's keys would go to a window
            // they can't see. Restored without activating; input is posted to it wherever it is
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            return true;
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if SetForegroundWindow(h).as_bool() && GetForegroundWindow() == h {
            return true;
        }
        if crate::desktop::on_hidden() {
            // no Alt tap: SendInput would reach the owner's desktop, not this one
            let _ = SetForegroundWindow(h);
            let _ = BringWindowToTop(h);
            return GetForegroundWindow() == h;
        }
        let key = |up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_MENU,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                },
            },
        };
        SendInput(&[key(false), key(true)], size_of::<INPUT>() as i32);
        let _ = SetForegroundWindow(h);
        let _ = BringWindowToTop(h);
        std::thread::sleep(std::time::Duration::from_millis(30));
        GetForegroundWindow() == h
    }
}

pub fn act(h: HWND, action: &str, a: &Value) -> Result<String, String> {
    // SAFETY: window calls on a live, non-private handle the caller resolved.
    unsafe {
        match action {
            "focus" | "activate" if crate::desktop::on_hidden() && !crate::desktop::ghost() => {
                // a hidden desktop never has a window in front (it is not the one the owner's
                // keyboard reaches): raise it there and say so, rather than fail
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
                Ok("raised to the top of the hidden desktop. A hidden desktop has no window in front and none is needed: act, and input with window= or a ref, reach any window there".into())
            }
            "focus" | "activate" => {
                if focus(h) {
                    Ok("in front".into())
                } else {
                    Err("Windows refused to bring it to the front".into())
                }
            }
            "minimize" => {
                let _ = ShowWindow(h, SW_MINIMIZE);
                Ok("minimized".into())
            }
            "maximize" => {
                let _ = ShowWindow(h, SW_MAXIMIZE);
                Ok("maximized".into())
            }
            "restore" => {
                let _ = ShowWindow(h, SW_RESTORE);
                Ok("restored".into())
            }
            "close" => {
                PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| e.message())?;
                Ok("asked to close (the app may ask to save first)".into())
            }
            "move" | "resize" => {
                let r = crate::util::arg_rect(a, "rect").ok_or("move: give rect [x, y, w, h]")?;
                if IsIconic(h).as_bool() || IsZoomed(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                // every rect an answer gives is the visible frame; Windows places the outer one
                // (with its invisible resize borders): those are added on each side
                let o = outer_for(r, frame_of(h), outer_of(h));
                SetWindowPos(
                    h,
                    None,
                    o.l,
                    o.t,
                    o.w(),
                    o.h(),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
                .map_err(|e| e.message())?;
                Ok(format!("now [{}]", frame_of(h).short()))
            }
            other => Err(format!(
                "window action {other:?}: use focus, minimize, maximize, restore, close, move or ask_owner"
            )),
        }
    }
}

/// The input desktop's name: "Default" while the owner's desktop shows, "Winlogon" when the
/// session is locked (or UAC / Ctrl+Alt+Del is up), "Screen-saver" while a saver runs; None
/// when it can't be opened (locked, from a process that isn't allowed to look).
pub fn input_desktop() -> Option<String> {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
        OpenInputDesktop, UOI_NAME,
    };
    // SAFETY: a desktop handle we close at once; the name goes into a buffer we own.
    unsafe {
        let d = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).ok()?;
        let mut buf = [0u16; 128];
        let mut need = 0u32;
        let ok = GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(d.0),
            UOI_NAME,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * 2) as u32,
            Some(&mut need),
        )
        .is_ok();
        let _ = CloseDesktop(d);
        if !ok {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Whether this session's Remote Desktop client went away (`WTSConnectState` = disconnected).
pub fn session_disconnected() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        WTS_CONNECTSTATE_CLASS, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSConnectState,
        WTSDisconnected, WTSFreeMemory, WTSQuerySessionInformationW,
    };
    let mut buf = windows::core::PWSTR::null();
    let mut len = 0u32;
    // SAFETY: Windows allocates `buf` (`len` bytes), read and freed here.
    unsafe {
        if WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSConnectState,
            &mut buf,
            &mut len,
        )
        .is_err()
            || buf.is_null()
        {
            return false;
        }
        let state = if len as usize >= size_of::<WTS_CONNECTSTATE_CLASS>() {
            *buf.0.cast::<WTS_CONNECTSTATE_CLASS>()
        } else {
            WTS_CONNECTSTATE_CLASS(-1)
        };
        WTSFreeMemory(buf.0.cast());
        state == WTSDisconnected
    }
}

/// This session's lock flag (`WTSSessionInfoEx`): Some(true) locked, Some(false) unlocked.
pub fn session_lock_flag() -> Option<bool> {
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW,
        WTSQuerySessionInformationW, WTSSessionInfoEx,
    };
    let mut buf = windows::core::PWSTR::null();
    let mut len = 0u32;
    // SAFETY: Windows allocates `buf` (`len` bytes), read and freed here.
    unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buf,
            &mut len,
        )
        .ok()?;
        if buf.is_null() {
            return None;
        }
        let out = if len as usize >= size_of::<WTSINFOEXW>() {
            let info = &*buf.0.cast::<WTSINFOEXW>();
            // level 1: WTS_SESSIONSTATE_LOCK 0, WTS_SESSIONSTATE_UNLOCK 1
            match (info.Level, info.Data.WTSInfoExLevel1.SessionFlags) {
                (1, 0) => Some(true),
                (1, 1) => Some(false),
                _ => None,
            }
        } else {
            None
        };
        WTSFreeMemory(buf.0.cast());
        out
    }
}

/// The session's state now (lockstate.rs).
pub fn state() -> crate::lockstate::State {
    let disconnected = session_disconnected();
    let desk = input_desktop();
    let unlocked_desk = desk.as_deref().is_some_and(|n| {
        n.eq_ignore_ascii_case("Default") || n.eq_ignore_ascii_case("Screen-saver")
    });
    // the lock flag is asked only when the input desktop is not the session's own
    let flag = if disconnected || unlocked_desk {
        None
    } else {
        session_lock_flag()
    };
    crate::lockstate::State::of(disconnected, desk.as_deref(), flag)
}

/// Whether this is a Remote Desktop session (`SM_REMOTESESSION`).
pub fn remote_session() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
    // SAFETY: a pure query.
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// "unlocked", "locked", "screen saver", "disconnected" or "secure desktop".
pub fn session_state() -> &'static str {
    state().word()
}

/// Whether process `pid` runs elevated while this one does not: Some(true) when its token says
/// elevated, or when its token can't even be opened for a query though the process can (an
/// administrator's process of this account refuses exactly that); None when nothing can be read.
pub fn runs_elevated(pid: u32) -> Option<bool> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let elevated_token = |token: HANDLE| -> Option<bool> {
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        // SAFETY: a struct of the size given.
        unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                Some((&raw mut e).cast()),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
        }
        .ok()?;
        Some(e.TokenIsElevated != 0)
    };
    // SAFETY: our own token, closed below.
    let me = unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let e = elevated_token(t);
        let _ = CloseHandle(t);
        e?
    };
    if me || pid == 0 {
        return Some(false);
    }
    // SAFETY: handles opened and closed here.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut t = HANDLE::default();
        let opened = OpenProcessToken(p, TOKEN_QUERY, &mut t);
        let out = match opened {
            Ok(()) => {
                let e = elevated_token(t);
                let _ = CloseHandle(t);
                e
            }
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Some(true),
            Err(_) => None,
        };
        let _ = CloseHandle(p);
        out
    }
}

/// No desktop to see or type into: locked, or a screen saver in front.
pub fn session_locked() -> bool {
    session_state() != "unlocked"
}

/// Windows' "On resume, display logon screen": ending the saver then shows the lock screen.
/// Unreadable counts as on.
pub fn saver_locks() -> bool {
    let mut on = BOOL(1);
    // SAFETY: a BOOL we own, the size the query writes.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETSCREENSAVESECURE,
            0,
            Some((&mut on as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok();
    !ok || on.as_bool()
}

/// WM_CLOSE to each visible window on the screen saver's desktop (a saver ends on it, as on a
/// mouse move): true when one was sent.
pub fn close_saver_windows() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
        DESKTOP_WRITEOBJECTS, EnumDesktopWindows, OpenDesktopW,
    };
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut bool below, alive for the whole enumeration; plain calls on a
        // window handle Windows gave.
        unsafe {
            if IsWindowVisible(h).as_bool()
                && PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
            {
                *(lp.0 as *mut bool) = true;
            }
        }
        BOOL(1)
    }
    let name = crate::util::wide("Screen-saver");
    let mut sent = false;
    // SAFETY: a NUL-terminated name; the desktop handle is closed here.
    unsafe {
        let Ok(d) = OpenDesktopW(
            windows::core::PCWSTR(name.as_ptr()),
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_READOBJECTS.0 | DESKTOP_ENUMERATE.0 | DESKTOP_WRITEOBJECTS.0,
        ) else {
            return false;
        };
        let _ = EnumDesktopWindows(Some(d), Some(each), LPARAM(&mut sent as *mut bool as isize));
        let _ = CloseDesktop(d);
    }
    sent
}

/// Wait up to `ms` for the owner's desktop to be the one in front.
pub fn wait_desktop(ms: u64) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        if session_state() == "unlocked" {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Bring a window to the top of its desktop without activating it (restored first when
/// minimized): a covered or minimized Chromium window has no controls to read. Never for a ghost
/// app, never over a fullscreen game on the owner's desktop. True when it moved.
pub fn uncover(h: HWND) -> bool {
    if crate::desktop::ghost() || (!crate::desktop::on_hidden() && attention() == "fullscreen game")
    {
        return false;
    }
    // SAFETY: plain calls on a window handle; neither activates it.
    unsafe {
        // the owner's own window goes back where it was once the call is done ([`put_back`])
        if !crate::desktop::on_hidden() {
            let mut wp = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            let _ = GetWindowPlacement(h, &mut wp);
            let above = GetWindow(h, GW_HWNDPREV).map(|p| p.0 as isize).unwrap_or(0);
            UNCOVERED.with(|u| {
                let mut u = u.borrow_mut();
                if !u.iter().any(|x| x.0 == h.0 as isize) {
                    u.push((h.0 as isize, wp, above));
                }
            });
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        SetWindowPos(
            h,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            // the frame change is what wakes Chromium's occlusion check: a raise alone leaves
            // an embedded page (Steam's) gone
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        )
        .is_ok()
    }
}

thread_local! {
    /// The owner's windows [`uncover`] moved during this call: handle, placement, the window
    /// that was above it.
    static UNCOVERED: std::cell::RefCell<Vec<(isize, WINDOWPLACEMENT, isize)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Put the owner's windows [`uncover`] brought forward back where they were (under the window
/// that was above each, minimized again if it was). The line for the answer when one moved.
pub fn put_back() -> Option<String> {
    let moved = UNCOVERED.with(|u| std::mem::take(&mut *u.borrow_mut()));
    if moved.is_empty() {
        return None;
    }
    let mut names = Vec::new();
    for (h, wp, above) in moved {
        let hw = HWND(h as *mut _);
        if !is_window(hw) {
            continue;
        }
        // SAFETY: plain calls on window handles; none activates a window.
        unsafe {
            let after = if above != 0 && is_window(HWND(above as *mut _)) {
                HWND(above as *mut _)
            } else {
                HWND_BOTTOM
            };
            let _ = SetWindowPos(
                hw,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
            if wp.showCmd == SW_SHOWMINIMIZED.0 as u32 || wp.showCmd == SW_MINIMIZE.0 as u32 {
                let mut back = wp;
                back.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
                let _ = SetWindowPlacement(hw, &back);
            }
        }
        let process = private::image_path(pid_of(hw))
            .and_then(|p| p.rsplit('\\').next().map(str::to_string))
            .unwrap_or_default();
        names.push(format!("{} ({process})", hwnd_hex(h)));
    }
    (!names.is_empty()).then(|| {
        format!(
            "Brought forward to read it (Chromium builds no controls while covered or minimized), then put back as it was: {}",
            names.join(", ")
        )
    })
}

/// A Chromium window: Chrome, Edge, Electron apps (class `Chrome_WidgetWin_*`), or a CEF app's
/// own frame holding Chromium's windows (Steam's `SDL_app`).
pub fn is_chromium(h: HWND) -> bool {
    if class_of(h).starts_with("Chrome_WidgetWin") {
        return true;
    }
    unsafe extern "system" fn each(c: HWND, lp: LPARAM) -> BOOL {
        // the render window is gone while the app is covered: its frames stay
        let cls = class_of(c);
        if cls.starts_with("Chrome_WidgetWin")
            || cls == "Chrome_RenderWidgetHostHWND"
            || cls == "CefBrowserWindow"
        {
            // SAFETY: lp is the &mut bool below, alive for the whole enumeration.
            unsafe { *(lp.0 as *mut bool) = true };
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut found = false;
    // SAFETY: the callback only sets `found`.
    unsafe {
        let _ = EnumChildWindows(
            Some(h),
            Some(each),
            LPARAM(&mut found as *mut bool as isize),
        );
    }
    found
}

/// The tick of the session's last real input (keyboard or pointer), 0 when unreadable.
pub fn last_input() -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut li = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: a sized struct we own.
    if !unsafe { GetLastInputInfo(&mut li) }.as_bool() {
        return 0;
    }
    li.dwTime
}

pub fn idle_ms() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    let last = last_input();
    if last == 0 {
        return 0;
    }
    // SAFETY: pure.
    u64::from(unsafe { GetTickCount() }.wrapping_sub(last))
}

/// What Windows says about the person at the PC: "normal", "fullscreen game" (D3D exclusive),
/// "presentation", "busy" (a fullscreen app), "quiet hours", "locked".
pub fn attention() -> &'static str {
    use windows::Win32::UI::Shell::{
        QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE,
        QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
    };
    // SAFETY: a pure query.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN => "fullscreen game",
        Ok(s) if s == QUNS_PRESENTATION_MODE => "presentation",
        Ok(s) if s == QUNS_BUSY => "busy (fullscreen app)",
        Ok(s) if s == QUNS_QUIET_TIME => "quiet hours",
        Ok(s) if s == QUNS_NOT_PRESENT => "locked or away",
        Ok(s) if s == QUNS_ACCEPTS_NOTIFICATIONS || s == QUNS_APP => "normal",
        _ => "unknown",
    }
}

/// The top-level windows of desktop `name` (its whole list, shown or not), from any thread.
/// Empty when it can't be opened.
pub fn windows_of(name: &str) -> Vec<isize> {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
        EnumDesktopWindows, OpenDesktopW,
    };
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec below, alive for the whole enumeration.
        unsafe { (*(lp.0 as *mut Vec<isize>)).push(h.0 as isize) };
        BOOL(1)
    }
    let w = crate::util::wide(name);
    let mut out: Vec<isize> = Vec::new();
    // SAFETY: a NUL-terminated name; the desktop handle is closed here.
    unsafe {
        let Ok(d) = OpenDesktopW(
            windows::core::PCWSTR(w.as_ptr()),
            DESKTOP_CONTROL_FLAGS(0),
            false,
            DESKTOP_READOBJECTS.0 | DESKTOP_ENUMERATE.0,
        ) else {
            return out;
        };
        let _ = EnumDesktopWindows(Some(d), Some(each), LPARAM(&mut out as *mut _ as isize));
        let _ = CloseDesktop(d);
    }
    out
}

/// The top-level windows of the desktop the calling thread is on.
pub fn windows_here() -> Vec<isize> {
    let mut out: Vec<isize> = Vec::new();
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        // SAFETY: lp is the &mut Vec below, alive for the whole EnumWindows call.
        unsafe { (*(lp.0 as *mut Vec<isize>)).push(h.0 as isize) };
        BOOL(1)
    }
    // SAFETY: the callback only pushes into `out`.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// The shown top-level windows of a browser (Chromium's, Firefox's) on this thread's desktop,
/// with their processes: (handle, pid).
pub fn browser_windows_here() -> Vec<(isize, u32)> {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    windows_here()
        .into_iter()
        .filter_map(|raw| {
            let h = HWND(raw as *mut _);
            // SAFETY: a pure query.
            if !unsafe { IsWindowVisible(h) }.as_bool() {
                return None;
            }
            let c = class_of(h);
            (c.starts_with("Chrome_WidgetWin") || c == "MozillaWindowClass")
                .then(|| (raw, pid_of(h)))
        })
        .collect()
}

/// Where process `pid` shows windows other than on the desktop this thread works on: one line
/// per place, how many and what shows them, never a title.
pub fn windows_elsewhere(pid: u32) -> Vec<String> {
    let mut counts = Vec::new();
    for d in crate::desktop::existing() {
        // asked from a thread on that desktop: a process with none there is told little of
        // its windows (they count as no one's). The windows `process` lists where it is
        // called ([`list`] with all): shown or minimized, with a size
        let count = || {
            let (mut plain, mut ghost) = (0, 0);
            for raw in windows_here() {
                let h = HWND(raw as *mut _);
                // SAFETY: pure queries on a window handle (a vanished one answers false).
                let (visible, iconic) =
                    unsafe { (IsWindowVisible(h).as_bool(), IsIconic(h).as_bool()) };
                if pid_of(h) != pid || !visible || (!iconic && frame_of(h).empty()) {
                    continue;
                }
                if crate::ghost::is_ghost(h) {
                    ghost += 1;
                } else if !cloaked(h) {
                    plain += 1;
                }
            }
            (plain, ghost)
        };
        if let Some((plain, ghost)) = crate::desktop::on_desktop(&d, count) {
            counts.push((d, plain, ghost));
        }
    }
    elsewhere_lines(
        &counts,
        &crate::desktop::thread_desktop().unwrap_or_default(),
        crate::desktop::ghost(),
        &crate::desktop::headless_name(),
    )
}

/// [`windows_elsewhere`]'s words for `(desktop, windows, ghost windows)` counts, asked from
/// desktop `here` (`ghost_call`: a call on the ghost apps, which live on the owner's desktop).
pub fn elsewhere_lines(
    counts: &[(String, usize, usize)],
    here: &str,
    ghost_call: bool,
    headless: &str,
) -> Vec<String> {
    let n = |k: usize| match k {
        1 => "1 window".to_string(),
        k => format!("{k} windows"),
    };
    let them = |k: usize| if k == 1 { "it" } else { "them" };
    let mut out = Vec::new();
    for (d, plain, ghost) in counts {
        let is_here = d.eq_ignore_ascii_case(here);
        if *plain > 0 && !(is_here && !ghost_call) {
            let (k, it) = (n(*plain), them(*plain));
            out.push(if d.eq_ignore_ascii_case("Default") {
                format!("{k} on the owner's desktop: desktop=real shows {it}")
            } else if d.eq_ignore_ascii_case(headless) {
                format!("{k} on the hidden desktop {d}: desktop=headless shows {it}")
            } else {
                format!("{k} on desktop {d}: desktop={d} shows {it}")
            });
        }
        if *ghost > 0 && !(is_here && ghost_call) {
            out.push(format!(
                "{} of the ghost apps (on the owner's desktop, unseen): desktop=ghost shows {}",
                n(*ghost),
                them(*ghost)
            ));
        }
    }
    out
}

/// How many ghost apps' windows there are on the owner's desktop (asked from any thread).
pub fn ghost_count_on_owner() -> usize {
    windows_of("Default")
        .into_iter()
        .filter(|h| crate::ghost::is_ghost(HWND(*h as *mut _)))
        .count()
}

/// The window under a screen point, as its top-level owner.
pub fn window_at(x: i32, y: i32) -> HWND {
    // SAFETY: pure queries.
    unsafe { root_of(WindowFromPoint(POINT { x, y })) }
}

/// Windows' own "browser back" and "browser refresh" (what a keyboard's Back key sends).
pub const APPCOMMAND_BACK: u32 = 1;
pub const APPCOMMAND_REFRESH: u32 = 3;

/// Post an app command to a window: a browser takes these in any language, and no key is
/// pressed whose state it would look up on the owner's keyboard.
pub fn app_command(h: HWND, cmd: u32) -> Result<(), String> {
    // SAFETY: a posted message to a window the caller resolved.
    unsafe {
        PostMessageW(
            Some(h),
            WM_APPCOMMAND,
            WPARAM(h.0 as usize),
            LPARAM(((cmd & 0xFFF) << 16) as isize),
        )
    }
    .map_err(|e| e.message())
}

/// Whether a window of this class is a clippy question to the owner (`gate.rs`). Known by its
/// class alone, in whatever process shows it: a question from another clippy (another brand,
/// a copy under another name) is the owner's as much as this one's. It is the owner's to
/// answer: never listed as a window to work on, never read, clicked or typed into.
pub fn own_prompt(class: &str, _process: &str) -> bool {
    class == crate::gate::ASK_CLASS
}

/// [`own_prompt`] of a window handle (or of the dialog a control of it belongs to).
pub fn is_own_prompt(h: HWND) -> bool {
    class_of(root_of(h)) == crate::gate::ASK_CLASS
}

#[cfg(test)]
mod tests {
    /// A window that matches nothing: an empty desktop says so (as built it said "Windows
    /// now:" and nothing), and a match on the owner's screen is named with how to go there.
    #[test]
    fn a_window_that_matches_nothing_says_where_one_is() {
        let none = no_match("Notepad", &[], None);
        assert!(none.contains("this desktop has no app windows"), "{none}");
        assert!(!none.contains("Windows now"), "{none}");
        let some = no_match("Notepad", &["0x1  calc.exe  \"Calculator\"".into()], None);
        assert!(some.contains("Windows now:\n0x1"), "{some}");
        let theirs = Win {
            hwnd: 0x2A,
            title: "notes.txt - Notepad".into(),
            class: "Notepad".into(),
            pid: 7,
            process: "Notepad.exe".into(),
            rect: Rect::new(0, 0, 10, 10),
            minimized: false,
            maximized: false,
            topmost: false,
            tool: false,
            see_through: false,
            private: false,
            private_why: String::new(),
        };
        let there = no_match("Notepad", &[], Some(&theirs));
        assert!(there.contains("On the owner's own screen: 0x2A"), "{there}");
        assert!(there.contains("desktop=real"), "{there}");
    }

    use super::*;

    /// `process` names where a process's other windows are, never what they say.
    #[test]
    fn windows_on_another_desktop_are_counted_with_where_they_are() {
        let c = |d: &str, p, g| (d.to_string(), p, g);
        let counts = [
            c("Default", 2, 1),
            c("clippy-a1", 1, 0),
            c("clippy-b2", 0, 0),
        ];
        // from the hidden desktop: the owner's two, the ghost app's one
        assert_eq!(
            elsewhere_lines(&counts, "clippy-a1", false, "clippy-a1"),
            [
                "2 windows on the owner's desktop: desktop=real shows them",
                "1 window of the ghost apps (on the owner's desktop, unseen): desktop=ghost shows it",
            ]
        );
        // from the owner's desktop: the hidden desktop's, and the ghost app's
        assert_eq!(
            elsewhere_lines(&counts, "Default", false, "clippy-a1"),
            [
                "1 window of the ghost apps (on the owner's desktop, unseen): desktop=ghost shows it",
                "1 window on the hidden desktop clippy-a1: desktop=headless shows it",
            ]
        );
        // from the ghost apps: the owner's plain windows are elsewhere
        assert_eq!(
            elsewhere_lines(&counts, "Default", true, "clippy-a1")[0],
            "2 windows on the owner's desktop: desktop=real shows them"
        );
        // another agent's hidden desktop is named as itself
        assert_eq!(
            elsewhere_lines(&[c("clippy-b2", 3, 0)], "clippy-a1", false, "clippy-a1"),
            ["3 windows on desktop clippy-b2: desktop=clippy-b2 shows them"]
        );
    }

    /// `window action=move rect=` takes the rect every answer gives (the visible frame): the
    /// window's invisible resize borders are added round it, so a rect read and given back
    /// leaves the window where it was (as built it moved 7 px and shrank 14 px each time).
    #[test]
    fn a_move_places_the_visible_frame_where_asked() {
        let frame = Rect::new(100, 100, 600, 400);
        let outer = Rect::new(93, 100, 607, 407);
        assert_eq!(
            outer_for(frame, frame, outer),
            outer,
            "a read rect given back moves nothing"
        );
        let want = Rect::new(0, 0, 800, 600);
        assert_eq!(outer_for(want, frame, outer), Rect::new(-7, 0, 807, 607));
        // no frame to read: the rect as given
        assert_eq!(outer_for(want, Rect::default(), outer), want);
    }

    fn w(title: &str, process: &str) -> Win {
        Win {
            hwnd: 1,
            title: title.into(),
            class: "C".into(),
            pid: 1,
            process: process.into(),
            rect: Rect::new(0, 0, 10, 10),
            minimized: false,
            maximized: false,
            topmost: false,
            tool: false,
            see_through: false,
            private: false,
            private_why: String::new(),
        }
    }

    /// A console's title is its command line: masked as the process list masks one; another
    /// window's title is kept as it is.
    #[test]
    fn a_consoles_title_is_masked_as_a_command_line() {
        for class in ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"] {
            let t = shown_title(
                class,
                r"C:\WINDOWS\system32\cmd.exe - mysql -pS3cretValue db",
            );
            assert!(!t.contains("S3cretValue") && t.contains("mysql"), "{t}");
            let t = shown_title(class, "Administrator: tool --password hunter2 --verbose");
            assert!(!t.contains("hunter2") && t.contains("--verbose"), "{t}");
        }
        let t = shown_title("Notepad", "Reset your password - Notepad");
        assert_eq!(t, "Reset your password - Notepad");
    }

    #[test]
    fn scoring_prefers_exact_titles_then_processes() {
        let notepad = w("Untitled - Notepad", "Notepad.exe");
        assert!(score(&notepad, "untitled - notepad") > score(&notepad, "notepad"));
        assert!(score(&notepad, "notepad.exe") >= 70);
        assert_eq!(score(&notepad, "chrome"), 0);
        assert!(score(&w("GitHub - Google Chrome", "chrome.exe"), "github") >= 80);
    }

    #[test]
    fn handles_in_hex_and_decimal() {
        assert_eq!(parse_hwnd("0x1A"), Some(26));
        assert_eq!(parse_hwnd("26"), Some(26));
        assert_eq!(parse_hwnd("0"), None);
        assert_eq!(parse_hwnd("notepad"), None);
    }

    #[test]
    fn a_private_window_is_hidden_except_where_an_opaque_window_covers_it() {
        let mut front = w("Front", "a.exe");
        front.rect = Rect::new(0, 0, 50, 100);
        let mut vault = w("", "pythonw.exe");
        vault.private = true;
        vault.rect = Rect::new(0, 0, 100, 100);
        let areas = private_areas(&[front.clone(), vault.clone()]);
        assert_eq!(areas, vec![Rect::new(50, 0, 100, 100)]);
        front.see_through = true;
        assert_eq!(
            private_areas(&[front, vault]),
            vec![Rect::new(0, 0, 100, 100)]
        );
    }

    #[test]
    fn the_monitor_list_has_one_primary() {
        let m = monitors();
        assert!(!m.is_empty());
        assert!(m[0].primary);
        assert!(m.iter().all(|x| x.scale >= 100 && !x.rect.empty()));
    }
}
