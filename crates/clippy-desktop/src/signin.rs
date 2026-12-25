//! The sign-in window: clippy's browser on the owner's screen, for the one thing only they can
//! do there.
//!
//! What was in the way: it was a second window of the same browser the owner uses, behind
//! theirs, and nobody knew when it was done. The owner signed in to the site in their own
//! browser, said so, and the agent met the sign-in page again, twice.
//!
//! So a helper process (`<program> signin-watch <desktop> <site>`, started by `web action=owner`)
//! stays with that window until it is gone:
//! - it brings it up above the owner's windows, in the middle of the screen the pointer is on
//!   (never taking the keyboard), again each time they turn to another window, until they have
//!   been in it;
//! - it draws a frame round it in clippy's own colour, with a line that names the site
//!   ([`words`]): the owner's own browser has none;
//! - it looks at where the page stands once a second (`reader::step`: the sign-in form, a
//!   second step, a page that still offers "Sign in", or the site itself) and tells nobody
//!   what is on it. Once the site shows itself signed in ([`Progress`]), it closes the window
//!   as the owner would, so the browser writes its cookies;
//! - it keeps what it saw in the site's ticket ([`Ticket`], `signin-<site>.json` in the settings
//!   folder; two sites can be asked for at once):
//!   `web action=signed_in` and the next `web action=open` read it, in any process.
//!
//! It never types, presses or reads a box in that window.

use crate::reader::Step;
use crate::util::Rect;
use crate::win;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CombineRgn, CreateFontIndirectW, CreateRectRgn,
    CreateSolidBrush, DRAW_TEXT_FORMAT, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DeleteObject, DrawTextW, EndPaint, FillRect, HDC, InvalidateRect, LOGFONTW, PAINTSTRUCT,
    RGN_DIFF, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// The frame's window class (`win::is_own_prompt`: clippy's own, no tool acts on it).
pub const FRAME_CLASS: &str = "ClippySignIn";
/// The ticket of a sign-in this old says nothing any more.
const TICKET_HOLDS_S: u64 = 24 * 3600;
/// How long after it shows a window that was never looked at counts as unfinished.
const FIRST_LOOK_S: u64 = 45;
/// How long the site must show itself signed in before the window closes: a page that only
/// passes through (a redirect, "one moment") is not the end.
const IN_FOR: Duration = Duration::from_millis(2500);
/// How long an ended sign-in may take to close: the browser writes its cookies as it goes.
pub const CLOSE_WAIT: Duration = Duration::from_secs(20);

/// What is known of the sign-in on the owner's screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ticket {
    /// The browser's first process, and when it was born.
    pub pid: u32,
    pub born: u64,
    /// The page the agent asked for.
    pub url: String,
    /// "waiting", "signed-in" (seen, and the window closed) or "closed" (the owner closed it
    /// before that was seen).
    pub state: String,
    /// Where the page stood at the last look ([`Step::word`]), empty before the first.
    pub step: String,
    /// Seconds since 1970 when the window was put up.
    pub at: u64,
    /// The agent that asked for it ([`crate::share::Whose::agent`]).
    pub agent: u64,
    /// The window is minimized: the owner may not know it is there.
    pub minimized: bool,
}

fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Ticket {
    pub fn new(pid: u32, born: u64, url: &str) -> Ticket {
        Ticket {
            pid,
            born,
            url: url.into(),
            state: "waiting".into(),
            step: String::new(),
            at: now_s(),
            agent: crate::share::me().agent,
            minimized: false,
        }
    }

    /// The site's part of its file name ([`site_base`]).
    pub fn key(&self) -> String {
        site_base(&self.url)
    }

    fn json(&self) -> Value {
        json!({"pid": self.pid, "born": self.born.to_string(), "url": self.url,
               "state": self.state, "step": self.step, "at": self.at,
               "agent": self.agent.to_string(), "minimized": self.minimized})
    }

    fn from_json(v: &Value) -> Option<Ticket> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Some(Ticket {
            pid: v.get("pid")?.as_u64()? as u32,
            born: s("born")?.parse().ok()?,
            url: s("url")?,
            state: s("state")?,
            step: s("step")?,
            at: v.get("at")?.as_u64()?,
            agent: s("agent")?.parse().ok()?,
            minimized: v.get("minimized")?.as_bool()?,
        })
    }

    /// The site, as the owner and the agent are told it.
    pub fn site(&self) -> String {
        site_name(&self.url)
    }

    /// Whether the window still shows something only the owner can finish. Before the first look
    /// at it (its page is loading) it does, for [`FIRST_LOOK_S`].
    pub fn unfinished(&self) -> bool {
        self.state == "waiting"
            && match Step::of_word(&self.step) {
                Some(s) => s != Step::In,
                None => now_s().saturating_sub(self.at) < FIRST_LOOK_S,
            }
    }
}

