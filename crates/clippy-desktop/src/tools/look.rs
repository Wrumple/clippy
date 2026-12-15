//! `overview`, `screenshot`, `ui_tree`, `find_elements` and `ocr`, and the window and screen
//! pictures they share.

use super::*;
use crate::capture::{self, Format, Image};
use crate::private;
use crate::uia::{self, Node};
use crate::win::{self, Win};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

pub(super) fn window_arg(a: &Value) -> Option<&Value> {
    a.get("window")
        .filter(|v| !v.is_null() && v.as_str().is_none_or(|s| !s.trim().is_empty()))
}

pub(super) fn resolve(a: &Value, key: &str) -> Result<(Win, private::Private), String> {
    let p = private::scan();
    let want = a.get(key).ok_or_else(|| format!("give {key}"))?;
    let w = win::resolve(want, &p)?;
    Ok((w, p))
}

pub const GHOST_HEAD: &str = "Ghost apps (on the owner's desktop, cloaked: Windows draws their windows and shows them nowhere, so the owner sees nothing; pictures are Windows' capture of the window, input is posted to it)";
/// What a window that can't be pictured on a hidden desktop is told.
pub const GHOST_HINT: &str = "an app that draws with the graphics card (OpenGL, Vulkan, DirectX: slicers, CAD, games) has no picture on a hidden desktop. Start it as a ghost app: launch ... desktop=ghost (invisible on the owner's desktop), then desktop=ghost on the other tools";

pub const BLACK: &str = "it drew black on the hidden desktop (GPU / DirectX / WebView2 apps often do). Run it in the AI session instead: launch ... desktop=session (session action=status shows whether it is set up)";

pub fn overview(ctx: &mut Ctx, a: &Value) -> R {
    let all = arg_bool(a, "all").unwrap_or(false);
    let p = private::scan();
    let wins = win::list(all, &p);
    let mons = win::monitors();
    let mut out = String::new();
    let ghost = crate::desktop::ghost();
    if let Some(d) = &ctx.desk {
        out.push_str(&format!(
            "Desktop: {d} (hidden: the owner's screen is not shown; desktop=real for it)
"
        ));
    }
    if ghost {
        out.push_str(GHOST_HEAD);
        out.push('\n');
    } else if ctx.desk.is_none() {
        out.push_str(if ctx.ai_session {
            "Desktop: the AI session's own screen\n"
        } else {
            "Desktop: real (the owner's own screen)\n"
        });
    }
    let mtxt: Vec<String> = mons
        .iter()
        .map(|m| {
            format!(
                "#{}{} [{}] {}%",
                m.index,
                if m.primary { " primary" } else { "" },
                m.rect.short(),
                m.scale
            )
        })
        .collect();
    out.push_str(&format!("Monitors: {}\n", mtxt.join(" | ")));
    let (cx, cy) = win::cursor();
    let state = win::session_state();
    if ctx.desk.is_some() || ghost {
        out.push_str(&format!(
            "Pointer: not used here. {} app windows
",
            wins.len()
        ));
    } else {
        out.push_str(&format!(
        "Session: {} · idle {} s · {} · pointer {cx},{cy}\n",
        match state {
            "unlocked" => "unlocked".to_string(),
            "screen saver" if !win::saver_locks() => "SCREEN SAVER (it doesn't lock this PC: a desktop=real call other than overview ends it first)".to_string(),
            s => format!("{} (screen pictures and input won't work; window pictures, ui_tree and ocr of a window still do)", s.to_uppercase()),
        },
        win::idle_ms() / 1000,
        win::attention()
    ));
    }
    // a hidden desktop has no foreground (Windows names the OWNER's window): what is in
    // front there is the frontmost window an app shows, its dialog before its main window
    let front = if ctx.desk.is_some() || ghost {
        win::front_here(&wins)
    } else {
        let fg = win::root_of(HWND(win::foreground() as *mut _)).0 as isize;
        wins.iter().find(|w| w.hwnd == fg).cloned()
    };
    let fgw = front.as_ref();
    match fgw {
        Some(w) => out.push_str(&format!("In front: {}\n", w.line())),
        // what is in front is the owner's own window: not a ghost call's to name
        None if ghost => {}
        None => out.push_str("In front: (desktop or nothing)\n"),
    }
    if let Some(w) = fgw
        && !w.private
        && !uia::is_qt_class(&w.class)
        && let Ok(u) = ctx.uia()
        && let Some(f) = u.focused()
        && !p.has(f.pid)
        // UI Automation's focus is the owner's keyboard focus: named only when it is in this
        // window (on a hidden desktop it never is)
        && f.pid == w.pid
    {
        out.push_str(&format!("Focus: {}\n", f.line()));
    }
    let private_n = wins.iter().filter(|w| w.private).count();
    out.push_str(&format!(
        "Windows, front to back ({}{}):\n",
        wins.len(),
        if private_n > 0 {
            format!(", {private_n} private")
        } else {
            String::new()
        }
    ));
    for w in &wins {
        out.push_str(&w.line());
        out.push('\n');
    }
    Ok(Res::text(out.trim_end()))
}

fn format_of(a: &Value, window: bool) -> Format {
    let q = arg_i64(a, "quality").unwrap_or(85).clamp(30, 100) as u8;
    match arg_str(a, "format").unwrap_or("auto") {
        "png" => Format::Png,
        "jpeg" | "jpg" => Format::Jpeg(q),
        _ => {
            if window {
                Format::Png
            } else {
                Format::Jpeg(q)
            }
        }
    }
}

/// The screen area an argument set names: region, monitor, or every monitor.
pub(super) fn area(a: &Value) -> Result<(Rect, String), String> {
    if let Some(r) = arg_rect(a, "region") {
        return Ok((r, format!("region [{}]", r.short())));
    }
    if let Some(i) = arg_i64(a, "monitor") {
        let mons = win::monitors();
        let m = mons
            .get(i.max(0) as usize)
            .ok_or_else(|| format!("no monitor {i} (there are {})", mons.len()))?;
        return Ok((m.rect, format!("monitor {} [{}]", m.index, m.rect.short())));
    }
    let v = win::virtual_screen();
    Ok((v, format!("the screen [{}]", v.short())))
}

/// Windows' own surfaces that show LIVE pictures of other windows, a private one's included:
/// blacked out of a screen picture while they show and any private window exists. Class, a
/// title it must have (None: any), what it is. Seen on Windows 11 (26300): the Alt-Tab host
/// (`XamlExplorerHostIslandWindow` "Task Switching", hidden and cloaked until it shows); the
/// others are made when they show.
pub const SHELL_PREVIEWS: &[(&str, Option<&str>, &str)] = &[
    ("TaskListThumbnailWnd", None, "taskbar thumbnails"),
    (
        "XamlExplorerHostIslandWindow",
        None,
        "Alt-Tab, Task View and Snap Assist (Windows 11)",
    ),
    ("MultitaskingViewFrame", None, "Alt-Tab (Windows 10)"),
    (
        "Windows.UI.Core.CoreWindow",
        Some("Task View"),
        "Task View (Windows 10)",
    ),
    ("ForegroundStaging", None, "the window switch animation"),
    ("LivePreview", None, "Aero Peek"),
];