/// A site as people name it (pure): its host with no `www.`.
pub fn site_name(url: &str) -> String {
    crate::gate::host_of(url)
        .map(|h| h.trim_start_matches("www.").to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "the site".into())
}

/// The part of a host its owner registered (pure): `accounts.google.com` and `mail.google.com`
/// are one site; `shop.co.uk` keeps three parts.
fn base(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    let n = parts.len();
    let keep = if n >= 3 && parts[n - 1].len() == 2 && parts[n - 2].len() <= 3 {
        3
    } else {
        2
    };
    parts[n.saturating_sub(keep)..].join(".")
}

/// The site of an address, as its profile folder and its ticket are named (pure): the part of
/// the host its owner registered, a number address whole.
pub fn site_base(url: &str) -> String {
    match crate::gate::host_of(url) {
        Some(h) if h.contains('.') && !h.contains(' ') => {
            if h.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                h
            } else {
                base(&h)
            }
        }
        Some(h) if !h.contains(' ') => h,
        _ => "other".into(),
    }
}

/// Whether two addresses are pages of one site (pure).
pub fn same_site(a: &str, b: &str) -> bool {
    match (crate::gate::host_of(a), crate::gate::host_of(b)) {
        (Some(a), Some(b)) => base(&a) == base(&b),
        _ => false,
    }
}

/// The looks at a sign-in so far.
#[derive(Default)]
pub struct Progress {
    /// Something of the owner's to do was seen: without it a page that shows itself is not
    /// known to have been signed in to just now.
    saw: bool,
    since: Option<Instant>,
}

/// What a look says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The owner is at it.
    Wait,
    /// It can't be told: the owner closes the window when they are done.
    Unsure,
    Done,
}

impl Progress {
    /// Take one look (pure): `step` where the page stands (None: no page yet), `on_site` whether
    /// it is a page of the site asked for, `alone` whether the browser has no second window (a
    /// "Sign in with Google" one) open.
    pub fn look(
        &mut self,
        step: Option<Step>,
        on_site: bool,
        alone: bool,
        now: Instant,
    ) -> Verdict {
        match step {
            Some(Step::In) if alone => {
                let since = *self.since.get_or_insert(now);
                let stood = now.saturating_duration_since(since);
                if self.saw && on_site {
                    if stood >= IN_FOR {
                        return Verdict::Done;
                    }
                } else if stood >= IN_FOR * 2 {
                    return Verdict::Unsure;
                }
                Verdict::Wait
            }
            Some(Step::In) | None => {
                self.since = None;
                Verdict::Wait
            }
            Some(_) => {
                self.saw = true;
                self.since = None;
                Verdict::Wait
            }
        }
    }
}

fn tickets_dir() -> Option<std::path::PathBuf> {
    // this crate's tests: a folder of the test run's own
    #[cfg(test)]
    let d = Some(std::env::temp_dir().join(format!("clippy-test-signin-{}", std::process::id())));
    #[cfg(not(test))]
    let d = crate::desktop::settings_dir();
    d
}

fn ticket_file(key: &str) -> Option<std::path::PathBuf> {
    Some(tickets_dir()?.join(format!("signin-{key}.json")))
}

fn read_ticket(f: &std::path::Path) -> Option<Ticket> {
    let text = std::fs::read_to_string(f).ok()?;
    let t = Ticket::from_json(&serde_json::from_str(&text).ok()?)?;
    (now_s().saturating_sub(t.at) <= TICKET_HOLDS_S).then_some(t)
}

/// The sign-ins under way or lately ended, the newest first.
pub fn tickets() -> Vec<Ticket> {
    let Some(dir) = tickets_dir().and_then(|d| std::fs::read_dir(d).ok()) else {
        return Vec::new();
    };
    let mut v: Vec<Ticket> = dir
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("signin-") && n.ends_with(".json")
        })
        .filter_map(|e| read_ticket(&e.path()))
        .collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.at));
    v
}

/// The ticket of the site `key` ([`site_base`]), else the newest. One left "waiting" by a helper
/// that is gone reads as what it is: closed, once its browser is.
pub fn ticket(key: Option<&str>) -> Option<Ticket> {
    let mut t = match key {
        Some(k) => read_ticket(&ticket_file(k)?)?,
        None => tickets().into_iter().next()?,
    };
    if t.state == "waiting" && !crate::private::running(t.pid, t.born) {
        // (the helper writes its last word just after the browser is gone)
        std::thread::sleep(Duration::from_millis(600));
        t = read_ticket(&ticket_file(&t.key())?)?;
        if t.state == "waiting" {
            t.state = "closed".into();
        }
    }
    Some(t)
}

/// The sign-in an agent means that names a site or none: its own newest.
pub fn my_ticket(key: Option<&str>) -> Option<Ticket> {
    if key.is_some() {
        return ticket(key);
    }
    let me = crate::share::me().agent;
    let mine = tickets().into_iter().find(|t| t.agent == me)?;
    ticket(Some(&mine.key()))
}

pub fn keep(t: &Ticket) -> Result<(), String> {
    let f = ticket_file(&t.key()).ok_or("LOCALAPPDATA is not set")?;
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    // a whole new file put in place: a reader never meets half of one
    let tmp = f.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, t.json().to_string()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &f).map_err(|e| format!("{}: {e}", f.display()))
}

/// The site's ticket goes: a new sign-in there begins, or the agent gave it up.
pub fn forget(key: &str) {
    if let Some(f) = ticket_file(key) {
        let _ = std::fs::remove_file(f);
    }
}

/// How long the owner is in the window before it stops coming up above the others.
const BEEN_IN: Duration = Duration::from_millis(2500);
/// How long there is no window of the browser's before the owner is taken to have closed it (a
/// site may close one and open the next).
const GONE: Duration = Duration::from_millis(1500);

/// The frame's two lines (pure): what is asked, and what the owner should know.
pub fn words(site: &str, step: Option<Step>, v: Verdict) -> (String, &'static str) {
    match (v, step) {
        (Verdict::Done, _) => (format!("Signed in to {site}"), "Closing"),
        (Verdict::Unsure, _) => (
            format!("{site} for Clippy"),
            "Close this window when you are done",
        ),
        (_, Some(Step::Check)) => (
            format!("Pass the check on {site} for Clippy"),
            "Closes by itself after it",
        ),
        (_, Some(Step::Code)) => (
            format!("Finish signing in to {site} for Clippy"),
            "Closes by itself after it",
        ),
        _ => (
            format!("Sign in to {site} for Clippy"),
            "Tick \u{201C}Keep me signed in\u{201D}. Closes by itself after it",
        ),
    }
}

// ---------- the helper process ----------

/// Clippy's colour and the ink on it (`0xBBGGRR`, as GDI takes them).
const TEAL: COLORREF = COLORREF(0x00BF_D42D);
const INK: COLORREF = COLORREF(0x0020_100B);
/// The frame's sides and its head, in 96-dpi units.
const SIDE: i32 = 5;
const HEAD: i32 = 58;
/// The sign-in window's size, in 96-dpi units.
pub const SIZE: (i32, i32) = (560, 760);

/// Where the frame goes round a window (pure): its outer box, and whether its head is on top
/// (at the bottom, inside the window, where there is no room above: a maximized window).
pub fn frame_at(window: Rect, work: Rect, side: i32, head: i32) -> (Rect, bool) {
    if window.t - head >= work.t {
        let outer = Rect::new(
            window.l - side,
            window.t - head,
            window.r + side,
            window.b + side,
        );
        (outer, true)
    } else {
        (
            Rect::new(
                window.l.max(work.l),
                window.t.max(work.t),
                window.r.min(work.r),
                window.b.min(work.b),
            ),
            false,
        )
    }
}