/// The shell preview surfaces showing in `wins` ([`SHELL_PREVIEWS`]), with the window that
/// shows each, when a private window `exists` (a minimized one too: its thumbnail is live; a
/// cloaked one too: Task View shows another virtual desktop's windows live).
pub fn shell_previews(wins: &[Win], exists: bool) -> Vec<(isize, Rect)> {
    if !exists {
        return Vec::new();
    }
    wins.iter()
        .filter(|w| {
            !w.minimized
                && !w.rect.empty()
                && SHELL_PREVIEWS
                    .iter()
                    .any(|(c, t, _)| w.class == *c && t.is_none_or(|t| w.title == t))
        })
        .map(|w| (w.hwnd, w.rect))
        .collect()
}

/// The parts of the screen where each private window shows, by window: its frame minus the
/// opaque, non-private windows in front of it ([`win::private_areas`], each part kept with
/// its window).
pub fn private_areas_of(wins: &[Win]) -> Vec<(isize, Rect)> {
    let mut covers: Vec<Rect> = Vec::new();
    let mut out = Vec::new();
    for w in wins {
        if w.minimized {
            continue;
        }
        if w.private {
            out.extend(
                crate::util::minus_all(vec![w.rect], &covers)
                    .into_iter()
                    .map(|r| (w.hwnd, r)),
            );
        } else if !w.see_through && !w.tool {
            covers.push(w.rect);
        }
    }
    out
}

/// A private window as one listing saw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub hwnd: isize,
    pub rect: Rect,
    pub minimized: bool,
}

/// One listing of what a screen picture must not show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    /// The private top-level windows shown or minimized here.
    pub private: Vec<Seen>,
    /// Where they show ([`private_areas_of`]).
    pub areas: Vec<(isize, Rect)>,
    /// The shell's live previews showing while a private window exists ([`shell_previews`]).
    pub previews: Vec<(isize, Rect)>,
}

impl Listing {
    /// What it says to black out, by window.
    pub fn black(&self) -> Vec<(isize, Rect)> {
        let mut v = self.areas.clone();
        v.extend(self.previews.iter().copied());
        v
    }
}

/// The listing of `wins` (`exists_cloaked`: a private process has a top-level window that is
/// cloaked, on another virtual desktop).
pub fn listing_of(wins: &[Win], exists_cloaked: bool) -> Listing {
    let private: Vec<Seen> = wins
        .iter()
        .filter(|w| w.private)
        .map(|w| Seen {
            hwnd: w.hwnd,
            rect: w.rect,
            minimized: w.minimized,
        })
        .collect();
    let exists = exists_cloaked || !private.is_empty();
    Listing {
        areas: private_areas_of(wins),
        previews: shell_previews(wins, exists),
        private,
    }
}

/// What a screen picture blacks out: the private windows' areas and the shell's previews.
pub fn blackout_of(wins: &[Win]) -> Vec<Rect> {
    norm(
        listing_of(wins, false)
            .black()
            .into_iter()
            .map(|x| x.1)
            .collect(),
    )
}

/// Rectangles sorted and without repeats: two lists of the same areas compare equal.
fn norm(mut v: Vec<Rect>) -> Vec<Rect> {
    v.retain(|r| !r.empty());
    v.sort_by_key(|r| (r.t, r.l, r.b, r.r));
    v.dedup();
    v
}

/// The smallest rectangle holding all of `rs`.
fn bounds(rs: &[Rect]) -> Rect {
    rs.iter()
        .copied()
        .reduce(|a, b| Rect::new(a.l.min(b.l), a.t.min(b.t), a.r.max(b.r), a.b.max(b.b)))
        .unwrap_or_default()
}

/// What to do with a screen copy given the areas to black out listed just BEFORE and just
/// AFTER it.
#[derive(Debug, PartialEq)]
pub enum Settle {
    /// Take the picture again: a private window appeared, went or moved while it was taken.
    Again,
    /// Black these out: the same before and after, or (no retake left) both lists and, for each
    /// window, the box from where it was to where it is (it passed over all of it).
    Black(Vec<Rect>),
}

pub fn settle(before: &[(isize, Rect)], after: &[(isize, Rect)], retakes_left: u32) -> Settle {
    let rects = |v: &[(isize, Rect)]| norm(v.iter().map(|x| x.1).collect());
    let (b, a) = (rects(before), rects(after));
    if a == b {
        return Settle::Black(a);
    }
    if retakes_left > 0 {
        return Settle::Again;
    }
    // a window dragged diagonally during the copy passed over the corners the two places
    // leave out (as built only the two places were blacked out)
    let mut out = [b, a].concat();
    for (h, _) in before.iter().chain(after) {
        let places: Vec<Rect> = before
            .iter()
            .chain(after)
            .filter(|x| x.0 == *h)
            .map(|x| x.1)
            .collect();
        out.push(bounds(&places));
    }
    Settle::Black(norm(out))
}

/// How long a private window is "in motion" after it appeared, went, was minimized or restored
/// (Windows' open, close, minimize and restore animations take about 200 ms and draw the
/// window's contents outside its own rectangle), and how long a private area is remembered
/// after it was last seen.
pub const MOTION: std::time::Duration = std::time::Duration::from_millis(500);
/// The longest a still picture waits for no private window to be in motion.
pub const STILL_WAIT: std::time::Duration = std::time::Duration::from_millis(600);
/// How often that wait looks again.
const POLL: std::time::Duration = std::time::Duration::from_millis(40);

/// One private window as [`Memory`] follows it.
#[derive(Clone, Debug)]
struct Track {
    shown: bool,
    minimized: bool,
    /// When it last appeared, went, was minimized or restored (None: as first seen).
    changed: Option<std::time::Instant>,
    /// Its frame when last shown.
    rect: Rect,
}

/// What the screen pictures of one desktop saw of the private windows lately: each one's state
/// (to tell one in motion), and each private area with when it was last seen.
#[derive(Debug, Default)]
pub struct Memory {
    seeded: bool,
    wins: std::collections::HashMap<isize, Track>,
    areas: Vec<(Rect, std::time::Instant)>,
}

impl Memory {
    /// A listing taken at `now`. The first one only learns what is there (a window seen for the
    /// first time then has not just appeared).
    pub fn see(&mut self, l: &Listing, now: std::time::Instant) {
        let mut left = Vec::new();
        for s in &l.private {
            match self.wins.get_mut(&s.hwnd) {
                Some(t) => {
                    if !t.shown || t.minimized != s.minimized {
                        t.changed = Some(now);
                        if !t.minimized {
                            left.push(t.rect);
                        }
                    }
                    t.shown = true;
                    t.minimized = s.minimized;
                    if !s.minimized {
                        t.rect = s.rect;
                    }
                }
                None => {
                    self.wins.insert(
                        s.hwnd,
                        Track {
                            shown: true,
                            minimized: s.minimized,
                            changed: self.seeded.then_some(now),
                            rect: s.rect,
                        },
                    );
                }
            }
        }
        for (h, t) in self.wins.iter_mut() {
            if t.shown && !l.private.iter().any(|s| s.hwnd == *h) {
                t.shown = false;
                t.changed = Some(now);
                if !t.minimized {
                    left.push(t.rect);
                }
            }
        }
        for r in left.into_iter().chain(l.black().into_iter().map(|x| x.1)) {
            match self.areas.iter_mut().find(|(a, _)| *a == r) {
                Some(seen) => seen.1 = now,
                None => self.areas.push((r, now)),
            }
        }
        let fresh = |at: std::time::Instant| now.saturating_duration_since(at) < MOTION;
        self.areas.retain(|(_, at)| fresh(*at));
        self.wins
            .retain(|_, t| t.shown || t.changed.is_some_and(fresh));
        self.seeded = true;
    }

    /// A private window appeared, went, was minimized or restored within [`MOTION`].
    pub fn moving(&self, now: std::time::Instant) -> bool {
        self.wins.values().any(|t| {
            t.changed
                .is_some_and(|c| now.saturating_duration_since(c) < MOTION)
        })
    }

    /// The private areas seen within [`MOTION`].
    pub fn remembered(&self, now: std::time::Instant) -> Vec<Rect> {
        self.areas
            .iter()
            .filter(|(_, at)| now.saturating_duration_since(*at) < MOTION)
            .map(|(r, _)| *r)
            .collect()
    }
}

/// What a screen picture is taken from (the real one: [`RealScreen`]; tests: a script of
/// listings and a clock).
pub trait Screen {
    fn list(&mut self) -> Listing;
    fn copy(&mut self) -> Result<Image, String>;
    fn now(&self) -> std::time::Instant;
    fn pause(&mut self, d: std::time::Duration);
}

/// A screen picture taken, or not.
pub enum Taken {
    /// The picture of the screen rect asked, and how many private areas were blacked out.
    Pic(Image, usize),
    /// Not taken: a private window is in motion (a recording's frame repeats the last one).
    Moving,
}

/// What a still picture says when private windows never stopped moving.
pub const KEPT_MOVING: &str = "not taken: a private window kept opening, closing, minimizing or restoring (its animation would show in the picture): take it again";

/// A picture of screen rect `r` with every private area blacked out.
///
/// The areas are listed BEFORE and AFTER the copy; different lists: the copy is taken again,
/// at most twice, then both lists are blacked out with the box between each window's two
/// places. What [`Memory`] remembers of the last [`MOTION`] is blacked out too. While a
/// private window is in motion (its animation draws it anywhere: a close shrinks it after it
/// left the list, a minimize flies it to the taskbar) a `still` picture waits for it (up to
/// [`STILL_WAIT`]); a recording's frame is not taken ([`Taken::Moving`]).
pub fn take(
    s: &mut dyn Screen,
    mem: &std::sync::Mutex<Memory>,
    r: Rect,
    still: bool,
) -> Result<Taken, String> {
    let lock = || mem.lock().unwrap_or_else(|p| p.into_inner());
    let began = s.now();
    let mut retakes = 2;
    let mut before: Option<Listing> = None;
    loop {
        let b = match before.take() {
            Some(b) => b,
            None => {
                let l = s.list();
                lock().see(&l, s.now());
                l
            }
        };
        if lock().moving(s.now()) {
            if !still {
                return Ok(Taken::Moving);
            }
            if s.now().saturating_duration_since(began) >= STILL_WAIT {
                return Err(KEPT_MOVING.into());
            }
            s.pause(POLL);
            continue;
        }
        let mut img = s.copy()?;
        let a = s.list();
        let now = s.now();
        let mut m = lock();
        m.see(&a, now);
        if m.moving(now) {
            drop(m);
            if !still {
                return Ok(Taken::Moving);
            }
            continue;
        }
        let mut areas = match settle(&b.black(), &a.black(), retakes) {
            Settle::Again => {
                drop(m);
                retakes = retakes.saturating_sub(1);
                before = Some(a);
                continue;
            }
            Settle::Black(x) => x,
        };
        areas.extend(m.remembered(now));
        drop(m);
        let n = black_out(&mut img, r, &norm(areas));
        return Ok(Taken::Pic(img, n));
    }
}

/// Whether a private process has a top-level window on this desktop, shown, minimized or
/// cloaked (on another virtual desktop: Task View shows its live thumbnail).
fn private_exists(p: &private::Private) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    win::windows_here().into_iter().any(|h| {
        let h = HWND(h as *mut _);
        // SAFETY: a pure query on a window handle (a vanished one answers false).
        unsafe { IsWindowVisible(h) }.as_bool() && (p.has(win::pid_of(h)) || win::is_own_prompt(h))
    })
}

/// The owner's screen as [`take`] sees it.
pub struct RealScreen(pub Rect);

impl Screen for RealScreen {
    fn list(&mut self) -> Listing {
        // a fresh scan: a password manager that just started counts
        let p = private::scan();
        let wins = win::list(true, &p);
        let shown = wins.iter().any(|w| w.private);
        listing_of(&wins, !shown && private_exists(&p))
    }
    fn copy(&mut self) -> Result<Image, String> {
        capture::grab_screen(self.0)
    }
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
    fn pause(&mut self, d: std::time::Duration) {
        std::thread::sleep(d);
    }
}

/// The [`Memory`] of the desktop this thread is on (process-wide: every call and recording on
/// that desktop shares it).
pub fn memory_here() -> std::sync::Arc<std::sync::Mutex<Memory>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    static ALL: Mutex<Option<HashMap<String, Arc<Mutex<Memory>>>>> = Mutex::new(None);
    ALL.lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_default()
        .entry(crate::desktop::here_key())
        .or_default()
        .clone()
}

/// Why the screen can't be copied from this call (None: it can).
fn screen_refusal() -> Option<String> {
    if crate::desktop::ghost() {
        return Some("a ghost app is pictured by window, never by screen (that is the owner's): screenshot window=... desktop=ghost; apps desktop=ghost lists them".into());
    }
    if crate::desktop::on_hidden() {
        return Some("a headless desktop has no screen to copy: take a window picture (screenshot window=...; apps lists them), or desktop=real for the owner's screen".into());
    }
    use crate::lockstate::{Mode, Need, check};
    check(Mode::Real, Need::ScreenPicture, win::state()).err()
}

/// A still screen picture with every private area blacked out ([`take`]).
pub(super) fn screen_image(r: Rect) -> Result<(Image, usize), String> {
    if let Some(why) = screen_refusal() {
        return Err(why);
    }
    // a copy that failed is said by its cause, read now (the session may have locked between)
    let taken = take(&mut RealScreen(r), &memory_here(), r, true).map_err(|raw| {
        match raw.strip_prefix("screen copy: ") {
            Some(raw) => {
                crate::lockstate::screen_copy_failed(win::state(), raw, win::remote_session())
            }
            None => raw,
        }
    })?;
    match taken {
        Taken::Pic(img, n) => Ok((img, n)),
        Taken::Moving => Err(KEPT_MOVING.into()),
    }
}

/// Black `areas` (screen pixels) out of `img`, a picture of screen rect `r`: how many fell in it.
pub fn black_out(img: &mut Image, r: Rect, areas: &[Rect]) -> usize {
    let mut n = 0;
    for pa in areas {
        let i = pa.intersect(&r);
        if !i.empty() {
            img.fill(
                Rect::new(i.l - r.l, i.t - r.t, i.r - r.l, i.b - r.t),
                [0, 0, 0],
            );
            n += 1;
        }
    }
    n
}