/// Where the sign-in window goes (pure): the middle of the work area, its frame in it too.
pub fn window_at(work: Rect, size: (i32, i32), side: i32, head: i32) -> Rect {
    let w = size.0.min(work.w() - 2 * side);
    let h = size.1.min(work.h() - head - side);
    let l = work.l + (work.w() - w) / 2;
    let t = work.t + head + (work.h() - head - side - h) / 2;
    Rect::xywh(l, t, w, h)
}

/// What the frame shows, for its painting.
struct Face {
    title: String,
    line: String,
    dpi: i32,
    /// The head's box in the frame's own pixels.
    head: RECT,
}

thread_local! {
    static FACE: std::cell::RefCell<Option<Face>> = const { std::cell::RefCell::new(None) };
}

fn text(dc: HDC, s: &str, px: i32, weight: i32, mut r: RECT) {
    let mut lf = LOGFONTW {
        lfHeight: -px,
        lfWeight: weight,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };
    for (to, from) in lf.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
        *to = from;
    }
    let mut t: Vec<u16> = s.encode_utf16().collect();
    // SAFETY: a font made, used on the given DC and freed here; the text is this call's own.
    unsafe {
        let f = CreateFontIndirectW(&lf);
        let old = SelectObject(dc, f.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, INK);
        let how =
            DRAW_TEXT_FORMAT(DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0 | DT_END_ELLIPSIS.0);
        DrawTextW(dc, &mut t, &mut r, how);
        SelectObject(dc, old);
        let _ = DeleteObject(f.into());
    }
}

unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: this thread's own window, between its BeginPaint and EndPaint; the brush is
            // made and freed here.
            unsafe {
                let dc = BeginPaint(h, &mut ps);
                let mut all = RECT::default();
                let _ = GetClientRect(h, &mut all);
                let b = CreateSolidBrush(TEAL);
                FillRect(dc, &all, b);
                let _ = DeleteObject(b.into());
                FACE.with(|f| {
                    if let Some(f) = f.borrow().as_ref() {
                        let px = |v: i32| v * f.dpi / 96;
                        let row = |t: i32, b: i32| RECT {
                            left: f.head.left + px(16),
                            top: f.head.top + px(t),
                            right: f.head.right - px(16),
                            bottom: f.head.top + px(b),
                        };
                        text(dc, &f.title, px(17), 600, row(6, 32));
                        text(dc, &f.line, px(13), 400, row(31, 52));
                    }
                });
                let _ = EndPaint(h, &ps);
            }
            return LRESULT(0);
        }
        // the frame is no window to click: it never takes the front from the sign-in
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => return LRESULT(0),
        _ => {}
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn make_frame() -> Result<HWND, String> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: a class and a window of this thread's; the strings are literals.
    unsafe {
        let inst = GetModuleHandleW(None).map_err(|e| e.message())?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: inst.into(),
            lpszClassName: w!("ClippySignIn"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("ClippySignIn"),
            w!("Clippy sign-in"),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .map_err(|e| e.message())
    }
}

fn work_area_at(p: Option<(i32, i32)>, h: HWND) -> (Rect, i32) {
    let ms = win::monitors();
    let r = win::frame_of(h);
    let (x, y) = p.unwrap_or(((r.l + r.r) / 2, (r.t + r.b) / 2));
    ms.iter()
        .find(|m| x >= m.rect.l && x < m.rect.r && y >= m.rect.t && y < m.rect.b)
        .or(ms.first())
        .map_or((Rect::new(0, 0, 1280, 720), 96), |m| {
            (m.work, m.scale as i32 * 96 / 100)
        })
}