/// A window's picture: its pixels, how it was made, the screen point its top left shows, and
/// how many private areas were blacked out of it.
pub struct Pic {
    pub img: Image,
    pub how: String,
    pub origin: (i32, i32),
    pub private: usize,
}

/// One window's picture: drawn by itself; if it can't draw itself, the screen where it
/// shows (blacked out as any screen picture).
///
/// A Chromium window on a hidden desktop draws itself ONCE (`win::still_on_hidden`): when
/// its browser has a DevTools port, the page is the browser's own picture of it, taken now
/// (`cdp.rs`), laid into the window's frame. `exact`: that picture as PNG (a screenshot);
/// else JPEG (a recording's frame).
///
/// With the screen point its top left shows and the private areas blacked out. A window copied from the screen while it hangs off the left or top edge is pictured
/// as `window ∩ screen`: its origin is that rect's corner, not the window's (as built, OCR
/// boxes, marks and `from_image` clicks were off by the overhang).
pub(super) fn window_pic(w: &Win, exact: bool) -> Result<Pic, String> {
    window_pic_in(w, exact, false)?.ok_or_else(|| "the window drew nothing".to_string())
}

/// The part of window `rect` a screen copy can show (`screen`: the whole desktop across every
/// monitor), and the screen point that part's top left is: a window hanging off the left or top
/// edge is pictured from the edge, not from its own corner.
pub fn screen_part(rect: Rect, screen: Rect) -> (Rect, (i32, i32)) {
    let r = rect.intersect(&screen);
    (r, (r.l, r.t))
}

/// [`window_pic`]; `recording`: a frame of a recording. Then a window on the owner's desktop
/// that draws nothing of itself gives None (never the screen where it shows: that has the
/// owner's other windows over it), and a Chromium window whose browser stops giving its page's
/// picture is an error (its picture would be the still of its first second from then on).
fn window_pic_in(w: &Win, exact: bool, recording: bool) -> Result<Option<Pic>, String> {
    let at = (w.rect.l, w.rect.t);
    let pic = |img: Image, how: String| Pic {
        img,
        how,
        origin: at,
        private: 0,
    };
    if w.minimized {
        return Err(
            "it is minimized: restore it first (window action=restore), or read it with ui_tree"
                .into(),
        );
    }
    if crate::desktop::ghost() {
        // never the screen: that is the owner's desktop. Windows' own capture of the one
        // window: the picture a graphics-card app has nowhere else. It is of the whole window
        // rect, invisible resize borders included: cut to the visible frame the origin names
        return match crate::wgc::grab(w.h(), Duration::from_secs(3)) {
            Ok(img) => {
                let img = match capture::window_rect(w.h()) {
                    Some(whole) => capture::cut_to_frame(img, whole, w.rect),
                    None => img,
                };
                Ok(Some(pic(
                    img,
                    "the ghost app's window as Windows composes it".into(),
                )))
            }
            Err(why) => match capture::grab_window(w.h(), w.rect) {
                Ok(img) if !img.blank() => Ok(Some(pic(
                    img,
                    format!("drawn by the window (Windows' capture gave none: {why})"),
                ))),
                _ => Err(format!("no picture of the ghost app's window: {why}")),
            },
        };
    }
    if crate::desktop::on_hidden() {
        // never the screen: that is the owner's desktop
        let own = capture::grab_window(w.h(), w.rect);
        match crate::cdp::picture(w, exact) {
            Some(Ok(page)) => {
                let img = match own {
                    Ok(window) => {
                        let at = win::page_rect(w.h()).map(|r| {
                            Rect::new(
                                r.l - w.rect.l,
                                r.t - w.rect.t,
                                r.r - w.rect.l,
                                r.b - w.rect.t,
                            )
                        });
                        crate::cdp::lay(window, &page, at)
                    }
                    Err(_) => page,
                };
                return Ok(Some(pic(img, LIVE_PAGE.into())));
            }
            // a recording's frames would be the still of its first second from here on
            Some(Err(why)) if recording => {
                return Err(format!(
                    "the browser stopped giving the page's picture ({why}), and the window's own is a still"
                ));
            }
            Some(Err(why)) => {
                return Ok(Some(pic(
                    own?,
                    format!(
                        "drawn by the window on the hidden desktop. NOTE: the browser gave no picture of the page ({why}), so {}",
                        win::STILL
                    ),
                )));
            }
            None => {}
        }
        let img = own?;
        let body = capture::client_in(w.h(), at);
        // A black picture is given with the warning, not refused: a window can be dark
        // for real (a film's dark scene, a game's loading screen, a black terminal), and
        // refusing left the agent blind on exactly those.
        let how = if img.black() {
            // the AI session is an extension's: plain clippy has none to offer
            if crate::ext::ext().session.is_some() {
                format!(
                    "drawn by the window on the hidden desktop, and it is BLACK: if the app never draws here, {BLACK}. Or: {GHOST_HINT}"
                )
            } else {
                format!(
                    "drawn by the window on the hidden desktop, and it is BLACK: if the app never draws here, {GHOST_HINT}"
                )
            }
        } else if !win::still_on_hidden(&w.class) && img.blank_body_in(body) {
            format!(
                "drawn by the window on the hidden desktop, and it is BLANK (one colour under its title): if the app shows more than that, {GHOST_HINT}"
            )
        } else if win::still_on_hidden(&w.class) {
            format!(
                "drawn by the window on the hidden desktop. NOTE: {}",
                win::STILL
            )
        } else {
            "drawn by the window on the hidden desktop".into()
        };
        return Ok(Some(pic(img, how)));
    }
    match capture::grab_window(w.h(), w.rect) {
        Ok(img) if !img.blank() => Ok(Some(pic(img, "drawn by the window".into()))),
        // a recording never takes the screen for the window: other windows of the owner's
        // over it would be in the frame
        _ if recording => Ok(None),
        _ => {
            // Windows' own capture of the one window, which needs no screen
            let composed = |how: String| -> Result<Pic, String> {
                let img = crate::wgc::grab(w.h(), Duration::from_secs(3))?;
                if img.blank() {
                    return Err("it gave one colour".into());
                }
                let img = match capture::window_rect(w.h()) {
                    Some(whole) => capture::cut_to_frame(img, whole, w.rect),
                    None => img,
                };
                Ok(pic(img, how))
            };
            let named = format!("\"{}\"", w.title);
            let state = win::state();
            if state != crate::lockstate::State::Unlocked {
                // no screen to stand in (locked, disconnected, a saver, the secure desktop)
                return match composed(format!(
                    "the window as Windows composes it (the session is {}: no screen copy)",
                    state.word()
                )) {
                    Ok(p) => Ok(Some(p)),
                    Err(_) if win::runs_elevated(w.pid) == Some(true) => {
                        Err(crate::lockstate::elevated(&named))
                    }
                    Err(why) => Err(crate::lockstate::window_picture_failed(state, &why)),
                };
            }
            let (r, origin) = screen_part(w.rect, win::virtual_screen());
            let (img, n) = match screen_image(r) {
                Ok(got) => got,
                // the screen refused (a Remote Desktop window minimized, a lock just now): the
                // window as Windows composes it, else why not, by its cause
                Err(e) => {
                    return match composed(
                        "the window as Windows composes it (the screen could not be copied)".into(),
                    ) {
                        Ok(p) => Ok(Some(p)),
                        // UIPI, not a lock: an administrator's window refuses this program
                        Err(_) if win::runs_elevated(w.pid) == Some(true) => {
                            Err(format!("{} ({e})", crate::lockstate::elevated(&named)))
                        }
                        Err(why) => Err(format!(
                            "{e} The window drew nothing of itself, and Windows' window capture gave nothing either ({why})"
                        )),
                    };
                }
            };
            let covered = covered_by(w);
            Ok(Some(Pic {
                img,
                how: if covered {
                    "copied from the screen - other windows cover parts of it".into()
                } else {
                    "copied from the screen".into()
                },
                origin,
                private: n,
            }))
        }
    }
}

/// One picture of what `screenshot` would take (a window, a region, a monitor, the screen),
/// private areas blacked out: a recording's frame.
/// The process of the window a call names (`window`), None when it names none or none is found.
pub fn window_pid(a: &Value) -> Option<u32> {
    window_named(a).map(|w| w.pid)
}

/// The window a call names (`window`), None when it names none or none is found.
pub fn window_named(a: &Value) -> Option<Win> {
    window_arg(a)?;
    resolve(a, "window").ok().map(|(w, _)| w)
}

/// Why a picture or video of the window a call names would NOT show what the window shows
/// (posted to the owner it would pass for the app as it is): a Chromium window on a hidden
/// desktop gives the still of its first second. None: it draws.
pub fn still_refusal(a: &Value) -> Option<String> {
    if !crate::desktop::on_hidden() {
        return None;
    }
    let w = window_named(a)?;
    if !win::still_on_hidden(&w.class) {
        return None;
    }
    match crate::cdp::picture(&w, false) {
        Some(Ok(_)) => None,
        Some(Err(why)) => Some(format!(
            "Not taken: the browser gave no picture of {}'s page ({why}), and {}",
            w.process,
            win::STILL
        )),
        None => Some(format!(
            "Not taken: {}'s window - {}",
            w.process,
            win::STILL
        )),
    }
}

/// How a Chromium window's picture came about when its browser pictured the page.
const LIVE_PAGE: &str =
    "the page as the browser itself draws it now (its DevTools port), in the window's frame";

pub fn frame(a: &Value) -> Result<Image, String> {
    frame_counted(a).map(|(img, _)| img)
}

/// [`frame`] and how many private areas were blacked out of it.
pub fn frame_counted(a: &Value) -> Result<(Image, usize), String> {
    if window_arg(a).is_some() {
        let (w, _p) = resolve(a, "window")?;
        let p = window_pic(&w, false)?;
        Ok((p.img, p.private))
    } else {
        let (r, _) = area(a)?;
        screen_image(r)
    }
}

/// What a recording records: one window, held to the handle (and process) it began with, or a
/// rectangle of the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Window { hwnd: isize, pid: u32 },
    Area(Rect),
}

/// Why a recording's frame repeats the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// A private window was opening, closing, minimizing or restoring.
    Moving,
    /// The window drew nothing of itself (on the owner's desktop the screen where it shows
    /// would have the owner's other windows over it).
    Undrawn,
}

/// A recording's frame: a picture and how many private areas were blacked out of it, or none
/// (the frame before stands for it; with no frame before, black of `size`).
pub enum Frame {
    Pic(Image, usize),
    Hold(Held, (u32, u32)),
}

/// The window a recording began with, by its handle alone: gone, or now another process's
/// (a handle reused), is "its window closed". As built each frame resolved the handle like a
/// call does, and a handle that was gone was then tried as a pid (0x403FC is a valid one): the
/// recording could go on with another app's window.
pub fn window_held(hwnd: isize, pid: u32) -> Result<Win, String> {
    let gone = || "its window closed".to_string();
    if !win::is_window(HWND(hwnd as *mut _)) {
        return Err(gone());
    }
    let p = private::scan();
    let w = win::resolve(&Value::String(hwnd_hex(hwnd)), &p)?;
    if w.hwnd != hwnd || w.pid != pid {
        return Err(gone());
    }
    Ok(w)
}

/// What a call's recording records (`window`, else the region, monitor or screen it names), and
/// what it is of.
pub fn record_target(a: &Value) -> Result<(Target, String), String> {
    if window_arg(a).is_some() {
        let (w, _) = resolve(a, "window")?;
        Ok((
            Target::Window {
                hwnd: w.hwnd,
                pid: w.pid,
            },
            format!("window {} {}", hwnd_hex(w.hwnd), q(&clip(&w.title, 60))),
        ))
    } else {
        let (r, what) = area(a)?;
        Ok((Target::Area(r), what))
    }
}

/// A recording's frames of `t` one by one, a held frame repeating the one before (black when
/// none): for a recorder that takes pictures only.
pub fn frames_of(t: Target) -> impl FnMut() -> Result<Image, String> {
    let mut last: Option<Image> = None;
    move || match record_frame(&t)? {
        Frame::Pic(img, _) => {
            last = Some(img.clone());
            Ok(img)
        }
        Frame::Hold(_, (w, h)) => Ok(last.clone().unwrap_or_else(|| Image::new(w, h))),
    }
}

/// One frame of a recording of `t` ([`Frame`]).
pub fn record_frame(t: &Target) -> Result<Frame, String> {
    match t {
        Target::Window { hwnd, pid } => {
            let w = window_held(*hwnd, *pid)?;
            let size = (w.rect.w().max(2) as u32, w.rect.h().max(2) as u32);
            Ok(match window_pic_in(&w, false, true)? {
                Some(p) => Frame::Pic(p.img, p.private),
                None => Frame::Hold(Held::Undrawn, size),
            })
        }
        Target::Area(r) => {
            if let Some(why) = screen_refusal() {
                return Err(why);
            }
            let size = (r.w().max(2) as u32, r.h().max(2) as u32);
            Ok(
                match take(&mut RealScreen(*r), &memory_here(), *r, false)? {
                    Taken::Pic(img, n) => Frame::Pic(img, n),
                    Taken::Moving => Frame::Hold(Held::Moving, size),
                },
            )
        }
    }
}

fn covered_by(w: &Win) -> bool {
    let p = private::scan();
    win::list(false, &p)
        .iter()
        .take_while(|x| x.hwnd != w.hwnd)
        .any(|x| !x.minimized && !x.rect.intersect(&w.rect).empty())
}