/// Lay the frame round `browser`, or hide it with it. `last`: what it was
/// laid round before.
fn lay(frame: HWND, browser: HWND, last: &mut Option<(Rect, bool)>) {
    // SAFETY: queries and moves of two windows by handle; the regions made here are Windows'
    // own once set, or freed.
    unsafe {
        if IsIconic(browser).as_bool() || !IsWindowVisible(browser).as_bool() {
            let _ = ShowWindow(frame, SW_HIDE);
            *last = None;
            return;
        }
        let w = win::frame_of(browser);
        let (work, dpi) = work_area_at(None, browser);
        let px = |v: i32| v * dpi / 96;
        let (outer, above) = frame_at(w, work, px(SIDE), px(HEAD));
        let changed = *last != Some((outer, above));
        if changed {
            let (ow, oh) = (outer.w(), outer.h());
            let (hole, head) = if above {
                (
                    Rect::new(px(SIDE), px(HEAD), ow - px(SIDE), oh - px(SIDE)),
                    RECT {
                        left: 0,
                        top: 0,
                        right: ow,
                        bottom: px(HEAD),
                    },
                )
            } else {
                (
                    Rect::new(0, 0, ow, oh - px(HEAD)),
                    RECT {
                        left: 0,
                        top: oh - px(HEAD),
                        right: ow,
                        bottom: oh,
                    },
                )
            };
            let all = CreateRectRgn(0, 0, ow, oh);
            let inside = CreateRectRgn(hole.l, hole.t, hole.r, hole.b);
            CombineRgn(Some(all), Some(all), Some(inside), RGN_DIFF);
            let _ = DeleteObject(inside.into());
            SetWindowRgn(frame, Some(all), true);
            FACE.with(|f| {
                if let Some(f) = f.borrow_mut().as_mut() {
                    f.dpi = dpi;
                    f.head = head;
                }
            });
            *last = Some((outer, above));
            let _ = InvalidateRect(Some(frame), None, false);
        }
        if changed || !IsWindowVisible(frame).as_bool() {
            let _ = SetWindowPos(
                frame,
                None,
                outer.l,
                outer.t,
                outer.w(),
                outer.h(),
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
        }
    }
}

/// The frame belongs to `browser` from now on: Windows keeps an owned window just above its
/// owner, whatever comes between (placed there by hand, it stayed under the window in front:
/// a background program's own window goes no higher).
fn belong(frame: HWND, browser: HWND) {
    // SAFETY: the owner of this thread's own window is set, by handle.
    unsafe { SetWindowLongPtrW(frame, GWLP_HWNDPARENT, browser.0 as isize) };
}

/// Put the sign-in window above the others, the keyboard left where it is. (A Chromium window
/// kept "always on top" from outside only with the frame belonging to it; without, it came up
/// once: hence again at each turn to another window.) `place`: also in
/// the middle of the screen the pointer is on, `step` places down and right of it (beside another
/// site's sign-in).
pub fn raise(h: HWND, place: bool) {
    raise_at(h, place, 0);
}

fn raise_at(h: HWND, place: bool, step: i32) {
    // SAFETY: moves of a window by handle; the point is this call's own.
    unsafe {
        // (a browser may open it maximized, as its last one was)
        if IsIconic(h).as_bool() || (place && IsZoomed(h).as_bool()) {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let mut r = Rect::new(0, 0, 0, 0);
        if place {
            let mut p = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut p);
            let (work, dpi) = work_area_at(Some((p.x, p.y)), h);
            let px = |v: i32| v * dpi / 96;
            r = window_at(work, (px(SIZE.0), px(SIZE.1)), px(SIDE), px(HEAD));
            let by = px(44) * step;
            r = Rect::xywh(
                (r.l + by).min(work.r - r.w()),
                (r.t + by).min(work.b - r.h()),
                r.w(),
                r.h(),
            );
            r = win::outer_for(r, win::frame_of(h), win::outer_of(h));
        } else {
            flags |= SWP_NOMOVE | SWP_NOSIZE;
        }
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.l, r.t, r.w(), r.h(), flags);
    }
}