pub fn screenshot(ctx: &mut Ctx, a: &Value) -> R {
    let max_edge = arg_i64(a, "max_edge").map(|m| m.clamp(0, 10000) as u32);
    let (img, origin, what, note, hwnd) = if let Some(_wv) = window_arg(a) {
        let (w, _p) = resolve(a, "window")?;
        let p = window_pic(&w, true)?;
        let how = if p.private > 0 {
            format!("{}; {} private area(s) blacked out", p.how, p.private)
        } else {
            p.how
        };
        (
            p.img,
            p.origin,
            format!("window {} {}", hwnd_hex(w.hwnd), q(&clip(&w.title, 60))),
            how,
            Some(w),
        )
    } else {
        let (r, what) = area(a)?;
        let (img, n) = screen_image(r)?;
        let note = if n > 0 {
            format!("{n} private area(s) blacked out")
        } else {
            String::new()
        };
        (img, (r.l, r.t), what, note, None)
    };
    // the default fits what a vision model takes whole (the edge AND the area): a picture the
    // model shrinks again on its side no longer matches the mapping given below
    let (fw, fh) = match max_edge {
        Some(m) => capture::fit(img.w, img.h, m),
        None => capture::fit_model(img.w, img.h),
    };
    let k = f64::from(fw) / f64::from(img.w);
    let mut pic = capture::resize(&img, fw, fh)?;
    let mut legend = Vec::new();
    if arg_bool(a, "marks").unwrap_or(false) {
        let Some(w) = &hwnd else {
            return Err("marks need a window".into());
        };
        let limit = arg_i64(a, "mark_limit").unwrap_or(80).clamp(1, 400) as usize;
        let p = private::scan();
        let u = ctx.uia()?;
        let root = u.window(w.h())?;
        let nodes: Vec<Node> = u.find(&root, &p, None, None, None, None, true, 4000)?;
        let mut boxes = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for n in nodes
            .into_iter()
            .filter(|n| !n.offscreen && !n.rect.intersect(&w.rect).empty())
        {
            if boxes.len() >= limit || !seen.insert((n.rect.l, n.rect.t, n.rect.r, n.rect.b)) {
                continue;
            }
            let r = n.rect.intersect(&w.rect);
            let ir = Rect::new(
                ((r.l - origin.0) as f64 * k) as i32,
                ((r.t - origin.1) as f64 * k) as i32,
                ((r.r - origin.0) as f64 * k).ceil() as i32,
                ((r.b - origin.1) as f64 * k).ceil() as i32,
            );
            if ir.w() < 4 || ir.h() < 4 {
                continue;
            }
            let rf = ctx.refs.add(w.hwnd, &n);
            let num: usize = rf[1..].parse().unwrap_or(0);
            legend.push(format!("{rf} {}", n.line()));
            boxes.push((num, ir));
        }
        let scale = ((f64::from(fw.max(fh)) / 700.0).round() as i32).clamp(1, 3);
        crate::draw::marks(&mut pic, &boxes, scale);
    }
    let fmt = format_of(a, hwnd.is_some());
    let data = capture::encode(&pic, fmt)?;
    ctx.set_shot(Shot { origin, k });
    let mut text = format!(
        "{fw}x{fh} {} of {what}, ~{} tokens. Screen = ({}, {}) + picture / {:.4}.",
        if fmt == Format::Png { "PNG" } else { "JPEG" },
        thousands(capture::tokens(fw, fh)),
        origin.0,
        origin.1,
        k
    );
    if !note.is_empty() {
        text.push_str(&format!(" {note}."));
    }
    if !legend.is_empty() {
        text.push_str(&format!(
            "\nMarks ({}): act with ref eN\n{}",
            legend.len(),
            legend.join("\n")
        ));
    }
    Ok(Res {
        parts: vec![
            Part::Image {
                mime: fmt.mime(),
                data,
            },
            Part::Text(text),
        ],
        error: false,
    })
}

pub fn ui_tree(ctx: &mut Ctx, a: &Value) -> R {
    let depth = arg_i64(a, "depth").unwrap_or(30).clamp(0, 200) as usize;
    let max_nodes = arg_i64(a, "max_nodes").unwrap_or(300).clamp(1, 3000) as usize;
    let offscreen = arg_bool(a, "offscreen").unwrap_or(false);
    let inter = arg_bool(a, "interactive_only").unwrap_or(false);
    let p = private::scan();
    let (hwnd, root, head) = if let Some(r) = arg_str(a, "root") {
        let e = ctx
            .refs
            .get(r)
            .cloned()
            .ok_or_else(|| format!("unknown ref {r}"))?;
        let pid = win::pid_of(HWND(e.hwnd as *mut _));
        if p.has(pid) {
            return Err(p.refusal(pid));
        }
        let u = ctx.uia()?;
        let el = u.resolve(&e)?;
        (
            e.hwnd,
            el,
            format!("under {r} in window {}", hwnd_hex(e.hwnd)),
        )
    } else {
        let w = win::resolve(window_arg(a).ok_or("give window (or root)")?, &p)?;
        let u = ctx.uia()?;
        let el = u.window(w.h())?;
        (w.hwnd, el, format!("window {}", w.line()))
    };
    let u = ctx.uia.as_ref().expect("made above");
    let (lines, shown, skipped) = u.tree(
        hwnd,
        &root,
        &p,
        &mut ctx.refs,
        depth,
        max_nodes,
        offscreen,
        inter,
    )?;
    let mut out = format!("{head}\n{}", lines.join("\n"));
    if skipped > 0 {
        out.push_str(&format!(
            "\n({shown} shown, {skipped} more not listed{}: raise max_nodes, read under a ref with root, or use find_elements)",
            if offscreen { "" } else { " (off-screen ones included)" }
        ));
    }
    Ok(Res::text(out))
}

pub fn find_elements(ctx: &mut Ctx, a: &Value) -> R {
    let (w, p) = resolve(a, "window")?;
    let ctype = match arg_str(a, "type") {
        Some(t) => Some(uia::type_id(t).ok_or_else(|| format!("unknown control type {t:?}"))?),
        None => None,
    };
    let max = arg_i64(a, "max").unwrap_or(20).clamp(1, 500) as usize;
    let (name, aid) = (arg_str(a, "name"), arg_str(a, "automation_id"));
    let interactive = arg_bool(a, "interactive").unwrap_or(false);
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let mut nodes = u.find(
        &root,
        &p,
        name,
        ctype,
        aid,
        arg_str(a, "value"),
        interactive,
        max,
    )?;
    // a virtualized list holds only the rows it shows: one scrolled out of view is asked of
    // the list itself, and brought in
    let mut realized = false;
    if nodes.is_empty() && arg_str(a, "value").is_none() {
        nodes = u.find_virtual(&root, &p, name, ctype, aid, interactive, false, max)?;
        realized = !nodes.is_empty();
    }
    if nodes.is_empty() {
        return Ok(Res::text(format!("nothing matches in {}", w.line())));
    }
    let lines: Vec<String> = nodes
        .iter()
        .map(|n| format!("{} {}", ctx.refs.add(w.hwnd, n), n.line()))
        .collect();
    let note = if realized {
        "\n(from a list that holds only the rows it shows: scrolled into view)"
    } else {
        ""
    };
    Ok(Res::text(format!(
        "in {}\n{}{note}",
        w.line(),
        lines.join("\n")
    )))
}

pub fn ocr(ctx: &mut Ctx, a: &Value) -> R {
    let (img, origin, k, what) = if window_arg(a).is_some() {
        let (w, _) = resolve(a, "window")?;
        let p = window_pic(&w, true)?;
        (p.img, p.origin, 1.0, w.line())
    } else {
        let (r, what) = area(a)?;
        let (img, _) = screen_image(r)?;
        (img, (r.l, r.t), 1.0, what)
    };
    let _ = ctx;
    let lines = crate::ocr::read(&img, origin, k, arg_str(a, "lang"))?;
    if let Some(fq) = arg_str(a, "find") {
        let hits = crate::ocr::find(&lines, fq);
        if hits.is_empty() {
            return Ok(Res::text(format!(
                "{} not found in {what} ({} lines read)",
                q(fq),
                lines.len()
            )));
        }
        let out: Vec<String> = hits
            .iter()
            .map(|(t, r)| {
                let (cx, cy) = r.center();
                format!("[{}] centre {cx},{cy}  {}", r.short(), q(&clip(t, 160)))
            })
            .collect();
        return Ok(Res::text(format!(
            "{} in {what}:\n{}",
            q(fq),
            out.join("\n")
        )));
    }
    let words = arg_bool(a, "words").unwrap_or(false);
    let mut out = format!(
        "{} lines in {what} (boxes are screen pixels):\n",
        lines.len()
    );
    for l in &lines {
        out.push_str(&format!("[{}] {}\n", l.rect.short(), l.text));
        if words {
            for w in &l.words {
                out.push_str(&format!("    [{}] {}\n", w.rect.short(), w.text));
            }
        }
    }
    Ok(Res::text(out.trim_end()))
}