/// `<program> signin-watch <desktop> <site>`: stay with the site's sign-in until its window is gone.
pub fn watch_main(args: &[String]) -> i32 {
    let (Some(desktop), Some(site)) = (args.first(), args.get(1)) else {
        eprintln!("signin-watch <desktop> <site>");
        return 2;
    };
    match watch(desktop, site) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// Run `f` on a new thread that is on `desktop`.
fn on<T: Send + 'static>(
    desktop: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> std::thread::JoinHandle<Option<T>> {
    let desktop = desktop.to_string();
    std::thread::spawn(move || {
        let here = crate::desktop::thread_desktop();
        let _held = if here.is_some_and(|d| d.eq_ignore_ascii_case(&desktop)) {
            None
        } else {
            let d = crate::desktop::Desk::open(&desktop)?;
            d.enter().ok()?;
            Some(d)
        };
        Some(f())
    })
}

/// [`watch_main`]'s work, on a thread of its own on `desktop`.
pub fn watch(desktop: &str, site: &str) -> Result<(), String> {
    crate::util::process_setup();
    let t = ticket(Some(site)).ok_or("no sign-in is waiting")?;
    let d = desktop.to_string();
    on(desktop, move || stay(t, &d))
        .join()
        .map_err(|_| "the sign-in helper stopped".to_string())?
        .ok_or_else(|| format!("desktop {desktop} could not be entered"))?
}

fn stay(mut t: Ticket, desktop: &str) -> Result<(), String> {
    let alive = |t: &Ticket| crate::private::running(t.pid, t.born);
    let until = Instant::now() + Duration::from_secs(20);
    let browser = loop {
        if let Some(h) = crate::web::handed_windows(t.pid, t.born).first() {
            break HWND(*h as *mut _);
        }
        if !alive(&t) || Instant::now() > until {
            t.state = "closed".into();
            return keep(&t);
        }
        std::thread::sleep(Duration::from_millis(60));
    };
    let site = t.site();
    let frame = make_frame()?;
    belong(frame, browser);
    let beside = tickets()
        .iter()
        .filter(|o| o.state == "waiting" && o.pid != t.pid && alive(o))
        .count();
    raise_at(browser, true, beside.min(6) as i32);
    let show = |step: Option<Step>, v: Verdict| {
        let (title, line) = words(&site, step, v);
        FACE.with(|f| {
            let mut f = f.borrow_mut();
            let (dpi, head) = f
                .as_ref()
                .map_or((96, RECT::default()), |f| (f.dpi, f.head));
            *f = Some(Face {
                title,
                line: line.into(),
                dpi,
                head,
            });
        });
        // SAFETY: this thread's own window.
        let _ = unsafe { InvalidateRect(Some(frame), None, false) };
    };
    show(None, Verdict::Wait);

    // the looks at the page run beside the frame: one can take a second, and the frame follows
    // the window meanwhile
    let (tx, rx) = std::sync::mpsc::channel::<(Option<(String, Step)>, usize)>();
    let (pid, born) = (t.pid, t.born);
    let main = browser.0 as isize;
    let looks = on(desktop, move || {
        let mut u: Option<crate::uia::Uia> = None;
        loop {
            let ws = crate::web::handed_windows(pid, born);
            // (let go of once no window is left: a browser stays up while its elements are held)
            if ws.is_empty() {
                u = None;
            } else if u.is_none() {
                u = crate::uia::Uia::new().ok();
            }
            // the first window may have gone (a site that opens its page in a new one)
            let at = if ws.contains(&main) {
                Some(main)
            } else {
                ws.first().copied()
            };
            let seen = at
                .zip(u.as_ref())
                .and_then(|(h, u)| crate::web::stands(u, HWND(h as *mut _)));
            if tx.send((seen, ws.len())).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(700));
        }
    });

    let mut progress = Progress::default();
    let mut laid = None;
    let mut last = (None, Verdict::Wait);
    let mut closing: Option<Instant> = None;
    let mut gone: Option<Instant> = None;
    let mut been_in = false;
    // whether the owner was ever in it: only then a minimized window is their doing
    let mut touched = false;
    let mut in_since: Option<Instant> = None;
    let mut front = 0;
    let mut at = browser;
    let mut msg = MSG::default();
    while alive(&t) {
        // SAFETY: this thread's own message queue.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
        }
        if !win::is_window(at)
            && let Some(h) = crate::web::handed_windows(t.pid, t.born).first()
        {
            at = HWND(*h as *mut _);
            belong(frame, at);
            laid = None;
        }
        lay(frame, at, &mut laid);
        // up again each time the owner turns to another window, until they have been in this
        // one for a while or have minimized it: from then on it is a window like any other. (A
        // browser takes the front for a moment as it starts, by itself: that is not the owner.)
        // SAFETY: a query on a window by handle.
        let iconic = unsafe { IsIconic(at) }.as_bool();
        if iconic != t.minimized {
            t.minimized = iconic;
            let _ = keep(&t);
        }
        // minimized before the owner was ever in it (by another program, or with every window
        // at once): they may never have seen it
        if iconic && !touched {
            raise(at, false);
        }
        if !been_in && !iconic {
            let now = win::foreground();
            let theirs = now != 0 && win::pid_of(HWND(now as *mut _)) == t.pid;
            if theirs {
                let since = in_since.get_or_insert(Instant::now()).elapsed();
                touched |= since > Duration::from_millis(400);
                // a "Sign in with ..." window of the site's is not to wait behind this one
                let popup = now != at.0 as isize && now != frame.0 as isize;
                been_in = since > BEEN_IN || popup;
                if been_in {
                    for h in [at, frame] {
                        // SAFETY: a restack of two windows by handle.
                        let _ = unsafe {
                            SetWindowPos(
                                h,
                                Some(HWND_NOTOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                            )
                        };
                    }
                    if popup {
                        raise(HWND(now as *mut _), false);
                    }
                }
            } else {
                in_since = None;
                if now != front {
                    raise(at, false);
                }
            }
            front = now;
        }
        while let Ok((seen, windows)) = rx.try_recv() {
            if windows == 0 {
                gone.get_or_insert(Instant::now());
            } else {
                gone = None;
            }
            if closing.is_some() {
                continue;
            }
            let step = seen.as_ref().map(|(_, s)| *s);
            let on_site = seen.as_ref().is_some_and(|(u, _)| same_site(u, &t.url));
            let v = progress.look(step, on_site, windows <= 1, Instant::now());
            if let Some(s) = step
                && t.step != s.word()
            {
                t.step = s.word().into();
                let _ = keep(&t);
            }
            if last != (step, v) && (step.is_some() || last.0.is_none()) {
                show(step, v);
                last = (step, v);
            }
            if v == Verdict::Done {
                closing = Some(Instant::now());
            }
        }
        // the owner closed it: the window is what they see, its process may stay up long after
        if gone.is_some_and(|g| g.elapsed() > GONE) {
            break;
        }
        // the owner reads "Signed in" for a moment, then the window goes as if they closed it
        if let Some(c) = closing
            && c.elapsed() > Duration::from_millis(1200)
        {
            crate::web::close_handed(t.pid, t.born);
            t.state = "signed-in".into();
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    drop(rx);
    // SAFETY: this thread's own window.
    let _ = unsafe { DestroyWindow(frame) };
    let _ = looks.join();
    // its cookies are written as it goes: one still up after that is ended, or the next `open`
    // would meet a browser with no window
    crate::web::end_handed(t.pid, t.born);
    if t.state == "waiting" {
        // the owner closed it: signed in if the site had shown itself after their sign-in
        let done = last.0 == Some(Step::In) && progress.saw;
        t.state = if done { "signed-in" } else { "closed" }.into();
    }
    // (an agent that took the browser back has thrown the ticket away: it stays away)
    if ticket_file(&t.key()).is_some_and(|f| f.exists()) {
        keep(&t)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_is_done_once_the_site_shows_itself_after_one() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut p = Progress::default();
        assert_eq!(p.look(None, false, true, at(0)), Verdict::Wait);
        assert_eq!(
            p.look(Some(Step::SignIn), true, true, at(500)),
            Verdict::Wait
        );
        assert_eq!(
            p.look(Some(Step::Code), true, true, at(9000)),
            Verdict::Wait
        );
        assert_eq!(
            p.look(Some(Step::In), true, true, at(10_000)),
            Verdict::Wait
        );
        // a page passing through starts the count again
        assert_eq!(p.look(None, false, true, at(11_000)), Verdict::Wait);
        assert_eq!(
            p.look(Some(Step::In), true, true, at(12_000)),
            Verdict::Wait
        );
        assert_eq!(
            p.look(Some(Step::In), true, true, at(14_400)),
            Verdict::Wait
        );
        assert_eq!(
            p.look(Some(Step::In), true, true, at(14_500)),
            Verdict::Done
        );
    }

    #[test]
    fn a_sign_in_is_not_done_beside_an_open_popup_nor_on_another_site() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut p = Progress::default();
        p.look(Some(Step::SignedOut), true, true, at(0));
        // "Sign in with Google" is open in a window of its own
        assert_eq!(p.look(Some(Step::In), true, false, at(1000)), Verdict::Wait);
        assert_eq!(p.look(Some(Step::In), true, false, at(9000)), Verdict::Wait);
        // the page ended up on another site: the owner says when
        assert_eq!(
            p.look(Some(Step::In), false, true, at(10_000)),
            Verdict::Wait
        );
        assert_eq!(
            p.look(Some(Step::In), false, true, at(20_000)),
            Verdict::Unsure
        );
        // a page that never asked for a sign-in
        let mut p = Progress::default();
        p.look(Some(Step::In), true, true, at(0));
        assert_eq!(
            p.look(Some(Step::In), true, true, at(6000)),
            Verdict::Unsure
        );
    }

    #[test]
    fn pages_of_one_site_are_one_site() {
        for (a, b) in [
            (
                "https://www.linkedin.com/login",
                "https://linkedin.com/feed/",
            ),
            ("https://mail.google.com/", "https://accounts.google.com/x"),
            ("https://www.shop.co.uk/a", "https://pay.shop.co.uk/b"),
        ] {
            assert!(same_site(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("https://one.co.uk/", "https://two.co.uk/"),
            (
                "https://linkedin.com.evil.example/",
                "https://linkedin.com/",
            ),
            ("about:blank", "https://linkedin.com/"),
        ] {
            assert!(!same_site(a, b), "{a} {b}");
        }
        assert_eq!(site_name("https://www.linkedin.com/in/me/"), "linkedin.com");
        for (url, site) in [
            ("https://www.linkedin.com/in/me/", "linkedin.com"),
            ("https://mail.google.com/", "google.com"),
            ("http://127.0.0.1:8799/home", "127.0.0.1"),
            ("http://localhost:3000/", "localhost"),
            ("file:///C:/x.html", "other"),
        ] {
            assert_eq!(site_base(url), site, "{url}");
        }
    }

    #[test]
    fn the_frame_goes_round_the_window_and_inside_a_maximized_one() {
        let work = Rect::new(0, 0, 1920, 1040);
        let w = window_at(work, (560, 760), 5, 58);
        assert_eq!((w.w(), w.h()), (560, 760));
        let (outer, above) = frame_at(w, work, 5, 58);
        assert!(above && outer.t >= work.t && outer.b <= work.b);
        assert_eq!(outer.t, w.t - 58);
        // a small screen: the window shrinks, the frame still fits
        let small = Rect::new(0, 0, 1280, 680);
        let w = window_at(small, (560, 760), 5, 58);
        let (outer, above) = frame_at(w, small, 5, 58);
        assert!(above && outer.b <= small.b, "{outer:?}");
        let (outer, above) = frame_at(Rect::new(-8, -8, 1928, 1048), work, 5, 58);
        assert!(!above);
        assert_eq!(outer, work);
    }

    #[test]
    fn the_ticket_says_what_is_still_the_owners_to_do() {
        let mut t = Ticket::new(7, 9, "https://www.linkedin.com/feed/");
        assert_eq!(Ticket::from_json(&t.json()), Some(t.clone()));
        // its page is still loading; one never looked at in all that time holds nobody up
        assert!(t.unfinished());
        t.at -= FIRST_LOOK_S;
        assert!(!t.unfinished());
        t.step = Step::SignIn.word().into();
        assert!(t.unfinished());
        t.step = Step::In.word().into();
        assert!(!t.unfinished());
        t.step = Step::Code.word().into();
        t.state = "closed".into();
        assert!(!t.unfinished());
    }

    #[test]
    fn the_frame_says_what_to_do() {
        let (t, l) = words("linkedin.com", Some(Step::SignIn), Verdict::Wait);
        assert_eq!(t, "Sign in to linkedin.com for Clippy");
        assert!(l.contains("Keep me signed in"), "{l}");
        assert_eq!(
            words("linkedin.com", Some(Step::In), Verdict::Done).0,
            "Signed in to linkedin.com"
        );
        assert!(
            words("x.com", Some(Step::In), Verdict::Unsure)
                .1
                .contains("Close this window")
        );
    }
}