/// `1560` as `1,560`.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod media_tests {
    use super::*;

    fn win(class: &str, title: &str, rect: Rect, private: bool) -> Win {
        Win {
            hwnd: 1,
            title: title.into(),
            class: class.into(),
            pid: 1,
            process: "x.exe".into(),
            rect,
            minimized: false,
            maximized: false,
            topmost: false,
            tool: false,
            see_through: false,
            private,
            private_why: String::new(),
        }
    }

    /// As built the screen was copied FIRST and the private windows listed AFTER: one that
    /// opened or moved in between was pictured where it now is.
    #[test]
    fn a_private_window_that_moves_during_the_copy_is_retaken_then_its_whole_path_goes_black() {
        let at_a = Rect::new(0, 0, 400, 300);
        let at_b = Rect::new(500, 0, 900, 300);
        let (a, b) = ((7, at_a), (7, at_b));
        // the same before and after: black that, no retake
        assert_eq!(settle(&[a], &[a], 2), Settle::Black(vec![at_a]));
        // the order of the lists does not matter
        let other = (8, at_b);
        assert_eq!(
            settle(&[a, other], &[other, a], 0),
            Settle::Black(vec![at_a, at_b])
        );
        // it moved (or opened) while the copy was taken: take it again
        assert_eq!(settle(&[a], &[b], 2), Settle::Again);
        assert_eq!(settle(&[], &[b], 1), Settle::Again);
        // no retake left: both places and the box between them (a drag sweeps all of it)
        assert_eq!(
            settle(&[a], &[b], 0),
            Settle::Black(vec![at_a, Rect::new(0, 0, 900, 300), at_b])
        );
        // dragged diagonally: as built only the two places went black, the corners showed
        let down = (7, Rect::new(300, 200, 700, 500));
        let Settle::Black(got) = settle(&[a], &[down], 0) else {
            panic!("no retake left")
        };
        assert!(got.contains(&Rect::new(0, 0, 700, 500)), "{got:?}");
        // one that closed during the copy is blacked out where it was
        assert_eq!(settle(&[a], &[], 0), Settle::Black(vec![at_a]));
        let mut img = Image::new(1000, 400);
        img.fill(Rect::new(0, 0, 1000, 400), [255, 255, 255]);
        let n = black_out(&mut img, Rect::new(100, 0, 1100, 400), &[at_a, at_b]);
        assert_eq!(n, 2);
        let px = |x: usize| img.px[(10 * 1000 + x) * 4];
        assert_eq!(
            (px(0), px(299), px(300), px(400), px(799), px(800)),
            (0, 0, 255, 0, 0, 255)
        );
    }

    #[test]
    fn the_shells_live_previews_go_black_only_while_a_private_window_exists() {
        let screen = Rect::new(0, 0, 1920, 1080);
        let alt_tab = win(
            "XamlExplorerHostIslandWindow",
            "Task Switching",
            screen,
            false,
        );
        let thumb = win(
            "TaskListThumbnailWnd",
            "",
            Rect::new(800, 900, 1100, 1040),
            false,
        );
        let win10_view = win("Windows.UI.Core.CoreWindow", "Task View", screen, false);
        let other_core = win("Windows.UI.Core.CoreWindow", "Settings", screen, false);
        let app = win("Notepad", "notes", Rect::new(0, 0, 500, 500), false);
        let mut vault = win("KeePass", "", Rect::new(1200, 100, 1600, 600), true);
        let none = [alt_tab.clone(), thumb.clone(), app.clone()];
        assert!(
            listing_of(&none, false).previews.is_empty(),
            "nothing private: nothing to hide"
        );
        // a password manager on another virtual desktop is cloaked: not in the list, and Task
        // View shows its live thumbnail all the same (as built: nothing was hidden)
        let rects = |l: Listing| l.previews.into_iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(
            rects(listing_of(&none, true)),
            vec![screen, Rect::new(800, 900, 1100, 1040)]
        );
        vault.minimized = true; // minimized: its thumbnail is live all the same
        let some = [alt_tab, thumb, win10_view, other_core, app, vault];
        assert_eq!(
            rects(listing_of(&some, false)),
            vec![screen, Rect::new(800, 900, 1100, 1040), screen]
        );
        // and the screen's blackout is those plus the private windows' own areas, once each
        let all = blackout_of(&some);
        assert_eq!(all, vec![screen, Rect::new(800, 900, 1100, 1040)]);
    }

    /// A screen of listings played in order (the last one stays), a clock that moves only when
    /// told, and copies counted.
    struct Script {
        lists: Vec<Listing>,
        at: usize,
        clock: std::time::Instant,
        copies: usize,
        /// Time a copy takes.
        copy_takes: std::time::Duration,
        r: Rect,
    }
    impl Script {
        fn new(lists: Vec<Listing>) -> Script {
            Script {
                lists,
                at: 0,
                clock: std::time::Instant::now(),
                copies: 0,
                copy_takes: std::time::Duration::from_millis(30),
                r: Rect::new(0, 0, 1000, 600),
            }
        }
    }
    impl Screen for Script {
        fn list(&mut self) -> Listing {
            let l = self.lists[self.at.min(self.lists.len() - 1)].clone();
            self.at += 1;
            l
        }
        fn copy(&mut self) -> Result<Image, String> {
            self.copies += 1;
            self.clock += self.copy_takes;
            let mut img = Image::new(self.r.w() as u32, self.r.h() as u32);
            img.fill(Rect::new(0, 0, self.r.w(), self.r.h()), [255, 255, 255]);
            Ok(img)
        }
        fn now(&self) -> std::time::Instant {
            self.clock
        }
        fn pause(&mut self, d: std::time::Duration) {
            self.clock += d;
        }
    }

    fn go(s: &mut Script, mem: &std::sync::Mutex<Memory>, still: bool) -> Result<Taken, String> {
        let r = s.r;
        take(s, mem, r, still)
    }

    fn shown(h: isize, r: Rect) -> Listing {
        Listing {
            private: vec![Seen {
                hwnd: h,
                rect: r,
                minimized: false,
            }],
            areas: vec![(h, r)],
            previews: Vec::new(),
        }
    }

    fn minimized(h: isize, r: Rect) -> Listing {
        Listing {
            private: vec![Seen {
                hwnd: h,
                rect: r,
                minimized: true,
            }],
            areas: Vec::new(),
            previews: Vec::new(),
        }
    }

    fn black_at(img: &Image, x: i32, y: i32) -> bool {
        img.px[((y as u32 * img.w + x as u32) * 4) as usize] == 0
    }

    /// The owner closes a password manager while a screen picture is taken. As built: the
    /// listing before the copy saw it and the one after did not, so the copy was taken again;
    /// the retake saw nothing both times and blacked out nothing, while Windows' close
    /// animation still drew the window's contents. Now the picture waits until the animation
    /// is over (and what was seen is remembered meanwhile).
    #[test]
    fn a_private_window_that_closes_during_a_screen_picture_is_waited_for_not_retaken_bare() {
        let vault = Rect::new(100, 100, 500, 400);
        let mut s = Script::new(vec![shown(9, vault), Listing::default()]);
        let mem = std::sync::Mutex::new(Memory::default());
        let began = s.now();
        let Taken::Pic(img, _) = go(&mut s, &mem, true).unwrap() else {
            panic!("a still picture is taken")
        };
        let waited = s.now() - began;
        assert!(
            waited >= MOTION && waited < STILL_WAIT + std::time::Duration::from_millis(100),
            "{waited:?}"
        );
        assert_eq!(
            s.copies, 2,
            "the copy that raced the close, then the one after it"
        );
        // the window is gone and its animation over: nothing of it to black out
        assert!(!black_at(&img, 200, 200));
        // a recording does not wait: its frame is held while the window is in motion
        let mut s = Script::new(vec![shown(9, vault), Listing::default()]);
        let mem = std::sync::Mutex::new(Memory::default());
        assert!(matches!(go(&mut s, &mem, false).unwrap(), Taken::Moving));
        // ... and the frames after it, until the motion is over
        s.pause(std::time::Duration::from_millis(200));
        assert!(matches!(go(&mut s, &mem, false).unwrap(), Taken::Moving));
        s.pause(MOTION);
        assert!(matches!(go(&mut s, &mem, false).unwrap(), Taken::Pic(..)));
    }

    /// Minimizing and restoring animate outside the window's own rectangle (to and from the
    /// taskbar): frames are held through both, and a still picture waits.
    #[test]
    fn a_private_window_minimized_or_restored_holds_frames_and_still_pictures_wait() {
        let vault = Rect::new(100, 100, 500, 400);
        let mem = std::sync::Mutex::new(Memory::default());
        let mut s = Script::new(vec![shown(9, vault)]);
        // first sight: learnt, not in motion (a window that was there before is not appearing)
        let Taken::Pic(img, n) = go(&mut s, &mem, false).unwrap() else {
            panic!("first frame")
        };
        assert!(n == 1 && black_at(&img, 200, 200));
        s.lists = vec![minimized(9, vault)];
        s.at = 0;
        assert!(matches!(go(&mut s, &mem, false).unwrap(), Taken::Moving));
        // a still picture waits the animation out; the place it left stays black meanwhile
        let began = s.now();
        let Taken::Pic(img, _) = go(&mut s, &mem, true).unwrap() else {
            panic!("a still")
        };
        assert!(s.now() - began >= std::time::Duration::from_millis(400));
        assert!(!black_at(&img, 200, 200), "minimized: nothing of it shows");
        // restored: in motion again
        s.lists = vec![shown(9, vault)];
        s.at = 0;
        assert!(matches!(go(&mut s, &mem, false).unwrap(), Taken::Moving));
        s.pause(MOTION);
        let Taken::Pic(img, _) = go(&mut s, &mem, false).unwrap() else {
            panic!("after the restore")
        };
        assert!(black_at(&img, 200, 200));
    }

    /// A private window dragged across the screen during a copy: retaken twice, then the box
    /// it swept is black; and a window that keeps changing makes a still picture give up
    /// rather than show it.
    #[test]
    fn a_drag_is_retaken_then_its_sweep_goes_black_and_endless_motion_is_refused() {
        let mem = std::sync::Mutex::new(Memory::default());
        let at = |x: i32, y: i32| shown(9, Rect::new(x, y, x + 200, y + 150));
        let mut s = Script::new(vec![at(0, 0), at(100, 100), at(200, 200), at(300, 300)]);
        let Taken::Pic(img, _) = go(&mut s, &mem, true).unwrap() else {
            panic!("a still")
        };
        assert_eq!(s.copies, 3, "the first copy and two retakes");
        // the box from (200,200) to (500,450) is black, its corner (480, 210) too
        assert!(black_at(&img, 480, 210) && black_at(&img, 210, 440));
        assert!(!black_at(&img, 700, 500));
        // a window that opens and closes over and over: refused after STILL_WAIT
        let mem = std::sync::Mutex::new(Memory::default());
        let mut blink = vec![Listing::default()];
        for _ in 0..200 {
            blink.push(at(0, 0));
            blink.push(Listing::default());
        }
        let mut s = Script::new(blink);
        let err = go(&mut s, &mem, true).err().unwrap();
        assert_eq!(err, KEPT_MOVING);
    }

    /// A recording keeps to the window it began with: a handle that is no window any more is
    /// "its window closed". As built each frame resolved it like a call's argument, and a gone
    /// handle was then tried as a pid: here the number is this process's pid, which has a
    /// window, so the recording went on with that window.
    #[test]
    fn a_recording_window_is_held_by_its_handle_never_by_a_pid() {
        if !crate::live_test::live_desktop("a_recording_window_is_held_by_its_handle") {
            return;
        }
        const D: &str = "clippy-held";
        crate::util::process_setup();
        let tw = crate::testkit::TestWindow::open("clippy held window", Some(D), 100);
        let (main, me) = (tw.main, std::process::id());
        std::thread::spawn(move || {
            crate::desktop::Desk::open(D).unwrap().enter().unwrap();
            assert_eq!(window_held(main, me).unwrap().hwnd, main);
            // the same handle in another process's name: not the window it began with
            assert_eq!(window_held(main, me + 4).unwrap_err(), "its window closed");
            // the pid as a handle: the old fallback found this process's window
            let pid_as_handle = me as isize;
            if !win::is_window(HWND(pid_as_handle as *mut _)) {
                assert!(
                    resolve(
                        &serde_json::json!({ "window": hwnd_hex(pid_as_handle) }),
                        "window"
                    )
                    .is_ok()
                );
                assert_eq!(
                    window_held(pid_as_handle, me).unwrap_err(),
                    "its window closed"
                );
            }
        })
        .join()
        .unwrap();
        drop(tw);
    }

    /// A window copied from the screen while it hangs off the left or top edge is pictured from
    /// the edge: its picture's origin is the visible part's corner (as built, OCR boxes, marks
    /// and `from_image` clicks were off by the overhang).
    #[test]
    fn a_window_off_the_left_and_top_edges_is_pictured_from_the_edge() {
        let screen = Rect::new(-1920, 0, 1920, 1080);
        let off = Rect::new(-2000, -50, -1500, 400);
        assert_eq!(
            screen_part(off, screen),
            (Rect::new(-1920, 0, -1500, 400), (-1920, 0))
        );
        let inside = Rect::new(10, 20, 300, 200);
        assert_eq!(screen_part(inside, screen), (inside, (10, 20)));
    }
    #[test]
    fn thousands_are_grouped() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1560), "1,560");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
