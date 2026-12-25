//! `web`: clippy's own browser, for looking things up and shopping on the owner's behalf.
//!
//! Which browser: any of the Chromium family (Edge, Chrome, Brave, Vivaldi, Opera, Chromium,
//! Arc, Yandex, Thorium, Whale) or the Firefox family (Firefox, LibreWolf, Waterfox, Zen,
//! Floorp): the owner's setting (`<program> browser <name|path|auto>`, `browser.rs`; `auto` is
//! Edge while clippy's Edge profile exists and the owner never chose, else the PC's default
//! browser for https, Firefox too, else Edge), or the one a call names (`open browser=<name>`,
//! a name only). Each browser has a profile folder of its own (`<settings
//! folder>\browser-<key>`: Edge's is `browser-msedge`), and one more per site the owner signed
//! in to (`browser-msedge@linkedin.com`: a sign-in on their screen takes no other agent's pages
//! away). Several agents use it at once, each in a window of its own (`share.rs`). `launch` has
//! folders apart from these (`browser-<key>-launch`).
//!
//! What was in the way (tried on a shop's results and a marketplace's listings):
//! - the browser said it was a robot. `--remote-debugging-port=0` (and `--remote-debugging-pipe`)
//!   makes Chromium set `navigator.webdriver`, and `--disable-gpu` made it draw with "Microsoft
//!   Basic Render Driver": both are what a site's bot check looks for. The port is now a free
//!   one clippy names, and the GPU is the PC's own (`private::agent_browser_line`).
//! - every agent started on an empty profile: no sign-in, so a marketplace showed its sign-in
//!   wall. The profiles are standing ones, and `action=owner` puts the site's on the
//!   owner's screen for them to sign in to a site, or to pass a check that a person is there.
//!   Clippy never does either for them. That window is framed and watched (`signin.rs`): it
//!   closes by itself once they are in, and `action=signed_in` tells the agent.
//! - reading a page took `ui_tree` (10,000 tokens for one product) and going to one took
//!   three calls. `open` / `read` give the page as text (`reader.rs`).
//!
//! How it drives the browser: as a screen reader does. The address bar's value is set and Enter
//! is posted, links and buttons are pressed through UI Automation, Back and Reload are Windows'
//! own app commands. None of that needs the DevTools port, and all of it is the same in both
//! families: the window (`Chrome_WidgetWin_*`, Firefox's `MozillaWindowClass`), its address bar
//! (Chromium's omnibox, Firefox's URL bar: a ComboBox since Firefox 13x), its page (the
//! Document that is not the browser's own interface; Firefox keeps its other tabs' Documents
//! there, off the screen), its tabs (the TabItems above the page) and the file dialog its page
//! opens. Where Firefox says less: its page says no `busy` (its Stop button does), no box says
//! it holds lines (an empty box is typed), and a list item's words are its name only
//! (`Opts::named_items`). Tried live on Firefox 162 (`firefox_is_driven_own_and_lent_as_chrome_is`).
//!
//! The DevTools port (Chromium only) is there for one thing: a LIVE picture of the page on the
//! hidden desktop (Windows does not redraw a Chromium window there; `cdp.rs` asks the browser
//! for the page's picture and for its page list, nothing else). It listens on 127.0.0.1 only and
//! asks for no password: while the browser runs, any program on this PC, under any Windows
//! account, can drive it, with the sites the owner signed it in to and without the purchase
//! question. So it is the owner's setting (`<program> devtools on|off`, on by default): off, the
//! browser is started with no port, everything here works the same, and a picture of the page
//! is a still. Firefox is started with none, and drawn without the graphics card (its
//! `user.js`): its window's own picture is live on the hidden desktop.
//! `web action=close` closes the agent's pages, and so does the end of its MCP session (from the
//! command line they stay until `web action=close`, or until the agent's program is gone); the
//! browser ends with the last page. The owner's own sign-in browser
//! (`action=owner`) never has a port.
//!
//! The owner's own browser, lent (`window=`, `grant.rs`): either family, the same actions. Its
//! own pages (settings, passwords, extensions: `gate::browser_page`) are refused there.
//!
//! Spending takes the owner's yes (`gate.rs`).

use crate::private;
use crate::reader::{self, Item, Kind, Opts};
use crate::tools::{Ctx, R, Res};
use crate::uia::{self, PageNode, Uia};
use crate::util::*;
use crate::win::{self, Win};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// What the last read showed, so `more` goes on from there.
#[derive(Default)]
pub struct Memo {
    url: String,
    next: usize,
    /// The last whole-page walk: (window, [`page_sig`], since when the page looked like that).
    still: Option<(isize, u64, Instant)>,
}

impl Memo {
    /// Something was done since the last read (a press, keys, another page): the next read
    /// watches the page for [`SMALL_PAGE_STILL`] again.
    pub fn forget_still(&mut self) {
        self.still = None;
    }
}

/// Where a read's watch for a still page starts (pure): a page that looks as the last read of
/// the same window left it has been still since then, so a second read of a small page (`from=`,
/// `find=`, a click that changed nothing) answers at once instead of watching it 1.4 s again.
fn carried_still(
    memo: Option<(isize, u64, Instant)>,
    hwnd: isize,
    part: bool,
    now: Instant,
) -> (Option<u64>, Instant) {
    match memo {
        Some((h, sig, since)) if h == hwnd && !part => (Some(sig), since),
        _ => (None, now),
    }
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {"type": "string", "enum": ["open", "read", "click", "fill", "upload", "more", "back", "reload", "tabs", "tab", "close_tab", "owner", "signed_in", "close"], "description": "open: read url. click: press ref. fill: value into ref. upload: files via ref. more: a list's next part. owner: show the OWNER url (sign-in, captcha); signed_in waits."},
            "url": {"type": "string"},
            "ref": {"type": "string"},
            "value": {"type": "string"},
            "file": {"type": "string"},
            "files": {"type": "array", "items": {"type": "string"}},
            "window": {"type": "string"},
            "submit": {"type": "boolean", "description": "fill: Enter after."},
            "from": {"type": "integer", "description": "read: first line."},
            "max_chars": {"type": "integer"},
            "find": {"type": "string", "description": "read: only lines with these words."},
            "urls": {"type": "boolean", "description": "read: link addresses too."},
            "all": {"type": "boolean", "description": "read: menus in full."},
            "root": {"type": "string", "description": "read: only under this ref."},
            "to": {"type": ["string", "integer"], "description": "tab: number or title words."},
            "everywhere": {"type": "boolean", "description": "close: a left-over browser too."},
            "browser": {"type": "string", "description": "open: edge, chrome..."},
            "wait_ms": {"type": "integer"}
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

/// The folder clippy's browser profiles are in: the settings folder.
fn profile_base() -> std::path::PathBuf {
    // this crate's tests: a folder of the test run's own, never the one the owner signs in to
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!(
        "clippy-test-{}{}",
        std::process::id(),
        // (a sign-in test's profiles are its own: another live test starts on a new folder)
        if owner_desk() == "Default" {
            ""
        } else {
            "-signin"
        }
    ));
    #[cfg(not(test))]
    let base = crate::desktop::settings_dir().unwrap_or_else(std::env::temp_dir);
    base
}

/// Clippy's browser profile folder by a program's file name alone (`msedge.exe`:
/// `browser-msedge`). `launch` names it by what the program is (`browser::launch_key`).
pub fn profile(exe: &str) -> String {
    let stem = exe.trim_end_matches(".exe").trim_end_matches(".EXE");
    profile_of_key(stem)
}

/// Clippy's browser profile folder for a browser's key (`browser.rs`: `msedge`, `chrome`).
pub fn profile_of_key(key: &str) -> String {
    profile_base()
        .join(format!("browser-{key}"))
        .to_string_lossy()
        .into_owned()
}

/// The key of a profile folder when it is one of clippy's own (`<base>\browser-<key>`), None
/// for any other folder (pure).
fn key_of_folder(folder: &str, base: &std::path::Path) -> Option<String> {
    let f = std::path::Path::new(folder.trim_end_matches(['\\', '/']));
    let parent = f.parent()?.to_string_lossy().to_ascii_lowercase();
    let base = base.to_string_lossy().to_ascii_lowercase();
    if parent.trim_end_matches(['\\', '/']) != base.trim_end_matches(['\\', '/']) {
        return None;
    }
    let name = f.file_name()?.to_string_lossy().to_ascii_lowercase();
    name.strip_prefix("browser-")
        .filter(|k| !k.is_empty())
        .map(str::to_string)
}

/// The live tests' switch in a browser line (tests only; the line as it is otherwise).
pub fn with_test_switch(line: String) -> String {
    #[cfg(test)]
    if let Some(s) = *TEST_SWITCH.lock().unwrap_or_else(|e| e.into_inner()) {
        return line.replacen(" --no-first-run", &format!(" {s} --no-first-run"), 1);
    }
    line
}

/// A loopback port nothing listens on, for the browser's DevTools (0 if none could be had:
/// the browser then starts with no DevTools port, and its page is pictured as its window).
pub fn free_port() -> u16 {
    std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(0)
}

/// The DevTools port clippy's browser is started with: a free loopback one while the DevTools
/// setting is `on`, else 0 (started with none).
pub fn devtools_port(on: bool) -> u16 {
    if on { free_port() } else { 0 }
}

/// The address `open` goes to: http(s), a file or about:, written so that it is ONE word on a
/// command line (the browser is started with it). A bare `example.com/x` is https.
pub fn target(url: &str) -> Result<String, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("give url".into());
    }
    if u.chars().any(|c| {
        c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | '^' | '<' | '>' | '|')
    }) || u.starts_with('-')
    {
        return Err(
            "url: one address with no spaces or quotes in it (write a space as %20)".into(),
        );
    }
    let lower = u.to_ascii_lowercase();
    if let Some((scheme, _)) = lower.split_once("://") {
        return match scheme {
            "http" | "https" | "file" => Ok(u.to_string()),
            other => Err(format!(
                "url: {other}:// is not a page (http, https or file)"
            )),
        };
    }
    if lower == "about:blank" {
        return Ok(u.to_string());
    }
    // `javascript:...`, `data:...`: a word and a colon with no port after it
    if let Some((word, rest)) = lower.split_once(':')
        && word.chars().all(|c| c.is_ascii_alphabetic())
        && !rest.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return Err(format!("url: {word}: is not a page (http, https or file)"));
    }
    if !lower.contains('.') && !lower.starts_with("localhost") {
        return Err("url: give a full address (https://...)".into());
    }
    Ok(format!("https://{u}"))
}

/// The main process of every browser running on one of clippy's profile folders (not its
/// renderers or content processes), whichever browser it is: (pid, birth, the folder's key).
fn all_procs() -> Vec<(u32, u64, String)> {
    let base = profile_base();
    private::snapshot()
        .into_iter()
        .filter_map(|p| {
            let family = private::family_of_name(&p.name)?;
            let cmd = private::command_line(p.pid)?;
            if cmd.contains("--type=")
                || (family == private::Family::Gecko && private::gecko_child(&cmd))
            {
                return None;
            }
            let on = private::profile_folder(family, &cmd)?;
            let key = key_of_folder(&on, &base)?;
            Some((p.pid, private::created(p.pid), key))
        })
        .collect()
}

/// [`all_procs`] without the ones `launch` started on a folder of their own ([`launch_folder`]).
fn browser_procs() -> Vec<(u32, u64, String)> {
    let mut v = all_procs();
    v.retain(|(.., k)| !k.contains("-launch"));
    v
}

/// [`browser_procs`] as (pid, birth).
#[cfg(test)]
fn browser_pids() -> Vec<(u32, u64)> {
    pids_of(&browser_procs())
}

/// Whether one of clippy's browsers runs on its profile folder `folder`.
pub(crate) fn runs_on(folder: &str) -> bool {
    key_of_folder(folder, &profile_base())
        .is_some_and(|key| all_procs().iter().any(|(.., k)| *k == key))
}

/// The profile folder `launch` gives the browser of `key`: never the shared browser's (a profile
/// is one process on one desktop: started on an agent's own, every other agent would be shut out
/// of the sign-ins). The first of a few that nobody runs on, or the one running here.
pub fn launch_folder(key: &str) -> String {
    let procs = all_procs();
    let here = win::windows_here();
    let runs_here = |pid: u32| here.iter().any(|h| win::pid_of(HWND(*h as *mut _)) == pid);
    let name = |n: usize| match n {
        1 => format!("{key}-launch"),
        n => format!("{key}-launch{n}"),
    };
    let free = |n: &usize| {
        procs
            .iter()
            .find(|(.., k)| k.eq_ignore_ascii_case(&name(*n)))
            .is_none_or(|(pid, ..)| runs_here(*pid))
    };
    profile_of_key(&name((1..=32).find(free).unwrap_or(1)))
}

/// The key of the profile a site's sign-in is kept in: one per site, so the owner signs in to one
/// on their screen while agents work on in all the others.
fn site_key(base: &str, url: &str) -> String {
    let site: String = crate::signin::site_base(url)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .collect();
    format!("{base}@{site}")
}

/// The browser's key without the site ([`site_key`]).
fn base_key(key: &str) -> &str {
    key.split('@').next().unwrap_or(key)
}

/// The profile `url` is opened in: the site's own once the owner has signed in to it there, else
/// the one every site shares.
fn key_for(base: &str, url: &str) -> String {
    let own = site_key(base, url);
    if std::path::Path::new(&profile_of_key(&own)).is_dir() {
        own
    } else {
        base.to_string()
    }
}

/// Every agent's windows of clippy's browser on this desktop, front to back: (handle, pid, key).
/// Its developer tools' windows are nobody's page.
pub(crate) fn shared_windows() -> Vec<(isize, u32, String)> {
    let procs = browser_procs();
    if procs.is_empty() {
        return Vec::new();
    }
    win::windows_here()
        .into_iter()
        .filter_map(|h| {
            let hw = HWND(h as *mut _);
            let pid = win::pid_of(hw);
            let key = procs.iter().find(|(p, ..)| *p == pid)?.2.clone();
            (win::visible(hw)
                && browser_class(&win::class_of(hw))
                && !win::text_of(hw).trim().is_empty()
                && !crate::tools::run::devtools_window(hw))
            .then_some((h, pid, key))
        })
        .collect()
}

fn whose(w: &(isize, u32, String)) -> Option<crate::share::Whose> {
    crate::share::whose(HWND(w.0 as *mut _))
}

/// This agent's windows of clippy's browser, front to back. One nobody claimed (a popup that came
/// late) is its own when no other agent has a window in that browser and none is opening one.
fn my_pages() -> Vec<(isize, u32, String)> {
    let me = crate::share::me().agent;
    let mut ws = shared_windows();
    if ws.iter().any(|w| whose(w).is_none())
        && let Some(_turn) = crate::share::hold_now()
    {
        ws = shared_windows();
        for w in ws.iter().filter(|w| whose(w).is_none()) {
            let others =
                |o: &(isize, u32, String)| o.1 == w.1 && whose(o).is_some_and(|x| x.agent != me);
            if !ws.iter().any(others) {
                crate::share::claim(HWND(w.0 as *mut _));
            }
        }
    }
    ws.retain(|w| whose(w).is_some_and(|x| x.agent == me));
    ws
}

pub(crate) fn my_windows() -> Vec<isize> {
    my_pages().into_iter().map(|w| w.0).collect()
}

/// How many other agents that are still there have a window in clippy's browser (`pid`: that one).
fn others_in(pid: Option<u32>) -> usize {
    let me = crate::share::me().agent;
    let mut seen: Vec<u64> = shared_windows()
        .iter()
        .filter(|w| pid.is_none_or(|p| p == w.1))
        .filter_map(whose)
        .filter(|w| w.agent != me && w.alive())
        .map(|w| w.agent)
        .collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

/// Do `step`, which may open windows, with the keyboard held; what opens within `wait` of it is
/// this agent's.
pub(crate) fn claiming<T>(wait: Duration, step: impl FnOnce() -> T) -> Result<T, String> {
    let _turn = crate::share::hold()?;
    if !crate::share::here() {
        let out = step();
        std::thread::sleep(wait);
        return Ok(out);
    }
    let before: Vec<isize> = shared_windows().iter().map(|w| w.0).collect();
    let out = step();
    std::thread::sleep(wait);
    for w in shared_windows() {
        if !before.contains(&w.0) && whose(&w).is_none() {
            crate::share::claim(HWND(w.0 as *mut _));
        }
    }
    Ok(out)
}

/// Before `input` keys: the browser's one keyboard focus is in the window meant (the call's, else
/// this agent's front one), where that window's page has its own focus.
pub(crate) fn focus_mine(a: &Value) {
    let Some(h) = a
        .get("window")
        .and_then(Value::as_str)
        .and_then(win::parse_hwnd)
        .or_else(|| my_windows().first().copied())
    else {
        return;
    };
    let hw = HWND(h as *mut _);
    if !crate::share::mine(hw) || !crate::share::focus_is_elsewhere(hw) {
        return;
    }
    if let Ok(u) = Uia::new()
        && let Ok(root) = u.window(hw)
        && let Some(f) = u
            .focused_in(&root)
            .or_else(|| u.page_doc(&root, win::page_rect(hw)))
    {
        let _ = u.take_focus(&f.el, &root);
    }
}

/// `h` comes before this agent's other windows: the one `web` works in.
fn bring(h: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    // SAFETY: a restack of a window by handle.
    let _ = unsafe {
        SetWindowPos(
            HWND(h as *mut _),
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
}

/// What `launch` says of a Firefox started again on clippy's profile folder while one runs
/// there: Firefox hands nothing to the copy running (it runs with -no-remote), and the second
/// one only shows "Firefox is already running, but is not responding" with a Close Firefox
/// button that ends the first.
pub const GECKO_RUNNING: &str = "not started: clippy's Firefox is already running on that profile folder, and a second Firefox there only asks to close the first. web action=open url=... opens a page in it (web action=close ends it)";

fn pids_of(procs: &[(u32, u64, String)]) -> Vec<(u32, u64)> {
    procs.iter().map(|(p, b, _)| (*p, *b)).collect()
}

/// Whether a window of this class is a browser's own window (pure): Chromium's or Firefox's.
fn browser_class(class: &str) -> bool {
    class.starts_with("Chrome_WidgetWin") || class == "MozillaWindowClass"
}

/// The browser's windows on the calling thread's desktop, front to back. On the owner's
/// screen it is private (they are signing in): found there all the same, to be closed.
fn windows_of(pids: &[(u32, u64)], p: &private::Private) -> Vec<Win> {
    win::list(true, p)
        .into_iter()
        .filter(|w| {
            (!w.private || w.private_why == private::HANDED)
                && !w.tool
                && browser_class(&w.class)
                && !w.title.trim().is_empty()
                && pids.iter().any(|(pid, _)| *pid == w.pid)
        })
        .collect()
}

/// The windows of clippy's browser (`pid`, born `born`) while it is on the owner's screen, front
/// to back, on the calling thread's desktop.
pub(crate) fn handed_windows(pid: u32, born: u64) -> Vec<isize> {
    windows_of(&[(pid, born)], &private::scan())
        .into_iter()
        .filter(|w| private::created(w.pid) == born)
        .map(|w| w.hwnd)
        .collect()
}

/// Those windows asked to close, as the owner's own click on X does (the browser writes its
/// cookies as it goes).
pub(crate) fn close_handed(pid: u32, born: u64) {
    for h in handed_windows(pid, born) {
        let _ = win::act(HWND(h as *mut _), "close", &json!({}));
    }
}

/// The sign-in's browser gone: what is left of it is given [`crate::signin::CLOSE_WAIT`] to
/// write its cookies and go by itself, then ended.
pub(crate) fn end_handed(pid: u32, born: u64) {
    // a Chromium profile's cookies are written last: once they are, a process that stays up (it
    // may, long after its window) has nothing more to lose
    let cookies = private::command_line(pid)
        .and_then(|c| private::profile_folder(private::Family::Chromium, &c))
        .map(|f| std::path::Path::new(&f).join(r"Default\Network\Cookies"));
    let written = || {
        let m = std::fs::metadata(cookies.as_ref()?).ok()?;
        m.modified().ok()
    };
    let (t0, had) = (Instant::now(), written());
    while private::running(pid, born) && t0.elapsed() < crate::signin::CLOSE_WAIT {
        if written() != had {
            std::thread::sleep(Duration::from_millis(1500));
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if private::running(pid, born) {
        end_browser_in(&[(pid, born)], &private::scan(), Duration::ZERO);
    }
}

/// Where the page of the sign-in window `h` stands, and its address: all that is taken from it
/// (what the owner types there is never read: a password box says nothing, and no other
/// box's text leaves this function). None while it shows no page.
pub(crate) fn stands(u: &Uia, h: HWND) -> Option<(String, reader::Step)> {
    let root = u.window(h).ok()?;
    let doc = u.page_doc(&root, win::page_rect(h))?;
    let url = doc.value.clone().filter(|v| !v.is_empty())?;
    let (nodes, _) = u.page(&doc.el, &private::Private::default()).ok()?;
    let items: Vec<Item> = nodes.iter().map(|n| item_of(n, doc.rect)).collect();
    let lines = |all: bool| -> Vec<String> {
        let o = Opts {
            all,
            urls: false,
            images: false,
            named_items: win::class_of(h) == "MozillaWindowClass",
        };
        reader::render(&items, o)
            .iter()
            .map(|l| reader::with_refs(l, |_| String::new()))
            .collect()
    };
    let short = lines(false);
    // a page not filled in yet says nothing
    if short.is_empty() || u.busy(&doc.el) {
        return None;
    }
    let step = reader::step(&url, &short, &lines(true));
    Some((url, step))
}

/// Tests: the desktop that stands in for the owner's screen (nothing of a test shows there).
#[cfg(test)]
static TEST_OWNER_DESK: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The desktop the owner sees.
fn owner_desk() -> String {
    #[cfg(test)]
    if let Some(d) = TEST_OWNER_DESK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return d;
    }
    // a debug build tried end to end, its helper process too, without the owner's screen
    #[cfg(debug_assertions)]
    if let Ok(d) = std::env::var("CLIPPY_DEBUG_OWNER_DESK") {
        return d;
    }
    "Default".into()
}

/// Run `f` on a thread that is on the owner's own desktop (a tool's thread is on a hidden
/// one). None when this process has no such desktop (it was itself started on a hidden one).
fn on_owner_desktop<T: Send>(f: impl FnOnce() -> T + Send) -> Option<T> {
    if owner_desk() != "Default" {
        return crate::desktop::on_desktop(&owner_desk(), f);
    }
    std::thread::scope(|s| {
        s.spawn(|| {
            crate::desktop::thread_desktop()
                .is_some_and(|d| d.eq_ignore_ascii_case("Default"))
                .then(f)
        })
        .join()
        .ok()
        .flatten()
    })
}

/// Whether clippy's browser runs now with a DevTools port (it was started while the setting was
/// on: it keeps the port until it is closed).
pub fn running_with_port() -> bool {
    browser_procs().iter().any(|(pid, ..)| {
        private::command_line(*pid).is_some_and(|c| c.contains("--remote-debugging-port="))
    })
}

/// The profile key of clippy's browser that runs (`msedge`, `chrome`), on any desktop.
pub fn running_browser() -> Option<String> {
    browser_procs().into_iter().next().map(|(_, _, k)| k)
}

/// Where the browser of a profile is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    /// Not running.
    Nowhere,
    /// On the shared desktop (this one), with a window.
    Here,
    /// On the owner's screen, for their sign-in.
    Owner,
    /// Running where nobody can see it: an older clippy's, on its agent's own desktop.
    Elsewhere,
}

/// Where the browser of `key` is, and its processes. One that is just going is waited for.
fn where_is(key: &str) -> (At, Vec<(u32, u64)>) {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let mut procs = browser_procs();
        procs.retain(|(.., k)| k.eq_ignore_ascii_case(key));
        let pids = pids_of(&procs);
        if pids.is_empty() {
            return (At::Nowhere, pids);
        }
        if shared_windows()
            .iter()
            .any(|w| pids.iter().any(|(p, _)| *p == w.1))
        {
            return (At::Here, pids);
        }
        if on_owner_desktop(|| !windows_of(&pids, &private::scan()).is_empty()) == Some(true) {
            return (At::Owner, pids);
        }
        if Instant::now() >= until {
            return (At::Elsewhere, pids);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

const ELSEWHERE: &str = "clippy's browser is running where this agent can't see it: an agent that started before clippy was updated has it on its own desktop (new sessions share one browser), or it was left from an earlier session. web action=close everywhere=true ends it: ask the owner first if another agent may be in the middle of something";

/// End the browser: its windows are asked to close (so it writes its cookies), here and on the
/// owner's screen; what is still there after 4 s is ended, each process checked by its birth.
fn end_browser(pids: &[(u32, u64)], p: &private::Private) -> usize {
    end_browser_in(pids, p, Duration::from_secs(4))
}

/// [`end_browser`] with the time its windows get to close by themselves: a sign-in made a moment
/// ago is written as the browser goes, and an ended one loses it.
fn end_browser_in(pids: &[(u32, u64)], p: &private::Private, grace: Duration) -> usize {
    if pids.is_empty() {
        return 0;
    }
    for w in windows_of(pids, p) {
        let _ = win::act(w.h(), "close", &json!({}));
    }
    on_owner_desktop(|| {
        for w in windows_of(pids, &private::scan()) {
            let _ = win::act(w.h(), "close", &json!({}));
        }
    });
    let alive = || {
        pids.iter()
            .filter(|(pid, born)| *born != 0 && private::running(*pid, *born))
            .count()
    };
    let until = Instant::now() + grace;
    while alive() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(150));
    }
    let procs = private::snapshot();
    let private = private::scan_with(&procs);
    let mut ended = Vec::new();
    for (pid, born) in pids {
        if private::running(*pid, *born) {
            for m in crate::tools::run::tree_of(*pid, &procs, &mut private::created, &|x| {
                private.has(x) && private.label(x) != private::HANDED
            }) {
                if crate::tools::run::terminate(m) {
                    ended.push(m);
                }
            }
        }
    }
    // an end is done when the process is gone, not when it is asked: as built the close
    // answered while they were still ending, and a start on the folder right after could meet
    // them
    wait_gone(&ended, Duration::from_secs(2));
    pids.len()
}

/// Wait up to `max` in all for the processes `ended` (pid, birth) to be gone.
fn wait_gone(ended: &[(u32, u64)], max: Duration) {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let until = Instant::now() + max;
    for (pid, born) in ended {
        let left = until.saturating_duration_since(Instant::now());
        // SAFETY: a handle opened to wait on the process, closed at once.
        unsafe {
            if let Ok(h) = OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                *pid,
            ) {
                if private::created_of(h) == *born {
                    let _ = WaitForSingleObject(h, left.as_millis() as u32);
                }
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

/// Go to `url` in the window: the address bar's value, then Enter, as a person would. Enter is
/// posted to the window, so it goes where the focus is: only once the address bar is seen to
/// hold it (a page's button an earlier `act focus` left focused would be pressed instead).
fn go(u: &Uia, w: &Win, url: &str) -> Result<(), String> {
    let _turn = crate::share::hold()?;
    let root = u.window(w.h())?;
    #[cfg(test)]
    if NO_BAR_TEST.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(NO_ADDRESS_BAR.into());
    }
    let bar = u.address_bar(&root).ok_or(NO_ADDRESS_BAR)?;
    u.act(&bar, "set_value", &json!({"value": url}))?;
    // on the owner's screen the focus is given without SetFocus (it would win the foreground
    // with a key press)
    let focused = if crate::desktop::on_hidden() {
        u.take_focus(&bar, &root)
    } else {
        u.take_focus_quietly(&bar, &root)
    };
    if !focused {
        return Err(ADDRESS_BAR_FOCUS.into());
    }
    crate::hinput::press_combo(crate::hinput::key_target(w.h()), "enter")
}

/// What [`go`] answers when it finds no address bar (Vivaldi's and Arc's may be drawn as a page
/// of their own).
const NO_ADDRESS_BAR: &str =
    "the browser's address bar wasn't found (web action=close, then open again)";

/// Tests: [`go`] finds no address bar (the way `open` goes on without one is tried live).
#[cfg(test)]
static NO_BAR_TEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the lent window counts as the one in front (a hidden desktop gives a test's window
/// no foreground), for `open window=`.
#[cfg(test)]
static FRONT_TEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether window `h` is the one in front (the owner's: a new tab there needs it).
fn in_front(h: isize) -> bool {
    #[cfg(test)]
    if FRONT_TEST.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    win::foreground() == h
}

/// `open` in clippy's own Chromium browser `c` with no address bar found: the same program
/// started again on the same profile folder with the address. Chromium hands that to the copy
/// running (one profile, one process), which opens it in a new tab of its window.
fn hand_to_running(ctx: &mut Ctx, c: &crate::browser::Choice, url: &str) -> Result<(), String> {
    if c.kind.family != private::Family::Chromium {
        return Err(NO_ADDRESS_BAR.into());
    }
    let folder = profile_of_key(&c.key);
    let line = private::agent_browser_line(
        &format!("\"{}\" {url}", c.path.display()),
        &|_| folder.clone(),
        0,
    )
    .ok_or(NO_ADDRESS_BAR)?;
    // the process ends at once (its address handed over): the window that shows it is the one
    // already there
    let _ = crate::tools::run::launch_web(ctx, &with_test_switch(line), 2000);
    Ok(())
}

/// What `open` answers when the address bar would not take the focus.
const ADDRESS_BAR_FOCUS: &str = "the browser's address bar would not take the focus, so Enter was not pressed (it would have gone to the page). web action=open again; if it keeps failing, web action=close, then open";

/// Wait for the window's page: its address has changed from `was` (when given), it no longer
/// says it is loading, and its address and title were the same three looks running. The page
/// as it is when `max` runs out is returned all the same (a page that never stops loading).
fn settle(u: &Uia, h: HWND, was: Option<&str>, max: Duration) -> Result<uia::Node, String> {
    settle_with(u, h, was, max, None)
}

/// How long a step's page may keep its address before it is taken as the page to read.
const ADDRESS_WAIT: Duration = Duration::from_millis(2500);
/// How soon after a press its page is first looked at for a change in place.
const IN_PLACE_LOOK: Duration = Duration::from_millis(250);

/// Whether the page after a step is the one to read (pure): its address moved, the press
/// changed it in place (a button that filters, opens a menu, adds to a cart: no address
/// changes), or [`ADDRESS_WAIT`] went by. As built only the address or the wait counted: every
/// press that changed the page in place waited the whole 2.5 s.
fn page_moved(address_moved: bool, changed_in_place: bool, waited: Duration) -> bool {
    address_moved || changed_in_place || waited > ADDRESS_WAIT
}

/// [`settle`], with `in_place`: whether the page changed in place since before the step (asked
/// only while its address has not moved, from [`IN_PLACE_LOOK`] on, until it says yes).
fn settle_with(
    u: &Uia,
    h: HWND,
    was: Option<&str>,
    max: Duration,
    mut in_place: Option<&mut dyn FnMut(&uia::Node) -> bool>,
) -> Result<uia::Node, String> {
    let start = Instant::now();
    let mut changed = false;
    let mut last: Option<uia::Node> = None;
    let mut sig: Option<(String, String)> = None;
    let mut same = 0;
    let gecko = win::class_of(h) == "MozillaWindowClass";
    loop {
        let root = u.window(h)?;
        if let Some(doc) = u.page_doc(&root, win::page_rect(h)) {
            let url = doc.value.clone().unwrap_or_default();
            let address_moved = was.is_none_or(|w| w != url);
            if !address_moved
                && !changed
                && start.elapsed() >= IN_PLACE_LOOK
                && let Some(f) = in_place.as_mut()
            {
                changed = f(&doc);
            }
            let moved = page_moved(address_moved, changed, start.elapsed());
            let blank = url.is_empty() || url == "about:blank";
            let ready = moved
                && (!blank || start.elapsed() > Duration::from_secs(4))
                && !u.busy(&doc.el)
                && !(gecko && u.gecko_loading(&root));
            let now = (url, doc.name.clone());
            if ready && sig.as_ref() == Some(&now) {
                same += 1;
            } else {
                same = 0;
            }
            sig = Some(now);
            last = Some(doc);
            if same >= 2 {
                break;
            }
        }
        // a cancelled request stops waiting (MCP notifications/cancelled)
        if start.elapsed() >= max || crate::wait::cancelled() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    last.ok_or_else(|| "the browser shows no page yet (web action=read in a moment)".into())
}

fn item_of(n: &PageNode, page: Rect) -> Item {
    let node = &n.node;
    let kind = reader::kind_of(uia::type_name(node.ctype), &n.role);
    let leaf = !matches!(
        kind,
        Kind::Block | Kind::Nav | Kind::Dialog | Kind::ListItem | Kind::Row
    );
    Item {
        depth: n.depth,
        kind,
        name: reader::tidy(&node.name),
        value: node.value.as_deref().map(reader::tidy).unwrap_or_default(),
        level: n.level,
        on: node.toggle.map(|t| t == 1),
        expanded: node.expand.and_then(|e| match e {
            0 => Some(false),
            1 | 2 => Some(true),
            _ => None,
        }),
        selected: node.selected == Some(true),
        password: node.password,
        disabled: !node.enabled,
        acts: node.interactive(),
        hidden: leaf && reader::visually_hidden(node.rect, page),
        rect: node.rect,
    }
}

fn max_wait(a: &Value) -> Duration {
    Duration::from_millis(arg_i64(a, "wait_ms").unwrap_or(12_000).clamp(1000, 60_000) as u64)
}

/// How long a small page is looked at while it may still be filling itself in, how long it
/// must stay the same to be taken as done, and how often it is looked at.
const SMALL_PAGE_WAIT: Duration = Duration::from_millis(2100);
const SMALL_PAGE_STILL: Duration = Duration::from_millis(1400);
const SMALL_PAGE_LOOK: Duration = Duration::from_millis(350);

/// Whether a read has seen enough of the page (pure): a part of it was asked for, it is big
/// (40 elements or more), it has looked the same for `still`, or `waited` has run out.
fn page_done(part: bool, nodes: usize, still: Duration, waited: Duration) -> bool {
    part || nodes >= 40 || still >= SMALL_PAGE_STILL || waited >= SMALL_PAGE_WAIT
}

/// How long a page just gone to may keep its content back ([`unfilled`]).
const UNFILLED_WAIT: Duration = Duration::from_millis(5000);

/// Whether a page has its frame and not yet what it is about (pure): its main part holds next to
/// nothing, or something on it says it is loading. (LinkedIn's profile sections: 200 elements of
/// menus at once, the section itself seconds later.)
fn unfilled(nodes: &[(usize, &str, &str)]) -> bool {
    let loading = nodes.iter().any(|(_, role, name)| {
        let name = name.trim();
        *role == "progressbar"
            || (name.chars().count() < 24 && name.to_ascii_lowercase().starts_with("loading"))
    });
    let main = nodes.iter().position(|n| n.1 == "main");
    loading
        || main.is_some_and(|at| {
            nodes[at + 1..]
                .iter()
                .take_while(|n| n.0 > nodes[at].0)
                .filter(|n| !n.2.trim().is_empty())
                .count()
                < 8
        })
}

/// What [`unfilled`] looks at.
fn outline(nodes: &[PageNode]) -> Vec<(usize, &str, &str)> {
    nodes
        .iter()
        .map(|n| (n.depth, n.role.as_str(), n.node.name.as_str()))
        .collect()
}

/// What a page walk found, as one number: the same page looks the same (pure).
fn page_sig(nodes: &[PageNode]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    nodes.len().hash(&mut h);
    for n in nodes {
        (n.depth, n.node.ctype, &n.node.name, &n.node.value).hash(&mut h);
    }
    h.finish()
}

/// The page the window shows, read: a head (title, address, tabs, what kind of wall it is),
/// then the lines asked for with their refs.
fn read(ctx: &mut Ctx, w: &Win, a: &Value, doc: Option<uia::Node>, lead: &str) -> R {
    let p = private::scan();
    let from_arg = arg_i64(a, "from").map(|n| n.max(1) as usize);
    let max_chars = arg_i64(a, "max_chars").unwrap_or(6000).clamp(500, 60_000) as usize;
    let find = arg_str(a, "find").map(str::to_lowercase);
    let mut opts = Opts {
        all: arg_bool(a, "all").unwrap_or(false),
        urls: arg_bool(a, "urls").unwrap_or(false),
        images: false,
        named_items: win::class_of(w.h()) == "MozillaWindowClass",
    };
    let part = match arg_str(a, "root") {
        Some(r) => {
            let e = ctx
                .refs
                .get(r)
                .cloned()
                .ok_or_else(|| format!("unknown ref {r} (refs come from a read)"))?;
            if e.hwnd != w.hwnd {
                return Err(format!("{r} is not in this browser window"));
            }
            opts.all = true;
            Some(ctx.uia()?.resolve(&e)?)
        }
        None => None,
    };
    let carried = ctx.web.still;
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    // a page just gone to (or changed by a press) may still be filling itself in
    let fresh = doc.is_some() && part.is_none();
    let mut doc = match doc {
        Some(d) => d,
        None => u
            .page_doc(&root, win::page_rect(w.h()))
            .ok_or("the browser shows no page yet (web action=read in a moment)")?,
    };
    // the owner's browser's own pages (settings, saved passwords) are not read
    if p.own_page.contains(&w.pid) {
        return Err(p.refusal(w.pid));
    }
    if p.granted.contains(&w.pid) && doc.value.as_deref().is_some_and(crate::gate::browser_page) {
        return Err(crate::gate::BROWSER_PAGE.into());
    }
    // a page that fills itself in after it loads (a marketplace's listings) is looked at again
    // while it is small (under 40 elements), until it has looked the same for
    // [`SMALL_PAGE_STILL`] or [`SMALL_PAGE_WAIT`] has gone. As built it was 2.1 s on every
    // small page, then 700 ms the same: a page whose items came 1.6 s after it loaded read as
    // its empty frame (measured on Edge and Chrome; 1.4 s reads it). A page that sends the
    // browser on while it is read (a signed-out mail page to its maker's site) is gone: the
    // page it went to is taken and read, three times too
    let mut walked;
    let first = Instant::now();
    let (mut seen, mut still_since) = carried_still(carried, w.hwnd, part.is_some(), first);
    let mut gone = 0;
    loop {
        match u.page(part.as_ref().unwrap_or(&doc.el), &p) {
            Ok(got) => {
                let now = page_sig(&got.0);
                if seen != Some(now) {
                    still_since = Instant::now();
                }
                seen = Some(now);
                let enough =
                    page_done(
                        part.is_some(),
                        got.0.len(),
                        still_since.elapsed(),
                        first.elapsed(),
                    ) && !(fresh && first.elapsed() < UNFILLED_WAIT && unfilled(&outline(&got.0)));
                walked = got;
                if enough {
                    break;
                }
            }
            Err(e) if part.is_none() && gone < 3 && e.contains("element is gone") => {
                gone += 1;
                if let Some(d) = u.page_doc(&root, win::page_rect(w.h())) {
                    doc = d;
                }
            }
            Err(e) => return Err(e),
        }
        std::thread::sleep(SMALL_PAGE_LOOK);
    }
    let (nodes, cut) = walked;
    let tabs = u.browser_tabs(&root, doc.rect.t).len();
    let items: Vec<Item> = nodes.iter().map(|n| item_of(n, doc.rect)).collect();
    let lines = reader::render(&items, opts);
    let total = lines.len();
    let url = doc.value.clone().unwrap_or_default();
    let (picked, from): (Vec<(usize, &String)>, usize) = match &find {
        Some(f) => (
            lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.to_lowercase().contains(f.as_str()))
                .collect(),
            1,
        ),
        None => {
            let from = from_arg.unwrap_or(1).min(total.max(1));
            (lines.iter().enumerate().skip(from - 1).collect(), from)
        }
    };
    let mut body = String::new();
    let mut last = from.saturating_sub(1);
    let mut left = 0;
    for (n, (i, l)) in picked.iter().enumerate() {
        if !body.is_empty() && body.len() + l.len() > max_chars {
            left = picked.len() - n;
            break;
        }
        let line = reader::with_refs(l, |idx| ctx.refs.add(w.hwnd, &nodes[idx].node));
        body.push_str(&line);
        body.push('\n');
        last = i + 1;
    }
    let mut head = String::new();
    if !lead.is_empty() {
        head.push_str(lead);
        head.push('\n');
    }
    head.push_str(&format!(
        "{}\n{}\n",
        clip(&reader::tidy(&doc.name), 160),
        clip(&reader::clean_url(&url), 300)
    ));
    if tabs > 1 {
        head.push_str(&format!("{tabs} tabs open (web action=tabs)\n"));
    }
    let plain: String = lines
        .iter()
        .take(60)
        .map(|l| reader::with_refs(l, |_| String::new()))
        .collect::<Vec<_>>()
        .join("\n");
    let stop = reader::human_check(&plain).or_else(|| {
        (reader::sign_in_url(&url) || reader::sign_in_form(&plain)).then_some("a sign-in wall")
    });
    match stop {
        // the owner's own browser (lent): a sign-in or a check there is theirs, at their screen
        Some(what) if p.granted.contains(&w.pid) => head.push_str(&format!(
            "NOTE: this looks like {what}. It is the owner's own browser: ask them to do it there themselves. Never type their password or solve a check\n"
        )),
        // a site's own Close on its sign-in box is a visitor's button: Marketplace lists
        // without an account behind it
        Some(what) if what.contains("sign-in") => head.push_str(
            "NOTE: this looks like a sign-in step: clippy's browser is not signed in to this site (a sign-in in the owner's own browser doesn't reach it). It is the owner's to do, once: web action=owner url=<the page you want> puts it on their screen, web action=signed_in tells when it is done. Never type their password. (A sign-in box with its own Close button may leave the page readable without an account.)\n",
        ),
        Some(what) => head.push_str(&format!(
            "NOTE: this looks like {what}. It is the owner's to pass, on their own screen: web action=owner, then web action=signed_in tells when it is done. Never solve a check for them\n"
        )),
        None => {}
    }
    if cut {
        head.push_str(&format!(
            "(a very large page: its first {} elements)\n",
            uia::PAGE_MAX
        ));
    }
    match &find {
        Some(f) if picked.is_empty() => {
            head.push_str(&format!("no line has {f:?} ({total} lines on the page)\n"));
        }
        Some(_) => head.push_str(&format!(
            "{} of {total} lines match{}\n",
            picked.len(),
            if left > 0 {
                format!(" ({left} more: raise max_chars)")
            } else {
                String::new()
            }
        )),
        None if total == 0 => {
            head.push_str("(nothing on the page yet: web action=read in a moment)\n")
        }
        None if left > 0 => head.push_str(&format!(
            "lines {from}-{last} of {total} (more: web action=read from={})\n",
            last + 1
        )),
        None => head.push_str(&format!("lines {from}-{last} of {total} (the end)\n")),
    }
    let still = match (part.is_none(), seen) {
        (true, Some(sig)) => Some((w.hwnd, sig, still_since)),
        _ => ctx.web.still,
    };
    if find.is_none() {
        ctx.web = Memo {
            url,
            next: last + 1,
            still,
        };
    } else {
        ctx.web.still = still;
    }
    Ok(Res::text(format!("{head}\n{}", body.trim_end())))
}

/// Which browser a `web` call works on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    /// clippy's own, on this agent's hidden desktop.
    Own,
    /// A window (its handle) of the owner's own browser, lent by their yes (grant.rs), on
    /// their screen.
    Lent(isize),
}

/// What `web window=` answers for a window that is no browser the owner lent.
const NOT_LENT: &str = "web window= works on the owner's own browser while they lend it (window action=ask_owner window=<its handle> desktop=real first); any other page is web without window, in clippy's own browser";

/// What `close` and `close_tab` answer on the owner's browser.
use crate::grant::THEIRS;

/// What [`shows_own_page`] read of each window lately: (handle, title, when, at its own page).
static SEEN: std::sync::Mutex<Vec<(isize, String, Instant, bool)>> =
    std::sync::Mutex::new(Vec::new());

/// Forget what was read of the lent browser's windows: a key, a press or a page change may
/// have taken one to another page without changing its title yet (`tools::call` after input,
/// act and web).
pub fn forget_own_pages() {
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The windows of the owner's lent browser (`lent`: its processes) at one of its own pages,
/// with their titles, for the private scan (`private::wall_own_pages`). Looked for on every
/// desktop of the session, each from a thread on it (a window answers little to a thread
/// elsewhere): the owner's own ("Default", where a lent browser is) for a call on a hidden
/// desktop too. The owner's desktop that can't be looked at is a window that can't be told
/// (handle 0).
pub fn lent_own_page_windows(lent: &std::collections::HashSet<u32>) -> Vec<(isize, String)> {
    let look = || {
        private::own_page_windows(&win::browser_windows_here(), lent, &shows_own_page, &|h| {
            win::text_of(HWND(h as *mut _))
        })
    };
    let here = crate::desktop::thread_desktop().unwrap_or_default();
    let mut at = look();
    let mut desks = crate::desktop::existing();
    if !desks.iter().any(|d| d.eq_ignore_ascii_case("Default")) {
        desks.push("Default".into());
    }
    for d in desks.iter().filter(|d| !d.eq_ignore_ascii_case(&here)) {
        match crate::desktop::on_desktop(d, look) {
            Some(more) => at.extend(more),
            None if d.eq_ignore_ascii_case("Default") => at.push((0, String::new())),
            None => {}
        }
    }
    at
}

/// Whether the lent browser's window `h` shows one of the browser's own pages now
/// (`gate::lent_window_walls`): its page and address bar read through UI Automation without
/// bringing the window forward, remembered for a second while its title stays the same (a call
/// scans several times). A window with a page area whose address can't be read counts as at
/// its own page; so does a hung one, asked nothing (every UI Automation question to it would
/// wait seconds, on every scan).
pub fn shows_own_page(h: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow;
    thread_local! {
        static UIA: std::cell::RefCell<Option<Uia>> = const { std::cell::RefCell::new(None) };
    }
    let hw = HWND(h as *mut _);
    // SAFETY: a pure query on a window handle (a stale one answers false).
    if unsafe { IsHungAppWindow(hw) }.as_bool() {
        return true;
    }
    let title = win::text_of(hw);
    let fresh = |(x, t, at, _): &&(isize, String, Instant, bool)| {
        *x == h && *t == title && at.elapsed() < Duration::from_secs(1)
    };
    if let Some(b) = SEEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(fresh)
        .map(|s| s.3)
    {
        return b;
    }
    // a Chromium window's page shows in a render child; every Firefox window is drawn whole
    let page_area = win::page_rect(hw).is_some() || win::class_of(hw) == "MozillaWindowClass";
    let own = UIA
        .with(|cell| {
            let mut c = cell.borrow_mut();
            if c.is_none() {
                *c = Uia::new().ok();
            }
            let u = c.as_ref()?;
            // SAFETY: a UIA call bounded by the timeouts set in `Uia::new`.
            let el = unsafe { u.a.ElementFromHandle(hw) }.ok()?;
            Some(crate::gate::lent_window_walls(
                &u.shown_addresses(&el, hw),
                page_area,
            ))
        })
        .unwrap_or(page_area);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    seen.retain(|(x, _, at, _)| *x != h && at.elapsed() < Duration::from_secs(5));
    seen.push((h, title, Instant::now(), own));
    own
}

/// The browser a call names: `window=` (the owner's own, lent: only with desktop=real, in an
/// MCP session), else clippy's own on the hidden desktop. `open` takes a lent browser at one
/// of its own pages (a new tab of it gets the web page; nothing of that tab is read).
fn site_of(ctx: &Ctx, a: &Value, open: bool) -> Result<Site, String> {
    let Some(want) = a.get("window") else {
        if ctx.desk.is_none() {
            return Err("web works on the hidden desktop only (no desktop argument); web window=<handle> desktop=real is the owner's own browser, once they lend it".into());
        }
        return Ok(Site::Own);
    };
    // a page of this agent's own, named by its handle: the one it works in from now on
    let h = want.as_str().and_then(win::parse_hwnd);
    if let Some(h) = h.filter(|h| crate::share::here() && my_windows().contains(h))
        && !private::scan()
            .granted
            .contains(&win::pid_of(HWND(h as *mut _)))
        && !private::scan().has(win::pid_of(HWND(h as *mut _)))
    {
        bring(h);
        return Ok(Site::Own);
    }
    if h.is_some_and(|h| crate::share::foreign(HWND(h as *mut _))) {
        return Err(crate::share::THEIRS.into());
    }
    // (this crate's tests lend a test browser of their own on a private desktop: never one on
    // the owner's screen)
    if (ctx.desk.is_some() && !cfg!(test)) || crate::desktop::ghost() || ctx.ai_session {
        return Err("web window=<handle> is the owner's own browser, on their screen: add desktop=real (after window action=ask_owner)".into());
    }
    let p = if open {
        private::scan().own_pages_lent()
    } else {
        private::scan()
    };
    // a private window answers with the private refusal (and the way to ask for it)
    let w = win::resolve(want, &p)?;
    if crate::tools::run::devtools_window(w.h()) {
        return Err(crate::gate::DEVTOOLS.into());
    }
    if p.granted.contains(&w.pid) {
        Ok(Site::Lent(w.hwnd))
    } else {
        Err(NOT_LENT.into())
    }
}

/// The window of `site` now: clippy's on this desktop, or the lent window while the owner's
/// grant holds (looked at again at every step: a grant that has run out ends the work there).
fn window_of(site: Site, p: &private::Private) -> Result<Win, String> {
    let w = window_of_site(site, p)?;
    // a browser's developer tools run what is typed there in the page, signed in
    if crate::tools::run::devtools_window(w.h()) {
        return Err(crate::gate::DEVTOOLS.into());
    }
    Ok(w)
}

fn window_of_site(site: Site, p: &private::Private) -> Result<Win, String> {
    match site {
        Site::Own => window_here(p),
        Site::Lent(h) => {
            let w = win::resolve(&json!(crate::util::hwnd_hex(h)), p)?;
            if p.granted.contains(&w.pid) {
                Ok(w)
            } else {
                Err(NOT_LENT.into())
            }
        }
    }
}

/// The window this agent works in (the front one of its own), or why there is none.
fn window_here(p: &private::Private) -> Result<Win, String> {
    let mine = my_windows();
    let list = win::list(true, p);
    if let Some(w) = mine
        .iter()
        .find_map(|h| list.iter().find(|w| w.hwnd == *h && !w.private))
    {
        return Ok(w.clone());
    }
    match crate::signin::my_ticket(None).filter(|t| t.state == "waiting") {
        Some(t) => Err(format!(
            "no page of yours is open: {} is on the owner's screen for their sign-in. web action=signed_in waits until they are done; then web action=open url=... carries on hidden",
            t.site()
        )),
        None => Err("clippy's browser has no page of yours open: web action=open url=...".into()),
    }
}

fn current_url(u: &Uia, w: &Win) -> Option<String> {
    let root = u.window(w.h()).ok()?;
    u.page_doc(&root, win::page_rect(w.h()))?.value
}

/// The address the window `h` shows, read with a client of its own (a picture's caller has none).
pub(crate) fn address_of(h: HWND) -> Option<String> {
    let u = Uia::new().ok()?;
    let root = u.window(h).ok()?;
    u.page_doc(&root, win::page_rect(h))?.value
}

/// The browser a call names (`browser=`: a name, never a path), None when it names none.
fn asked_browser(a: &Value) -> Result<Option<crate::browser::Choice>, String> {
    match arg_str(a, "browser") {
        Some(b) => crate::browser::asked(b),
        None => Ok(None),
    }
}

/// Start clippy's browser `c` on this (the shared) desktop at `url`.
fn start(ctx: &mut Ctx, c: &crate::browser::Choice, url: &str) -> Result<(), String> {
    let folder = profile_of_key(&c.key);
    let program = format!("\"{}\" {url}", c.path.display());
    let line = match c.kind.family {
        private::Family::Chromium => {
            if !runs_on(&folder) {
                // (best effort: a profile that can't be prepared still starts, with its bubbles)
                let _ = crate::browser::prepare_chromium(std::path::Path::new(&folder));
            }
            private::agent_browser_line(
                &program,
                &|_| folder.clone(),
                devtools_port(crate::desktop::devtools_enabled()),
            )
        }
        private::Family::Gecko => {
            crate::browser::prepare_gecko(std::path::Path::new(&folder))?;
            private::gecko_browser_line(&program, &|_| folder.clone())
        }
    }
    .ok_or("the browser's command line could not be made")?;
    // (kept when this server ends: other agents may be in it by then; `leave` closes this one's)
    crate::tools::run::launch_web(ctx, &with_test_switch(line), 20_000)?;
    Ok(())
}

/// A window of this agent's own in the browser `c` that runs already, at `url`: the same program
/// started again on the same profile hands the address over to it.
fn new_window(c: &crate::browser::Choice, url: &str) -> Result<isize, String> {
    if c.kind.family != private::Family::Chromium {
        return Err(format!(
            "{} serves one agent at a time, and another has it: web action=open url=... browser=edge (or chrome) is shared by all",
            c.label()
        ));
    }
    let folder = profile_of_key(&c.key);
    let line = private::agent_browser_line(
        &format!("\"{}\" --new-window {url}", c.path.display()),
        &|_| folder.clone(),
        0,
    )
    .ok_or("the browser's command line could not be made")?;
    if let Some(why) = private::launch_refusal_in(&line, None) {
        return Err(format!("not started: {why}"));
    }
    let _turn = crate::share::hold()?;
    let before: Vec<isize> = shared_windows().iter().map(|w| w.0).collect();
    let here = crate::desktop::thread_desktop().ok_or("the desktop has no name")?;
    crate::desktop::Desk::create(&here)?.launch(&line, None)?;
    let got = crate::wait::until(
        Duration::from_secs(15),
        Duration::from_millis(40),
        Some(Duration::from_millis(80)),
        || {
            shared_windows()
                .into_iter()
                .find(|w| {
                    !before.contains(&w.0) && w.2.eq_ignore_ascii_case(&c.key) && whose(w).is_none()
                })
                .map(|w| w.0)
        },
    )
    .ok_or("the browser opened no window for this agent: try again")?;
    crate::share::claim(HWND(got as *mut _));
    Ok(got)
}

fn open(ctx: &mut Ctx, a: &Value) -> R {
    let url = target(arg_str(a, "url").ok_or("give url")?)?;
    let want = asked_browser(a)?;
    let mine = my_pages();
    // the one asked for, else the one this agent is in, else the owner's setting
    let mut c = match (want, mine.first()) {
        (Some(c), _) => c,
        (None, Some((_, pid, key))) => {
            crate::browser::running(*pid, base_key(key)).map_or_else(crate::browser::chosen, Ok)?
        }
        (None, None) => crate::browser::chosen()?,
    };
    c.key = key_for(&c.key, &url);
    let there = |h: isize| {
        win::list(true, &private::scan())
            .into_iter()
            .find(|w| w.hwnd == h)
            .ok_or("the browser's window closed: web action=open again")
    };
    let mut fresh = true;
    let (w, was) = if let Some((h, ..)) = mine.iter().find(|w| w.2.eq_ignore_ascii_case(&c.key)) {
        bring(*h);
        let w = there(*h)?;
        let u = ctx.uia()?;
        let was = current_url(u, &w);
        match go(u, &w, &url) {
            Err(e) if e == NO_ADDRESS_BAR => hand_to_running(ctx, &c, &url)?,
            done => done?,
        }
        fresh = false;
        (w, was)
    } else {
        let h = match where_is(&c.key) {
            (At::Elsewhere, _) => return Err(ELSEWHERE.into()),
            (At::Here, _) => new_window(&c, &url)?,
            (at, pids) => {
                if at == At::Owner {
                    // a window that still asks for the sign-in is not taken from under the owner
                    if let Some(t) = crate::signin::ticket(Some(&crate::signin::site_base(&url)))
                        .filter(crate::signin::Ticket::unfinished)
                    {
                        return Err(not_done(&t));
                    }
                    end_browser_in(&pids, &private::scan(), crate::signin::CLOSE_WAIT);
                }
                // (two agents that open it at once: one starts it, the other gets a window)
                let _turn = crate::share::hold()?;
                if where_is(&c.key).0 == At::Here {
                    new_window(&c, &url)?
                } else {
                    start(ctx, &c, &url)?;
                    let new = shared_windows()
                        .into_iter()
                        .filter(|w| w.2.eq_ignore_ascii_case(&c.key) && whose(w).is_none())
                        .map(|w| w.0)
                        .collect::<Vec<_>>();
                    for h in &new {
                        crate::share::claim(HWND(*h as *mut _));
                    }
                    *new.first()
                        .ok_or("the browser started and showed no window")?
                }
            }
        };
        crate::share::ensure_keeper();
        bring(h);
        (there(h)?, None)
    };
    let u = ctx.uia()?;
    let doc = if fresh {
        // a browser's first start on a new profile may leave its first tab empty (Chrome for
        // Testing: "Untitled", the address in its bar, never loaded): the address goes once more
        // through the address bar
        match settle(u, w.h(), None, max_wait(a).min(Duration::from_secs(6))) {
            Err(_) => {
                go(u, &w, &url)?;
                settle(u, w.h(), None, max_wait(a))?
            }
            done => done?,
        }
    } else {
        settle(u, w.h(), was.as_deref(), max_wait(a))?
    };
    read_settled(ctx, &w, a, doc, "")
}

/// Why a tab of the owner's lent browser at `url` is neither read nor used: it shows one of
/// the browser's own pages (`gate::browser_page`). Clippy's own browser may go to them.
fn lent_page_refusal(site: Site, url: Option<&str>) -> Result<(), String> {
    if matches!(site, Site::Lent(_)) && url.is_some_and(crate::gate::browser_page) {
        return Err(crate::gate::BROWSER_PAGE.into());
    }
    Ok(())
}

/// [`read`] of a page that has settled; a page that sent the browser on while it was read (a
/// signed-out mail page to its maker's site) is read again once the next one settles, twice at
/// most.
fn read_settled(ctx: &mut Ctx, w: &Win, a: &Value, doc: uia::Node, lead: &str) -> R {
    let mut doc = Some(doc);
    for again in 0..3 {
        match read(ctx, w, a, doc.take(), lead) {
            Err(e) if again < 2 && e.contains("element is gone") => {
                let d = settle(ctx.uia()?, w.h(), None, Duration::from_secs(4))?;
                doc = Some(d);
            }
            done => return done,
        }
    }
    unreachable!("the last try returns")
}

/// Do `step` in the window, wait for the page that follows, read it. `in_place`: the step may
/// change the page where it is (a press of a control that is no link): the page is walked just
/// before it, and a change to it ends the wait for a new address.
fn then_read(
    ctx: &mut Ctx,
    a: &Value,
    site: Site,
    lead: &str,
    in_place: bool,
    step: impl FnOnce(&mut Ctx, &Win) -> Result<(), String>,
) -> R {
    let p = private::scan();
    let w = window_of(site, &p)?;
    let was = current_url(ctx.uia()?, &w);
    lent_page_refusal(site, was.as_deref())?;
    let before = if in_place {
        let u = ctx.uia()?;
        u.window(w.h())
            .ok()
            .and_then(|root| u.page_doc(&root, win::page_rect(w.h())))
            .and_then(|doc| u.page(&doc.el, &p).ok())
            .map(|(nodes, _)| (w.hwnd, page_sig(&nodes)))
    } else {
        None
    };
    // (a press may open a window: it is this agent's)
    claiming(Duration::from_millis(350), || step(ctx, &w))??;
    forget_own_pages();
    // a press may open a new tab or page: the window in front of the browser's is the one read.
    // The owner's window is read only while it is still lent
    let w = match site {
        Site::Own => window_here(&private::scan()).unwrap_or(w),
        Site::Lent(_) => window_of(site, &private::scan())?,
    };
    let u = ctx.uia()?;
    // a press that changes the page in place (a filter, a menu) changes no address: a change of
    // the page itself ends the wait for one
    let mut look = |doc: &uia::Node| {
        u.page(&doc.el, &p)
            .is_ok_and(|(nodes, _)| Some((w.hwnd, page_sig(&nodes))) != before)
    };
    let doc = settle_with(
        u,
        w.h(),
        was.as_deref(),
        max_wait(a).min(Duration::from_secs(6)),
        before
            .is_some()
            .then_some(&mut look as &mut dyn FnMut(&uia::Node) -> bool),
    )?;
    read_settled(ctx, &w, a, doc, lead)
}

fn more(ctx: &mut Ctx, a: &Value, site: Site) -> R {
    let p = private::scan();
    let w = window_of(site, &p)?;
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let doc = u
        .page_doc(&root, win::page_rect(w.h()))
        .ok_or("the browser shows no page")?;
    lent_page_refusal(site, doc.value.as_deref())?;
    let before = u.page(&doc.el, &p)?.0.len();
    u.scroll_to_end(&doc.el)?;
    // the next part arrives when it arrives: up to 5 s for the page to grow
    let until = Instant::now() + Duration::from_secs(5);
    let mut grown = false;
    while Instant::now() < until && !crate::wait::cancelled() {
        std::thread::sleep(Duration::from_millis(600));
        if u.page(&doc.el, &p)?.0.len() > before + 5 {
            grown = true;
            std::thread::sleep(Duration::from_millis(500));
            break;
        }
    }
    let url = doc.value.clone().unwrap_or_default();
    let mut a2 = a.clone();
    if arg_i64(a, "from").is_none() && ctx.web.url == url && ctx.web.next > 1 {
        a2["from"] = json!(ctx.web.next);
    }
    let lead = if grown {
        "Scrolled to the end: more loaded"
    } else {
        "Scrolled to the end: nothing more loaded (the end of the list, or it loads on a button: look for one)"
    };
    read(ctx, &w, &a2, None, lead)
}

fn tabs(ctx: &mut Ctx, a: &Value, action: &str, site: Site) -> R {
    if action == "close_tab" && site != Site::Own {
        return Err(THEIRS.into());
    }
    let p = private::scan();
    let w = window_of(site, &p)?;
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let top = u
        .page_doc(&root, win::page_rect(w.h()))
        .map(|d| d.rect.t)
        .unwrap_or(i32::MAX - 8);
    let list = u.browser_tabs(&root, top);
    if list.is_empty() {
        return Err("the browser's tabs weren't found".into());
    }
    let shown = list.iter().position(|t| t.selected == Some(true));
    match action {
        "tabs" => {
            let mut out = format!("{} tab(s):\n", list.len());
            for (i, t) in list.iter().enumerate() {
                // Edge adds each tab's memory to its name
                let name = reader::tidy(&t.name);
                let name = name.split(" - Memory usage - ").next().unwrap_or("");
                out.push_str(&format!(
                    "{}. {}{}\n",
                    i + 1,
                    clip(name, 120),
                    if Some(i) == shown { "  (showing)" } else { "" }
                ));
            }
            Ok(Res::text(out.trim_end()))
        }
        "tab" => {
            let want = a
                .get("to")
                .ok_or("give to (a tab's number or words from its title)")?;
            let i = match want {
                Value::Number(n) => n
                    .as_u64()
                    .map(|n| n as usize)
                    .filter(|n| (1..=list.len()).contains(n))
                    .map(|n| n - 1),
                Value::String(s) => match s.trim().parse::<usize>() {
                    Ok(n) if (1..=list.len()).contains(&n) => Some(n - 1),
                    Ok(_) => None,
                    Err(_) => {
                        let s = s.to_lowercase();
                        list.iter().position(|t| t.name.to_lowercase().contains(&s))
                    }
                },
                _ => None,
            }
            .ok_or_else(|| format!("no such tab (there are {}: web action=tabs)", list.len()))?;
            u.act(&list[i].el, "select", &json!({}))?;
            std::thread::sleep(Duration::from_millis(300));
            let doc = settle(u, w.h(), None, Duration::from_secs(4))?;
            read(ctx, &w, a, Some(doc), "")
        }
        _ => {
            let i = shown.ok_or("no tab is showing")?;
            if list.len() == 1 {
                return Err("it is the only tab: web action=close ends the browser".into());
            }
            let x = u
                .first_button(&list[i].el)
                .ok_or("that tab's close button wasn't found")?;
            u.act(&x, "click", &json!({}))?;
            std::thread::sleep(Duration::from_millis(400));
            let doc = settle(u, w.h(), None, Duration::from_secs(4))?;
            read(ctx, &w, a, Some(doc), "Closed the tab")
        }
    }
}

/// Put the browser on the owner's own screen, at a page, for what only they may do there.
fn owner(ctx: &mut Ctx, a: &Value) -> R {
    let p = private::scan();
    let mine = my_pages();
    let url = match arg_str(a, "url") {
        Some(u) => target(u)?,
        None => match window_here(&p) {
            Ok(w) => current_url(ctx.uia()?, &w)
                .filter(|u| u.starts_with("http"))
                .ok_or("give url (the page they should see)")?,
            Err(_) => return Err("give url (the page they should see)".into()),
        },
    };
    // (a test's owner is a desktop of its own: the PC's state is nothing to it)
    let real = owner_desk() == "Default";
    if real && win::session_locked() {
        return Err(
            "the PC is locked: the owner isn't at it. Ask them first, then try again".into(),
        );
    }
    if real && win::attention() == "fullscreen game" {
        return Err("the owner is in a fullscreen game: nothing is put on their screen. Ask them first, then try again".into());
    }
    // the one asked for, else the one this agent is in, else the owner's setting
    let mut c = match (asked_browser(a)?, mine.first()) {
        (Some(c), _) => c,
        (None, Some((_, pid, key))) => {
            crate::browser::running(*pid, base_key(key)).map_or_else(crate::browser::chosen, Ok)?
        }
        (None, None) => crate::browser::chosen()?,
    };
    // the site's own profile: the owner has it on their screen for as long as they like, and no
    // other agent's page is in the way
    c.key = site_key(&c.key, &url);
    let site = crate::signin::site_name(&url);
    match where_is(&c.key) {
        (At::Owner, pids) => {
            // it is brought up again: it may be behind their windows
            on_owner_desktop(|| {
                for w in windows_of(&pids, &private::scan()).iter().take(1) {
                    crate::signin::raise(w.h(), false);
                }
            });
            return Ok(Res::text(format!(
                "{site} is on the owner's screen already: brought up again. {}",
                wait_hint()
            )));
        }
        (At::Here, pids) => {
            let others = pids.iter().map(|(p, _)| others_in(Some(*p))).sum::<usize>();
            if others > 0 && !arg_bool(a, "everywhere").unwrap_or(false) {
                return Err(format!(
                    "{others} other agent(s) have {site} open with the owner's sign-in: web action=open url={url} gives you a page beside them. If the site really has signed the owner out, web action=owner url=... everywhere=true closes their pages and asks for the sign-in"
                ));
            }
            end_browser(&pids, &p);
        }
        (At::Elsewhere, pids) => {
            end_browser(&pids, &p);
        }
        (At::Nowhere, _) => {}
    }
    crate::signin::forget(&crate::signin::site_base(&url));
    let folder = profile_of_key(&c.key);
    if c.kind.family == private::Family::Gecko {
        crate::browser::prepare_gecko(std::path::Path::new(&folder))?;
    }
    let line = owner_line(c.kind.family, &c.path.display().to_string(), &url, &folder)
        .ok_or("the browser's command line could not be made")?;
    if let Some(why) = private::launch_refusal_in(&line, None) {
        return Err(format!("not started: {why}"));
    }
    let (pid, born) = launch_for_owner(&line)?;
    let t = crate::signin::Ticket::new(pid, born, &url);
    crate::signin::keep(&t)?;
    // the helper that frames the window, sees when it is done and closes it
    let watched = start_watch(&t.key());
    let mut said = format!(
        "On the OWNER's screen now: clippy's own window at {site}, on top of the others, in a teal frame that says \"Sign in to {site} for Clippy\". Tell them in one line: sign in THERE (their own browser is another one, and a sign-in in it doesn't count), with \"Keep me signed in\" ticked. It closes by itself once they are in, and the sign-in stays for every later task and every agent. (It is this site's own profile: a cart or form filled while signed out is not in it.) {} While it is on their screen you can't read or drive it",
        wait_hint()
    );
    if let Err(e) = watched {
        said = format!(
            "Clippy's browser is on the OWNER's screen at {url} ({e}: it has no frame and doesn't close by itself). Tell them to sign in in that window and close it. {}",
            wait_hint()
        );
    }
    Ok(Res::text(said))
}

/// The browser started on the owner's screen: its first process and when it was born.
fn launch_for_owner(line: &str) -> Result<(u32, u64), String> {
    if owner_desk() != "Default" {
        return crate::desktop::Desk::create(&owner_desk())?.launch(line, None);
    }
    crate::desktop::launch_on_owner(line)
}

/// The sign-in's helper process started ([`crate::signin::watch_main`]); a test's is a thread.
fn start_watch(site: &str) -> Result<(), String> {
    let d = owner_desk();
    #[cfg(test)]
    {
        let site = site.to_string();
        std::thread::spawn(move || crate::signin::watch(&d, &site));
        Ok(())
    }
    #[cfg(not(test))]
    crate::desktop::launch_quiet(&d, &format!("signin-watch {d} {site}"))
}

/// How an agent waits for the owner's sign-in.
fn wait_hint() -> String {
    let me = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| crate::ext::brand().program.into());
    format!(
        "Then web action=signed_in waits for it (100 s a call; call again while it says not yet). If your shell can run a command in the background and wake you when it ends, end your turn on this one instead: \"{me}\" web action=signed_in wait_ms=43200000"
    )
}

/// What `open` and `signed_in` answer while the window still asks the owner for something.
fn not_done(t: &crate::signin::Ticket) -> String {
    let what = match reader::Step::of_word(&t.step) {
        Some(reader::Step::Check) => "still shows the check that a person is there",
        Some(reader::Step::Code) => "still asks for the second step (a code, or an approval)",
        Some(reader::Step::SignIn | reader::Step::SignedOut) => "is not signed in yet",
        Some(reader::Step::In) | None => "is still open",
    };
    let what = if t.minimized {
        format!("{what}, and it is minimized: web action=owner brings it up again")
    } else {
        what.to_string()
    };
    let site = t.site();
    format!(
        "not yet: clippy's window for {site} on the owner's screen {what}. If they said they are signed in, they did it in their own browser, which is another one: ask them to sign in in the window with the teal frame, \"Sign in to {site} for Clippy\" (web action=owner brings it up again). web action=signed_in waits for it; web action=close gives up"
    )
}

/// `signed_in`: wait (`wait_ms`, 100 s unless said) until the owner's sign-in is done.
fn signed_in(a: &Value) -> R {
    let max = arg_i64(a, "wait_ms")
        .unwrap_or(100_000)
        .clamp(0, 24 * 3600 * 1000) as u64;
    let url = arg_str(a, "url").map(crate::signin::site_base);
    let first = crate::signin::my_ticket(url.as_deref()).ok_or(
        "no sign-in is under way: web action=owner url=<the page you want> puts one on the owner's screen",
    )?;
    let done = |t: &crate::signin::Ticket| t.state != "waiting";
    let t = if done(&first) {
        first
    } else {
        crate::wait::until(
            Duration::from_millis(max),
            Duration::from_millis(500),
            Some(Duration::from_millis(1000)),
            // (a ticket thrown away: the browser was taken back or closed)
            || match crate::signin::ticket(Some(&first.key())) {
                Some(t) if !done(&t) => None,
                Some(t) => Some(t),
                None => Some(crate::signin::Ticket {
                    state: "closed".into(),
                    ..first.clone()
                }),
            },
        )
        .unwrap_or_else(|| crate::signin::ticket(Some(&first.key())).unwrap_or(first))
    };
    let site = t.site();
    match t.state.as_str() {
        "signed-in" => Ok(Res::text(format!(
            "signed in: the owner is in at {site} in clippy's browser, and the window has closed. Carry on hidden: web action=open url={}. The sign-in stays",
            t.url
        ))),
        "closed" => Ok(Res::text(format!(
            "the window for {site} is closed, and clippy did not see it signed in. web action=open url={} shows whether it is; if not, ask the owner before you put it up again",
            t.url
        ))),
        _ => Err(not_done(&t)),
    }
}

/// The line that puts clippy's browser (`path`, on `folder`) on the owner's screen at `url`,
/// marked as theirs ([`private::HANDED_SWITCH`]). No DevTools port: nothing reads the page while
/// it is the owner's, and a port would let any program on the PC drive the browser they sign in
/// with. Firefox gets the mark AFTER the address: a switch it doesn't know may take the next
/// word as its value, and the owner would get a blank page.
fn owner_line(family: private::Family, path: &str, url: &str, folder: &str) -> Option<String> {
    let handed = private::HANDED_SWITCH;
    match family {
        private::Family::Chromium => private::agent_browser_line(
            // a window of its own with no tabs and no address bar (`--app`), unlike the owner's
            &format!("\"{path}\"{handed} --app={url}"),
            &|_| folder.to_string(),
            0,
        ),
        private::Family::Gecko => {
            private::gecko_browser_line(&format!("\"{path}\" {url}{handed}"), &|_| {
                folder.to_string()
            })
        }
    }
}

/// This agent's pages closed: how many there were. A browser nobody has a page in any more ends
/// (the pages' own "Leave this page?" is answered: nobody else would).
fn close_mine() -> usize {
    let mine = my_pages();
    for (h, ..) in &mine {
        let _ = win::act(HWND(*h as *mut _), "close", &json!({}));
    }
    let left = || {
        mine.iter()
            .filter(|w| win::is_window(HWND(w.0 as *mut _)) && win::visible(HWND(w.0 as *mut _)))
            .count()
    };
    let t0 = Instant::now();
    let mut asked = false;
    while left() > 0 && t0.elapsed() < Duration::from_secs(4) {
        std::thread::sleep(Duration::from_millis(60));
        if !asked && t0.elapsed() > Duration::from_millis(1500) {
            asked = true;
            if let Ok(_turn) = crate::share::hold() {
                for (h, ..) in &mine {
                    let _ = crate::hinput::press_combo(HWND(*h as *mut _), "enter");
                }
            }
        }
    }
    let mut pids: Vec<u32> = mine.iter().map(|w| w.1).collect();
    pids.sort_unstable();
    pids.dedup();
    for pid in pids {
        if others_in(Some(pid)) == 0 {
            end_process(pid);
        }
    }
    mine.len()
}

/// One of clippy's browsers ended: given a moment to go by itself first.
pub(crate) fn end_process(pid: u32) {
    let born = private::created(pid);
    if born != 0 {
        end_browser(&[(pid, born)], &private::scan());
    }
}

/// An MCP server's session is over: its agent's pages close.
pub(crate) fn leave() {
    if crate::share::here() {
        close_mine();
    }
}

fn close(a: &Value) -> R {
    let everywhere = arg_bool(a, "everywhere").unwrap_or(false);
    let others = others_in(None);
    if everywhere && others > 0 {
        return Err(format!(
            "{others} other agent(s) have pages open in clippy's browser: it is not ended under them. web action=close closes yours"
        ));
    }
    let mut done = close_mine() > 0;
    // a sign-in this agent asked for is given up
    for t in crate::signin::tickets() {
        if t.state == "waiting" && (t.agent == crate::share::me().agent || everywhere) {
            end_handed_now(t.pid, t.born);
            crate::signin::forget(&t.key());
            done = true;
        }
    }
    if everywhere {
        let left = pids_of(&browser_procs());
        done |= end_browser(&left, &private::scan()) > 0;
    }
    Ok(Res::text(match (done, others) {
        (true, 0) => "closed clippy's browser (its sign-ins stay in its profile)".into(),
        (true, n) => format!("closed your pages ({n} other agent(s) work on in clippy's browser)"),
        (false, 0) => "clippy's browser isn't open".into(),
        (false, n) => format!("no page of yours is open ({n} other agent(s) have some)"),
    }))
}

/// A sign-in window taken off the owner's screen.
fn end_handed_now(pid: u32, born: u64) {
    if private::created(pid) == born {
        end_browser(&[(pid, born)], &private::scan());
    }
}

/// This agent's pages, as the lists of other tools name them (they are on a desktop of their own).
pub fn pages_line() -> Option<String> {
    let d = crate::share::desk();
    let ps = crate::desktop::on_desktop(&d, || {
        my_windows()
            .into_iter()
            .map(|h| {
                format!(
                    "\n    {}  {}",
                    hwnd_hex(h),
                    q(&clip(&win::text_of(HWND(h as *mut _)), 80))
                )
            })
            .collect::<String>()
    })?;
    (!ps.is_empty()).then(|| {
        format!(
            "\nYour pages in clippy's browser (web reads them; the handle works in every tool):{ps}"
        )
    })
}

pub fn web(ctx: &mut Ctx, a: &Value) -> R {
    let action = arg_str(a, "action").unwrap_or("read").to_ascii_lowercase();
    let opens = matches!(action.as_str(), "open" | "go" | "goto" | "navigate");
    let site = site_of(ctx, a, opens)?;
    match action.as_str() {
        "open" | "go" | "goto" | "navigate" => match site {
            Site::Own => open(ctx, a),
            Site::Lent(_) => open_lent(ctx, a, site),
        },
        "read" => {
            let w = window_of(site, &private::scan())?;
            read(ctx, &w, a, None, "")
        }
        "click" | "press" => {
            let r = arg_str(a, "ref")
                .ok_or("give ref (from a read)")?
                .to_string();
            // a link goes to another page (its address moves when the page comes, however long
            // the site takes): only another control is looked at for a change in place
            let link = ctx.refs.get(&r).is_some_and(|e| {
                e.ctype == windows::Win32::UI::Accessibility::UIA_HyperlinkControlTypeId.0
            });
            then_read(ctx, a, site, "", !link, |ctx, _| {
                let done = crate::tools::run::act(ctx, &json!({"action": "click", "ref": r}))?;
                if done.error {
                    return Err(crate::tools::text_of(&done));
                }
                Ok(())
            })
        }
        "fill" | "type" => fill(ctx, a, site),
        "upload" | "attach" => upload(ctx, a, site),
        "more" | "scroll" => more(ctx, a, site),
        "back" => then_read(ctx, a, site, "", false, |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_BACK)
        }),
        "reload" | "refresh" => then_read(ctx, a, site, "", false, |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_REFRESH)
        }),
        "tabs" | "tab" | "close_tab" => tabs(ctx, a, &action, site),
        "owner" | "show" | "sign_in" if site != Site::Own => Err(
            "that is the owner's own browser already: a sign-in or a check there is theirs to do; ask them".into(),
        ),
        "owner" | "show" | "sign_in" => owner(ctx, a),
        "signed_in" => signed_in(a),
        "close" | "stop" if site != Site::Own => Err(THEIRS.into()),
        "close" | "stop" => close(a),
        o => Err(format!(
            "web action {o:?}: open, read, click, fill, upload, more, back, reload, tabs, tab, close_tab, owner, signed_in or close"
        )),
    }
}

/// `fill`: `value` into the box `ref`. A page's rich editor (X's, Gmail's: a box its script
/// runs) is typed into as a person types, so the page hears it; a plain `<input>` /
/// `<textarea>` gets its value set, which it hears already. `submit`: Enter after, asked about
/// as a press of the form's button (the spend and post questions).
fn fill(ctx: &mut Ctx, a: &Value, site: Site) -> R {
    let r = arg_str(a, "ref")
        .ok_or("give ref (a text box from a read)")?
        .to_string();
    let value = a
        .get("value")
        .and_then(Value::as_str)
        .ok_or("give value")?
        .to_string();
    let submit = arg_bool(a, "submit").unwrap_or(false);
    let p = private::scan();
    let w = window_of(site, &p)?;
    let e = ctx
        .refs
        .get(&r)
        .cloned()
        .ok_or_else(|| format!("unknown ref {r} (refs come from a read)"))?;
    if e.hwnd != w.hwnd {
        return Err(format!("{r} is not in this browser window"));
    }
    let u = ctx.uia()?;
    let el = u.resolve(&e)?;
    // the address bar goes where its text says (javascript: runs in the signed-in
    // page): a page is opened with `open`, which checks the address
    if crate::tools::run::is_address_bar(&el) {
        return Err(crate::tools::run::ADDRESS_BAR.into());
    }
    // a docked pane of the browser's developer tools runs what is typed in the page; in the
    // owner's browser a page that can't be told is not typed into
    let page = match u.page_of_checked(&el) {
        uia::PageOf::Page(p) => Some(p),
        uia::PageOf::Unknown if site != Site::Own => {
            return Err(crate::tools::run::PAGE_UNKNOWN.into());
        }
        uia::PageOf::Frame | uia::PageOf::Unknown => None,
    };
    if page.as_deref().is_some_and(crate::gate::devtools_url) {
        return Err(crate::gate::DEVTOOLS.into());
    }
    lent_page_refusal(site, page.as_deref())?;
    let turn = crate::share::hold()?;
    // a drop-down list: its choice by its words
    let choice = u_kind(ctx, &el) == Some("ComboBox");
    let done = if choice {
        choose_option(ctx, w.h(), &el, &value)?
    } else if crate::tools::run::typed_box(ctx, w.h(), &el)? {
        crate::tools::run::type_into(ctx, w.h(), &el, &value, true)?
    } else {
        ctx.uia()?.act(&el, "set_value", &json!({"value": value}))?
    };
    drop(turn);
    if !submit {
        return Ok(Res::text(done));
    }
    // Enter is posted to the window: on the owner's screen it reaches the page only in front
    if site != Site::Own && win::foreground() != w.hwnd {
        return Err(format!(
            "{done}; Enter was not pressed: {}",
            crate::tools::run::TYPING_IN_FRONT
        ));
    }
    then_read(ctx, a, site, "", false, move |ctx, w| {
        let u = ctx.uia()?;
        if crate::desktop::on_hidden() {
            let _ = u.act(&el, "focus", &json!({}));
        } else {
            let root = u.window(w.h())?;
            let _ = u.take_focus_quietly(&el, &root);
        }
        std::thread::sleep(Duration::from_millis(60));
        // Enter in a box of a checkout's form places the order, in a post box posts: the
        // owner's yes first
        crate::tools::run::spend_check_focus(ctx, w.h(), true)?;
        crate::hinput::press_combo(crate::hinput::key_target(w.h()), "enter")
    })
}

fn u_kind(
    ctx: &mut Ctx,
    el: &windows::Win32::UI::Accessibility::IUIAutomationElement,
) -> Option<&'static str> {
    let n = ctx.uia().ok()?.current(el).ok()?;
    Some(uia::type_name(n.ctype))
}

/// `fill` on a page's drop-down list: the choice whose words are `value`. One that takes text (a
/// search with suggestions) is set as a text box is. A plain list (`<select>`) says a value was
/// set and keeps its old one: it is given the focus and the words' letters, as a person picks one
/// without opening it, and what it shows then is the answer.
fn choose_option(
    ctx: &mut Ctx,
    top: HWND,
    el: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    value: &str,
) -> Result<String, String> {
    let same = |a: &str| reader::tidy(a).eq_ignore_ascii_case(&reader::tidy(value));
    let holds = |ctx: &mut Ctx| -> Result<String, String> {
        Ok(ctx.uia()?.current(el)?.value.unwrap_or_default())
    };
    let was = holds(ctx)?;
    if same(&was) {
        return Ok(format!("it is {:?} already", clip(&was, 80)));
    }
    let set = ctx.uia()?.act(el, "set_value", &json!({"value": value}));
    std::thread::sleep(Duration::from_millis(150));
    if same(&holds(ctx)?) {
        return set;
    }
    if !crate::desktop::on_hidden() {
        return Err(format!(
            "that list kept {:?}: in the owner's own browser clippy picks no choice in it (it takes their keyboard)",
            clip(&was, 80)
        ));
    }
    let u = ctx.uia()?;
    let root = u.window(top)?;
    if !u.take_focus(el, &root) {
        return Err(
            "that list would not take the focus: act action=expand on it, then click the choice"
                .into(),
        );
    }
    crate::hinput::send_text(crate::hinput::key_target(top), &reader::tidy(value))?;
    std::thread::sleep(Duration::from_millis(250));
    let now = holds(ctx)?;
    if same(&now) {
        return Ok(format!("chose {:?}", clip(&now, 80)));
    }
    Err(format!(
        "no choice {value:?} in that list: it is {:?} now{}. Give a choice's whole words, or step through them with act action=keys keys=[\"down\"]",
        clip(&now, 80),
        if now == was {
            String::new()
        } else {
            format!(" (it was {:?})", clip(&was, 80))
        }
    ))
}

/// `open url=... window=<h>` on the owner's lent browser: the address in a NEW tab of that
/// window (their tabs are never navigated away). It takes the browser's own New tab button and
/// Enter in its address bar: only while that window is in front (nothing takes the owner's
/// foreground, keyboard or pointer).
fn open_lent(ctx: &mut Ctx, a: &Value, site: Site) -> R {
    let url = target(arg_str(a, "url").ok_or("give url")?)?;
    // a new tab here takes this window off its own page; one of the browser's other windows
    // at its own page keeps the browser private (nothing is opened)
    let p = private::scan();
    if let Site::Lent(h) = site
        && p.own_page_windows.iter().any(|(at, _)| *at != h)
    {
        return Err(p.own_page_refusal());
    }
    let w = window_of(site, &p.own_pages_lent())?;
    if !in_front(w.hwnd) {
        return Err("opening a page there takes a new tab of that window, and that needs it in front: ask the owner to click it".into());
    }
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let buttons = u.find(
        &root,
        &private::Private::default(),
        None,
        Some(uia::type_id("Button").unwrap_or(0)),
        None,
        None,
        false,
        400,
    )?;
    let new_tab = buttons
        .into_iter()
        .find(|b| new_tab_button(&b.name))
        .ok_or("the browser's New tab button wasn't found")?;
    u.act(&new_tab.el, "click", &json!({}))?;
    // the new tab's address bar takes the address
    std::thread::sleep(Duration::from_millis(400));
    go(u, &w, &url)?;
    forget_own_pages();
    let doc = settle(u, w.h(), None, max_wait(a))?;
    read(
        ctx,
        &w,
        a,
        Some(doc),
        "Opened in a new tab of the owner's browser",
    )
}

/// Whether a browser's button is its New tab button, by its name in the languages the questions
/// carry (pure): Chromium's ("New tab", "New Tab (Ctrl+T)"), Firefox's ("Open a new tab
/// (Ctrl+T)").
fn new_tab_button(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    let n = n.split(['(', '\u{2028}']).next().unwrap_or("").trim();
    [
        "new tab",
        "neuer tab",
        "nouvel onglet",
        "nueva pestaña",
        "nuova scheda",
        "nova guia",
        "nova aba",
        "novo separador",
        "nieuw tabblad",
        "open a new tab",
        "neuen tab öffnen",
        "ouvrir un nouvel onglet",
        "abrir una pestaña nueva",
        "abrir nueva pestaña",
        "apri una nuova scheda",
        "abrir nova aba",
        "abrir um novo separador",
        "een nieuw tabblad openen",
    ]
    .contains(&n)
}

/// `upload`: a file of the owner's (`file=`, `files=[...]`: full paths, one folder) into the
/// page through the control `ref` that opens its file picker. Every file is checked first (a
/// missing one is refused before anything is pressed), the owner is asked (the upload
/// question), the control is pressed, the browser's file dialog is waited for (5 s at most),
/// given the file name and its Open pressed, and the page is read as after a click. A dialog
/// that stays (a message, a filter) is cancelled and what it said is the answer; no file dialog
/// is left open when the call ends.
fn upload(ctx: &mut Ctx, a: &Value, site: Site) -> R {
    let r = arg_str(a, "ref")
        .ok_or("give ref (the page's control that opens its file picker, from a read)")?
        .to_string();
    let files = upload_files(a)?;
    let p = private::scan();
    let w = window_of(site, &p)?;
    let e = ctx
        .refs
        .get(&r)
        .cloned()
        .ok_or_else(|| format!("unknown ref {r} (refs come from a read)"))?;
    if e.hwnd != w.hwnd {
        return Err(format!("{r} is not in this browser window"));
    }
    // a file of the owner's leaves the PC: their yes first, before anything is pressed
    let url = current_url(ctx.uia()?, &w).unwrap_or_default();
    lent_page_refusal(site, Some(&url))?;
    let ups: Vec<crate::gate::Upload> = files.iter().map(|(_, u)| u.clone()).collect();
    crate::gate::owner_uploads(&ups, crate::gate::host_of(&url).as_deref())?;
    let names = ups
        .iter()
        .map(|u| u.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let lead = format!(
        "Chose {} in the page's file picker (nothing is posted until the page's own button is pressed)",
        clip(&names, 200)
    );
    then_read(ctx, a, site, &lead, false, move |ctx, w| {
        let guard = Dialogs::now(w.pid, w.hwnd);
        let done = crate::tools::run::act(ctx, &json!({"action": "click", "ref": r}))?;
        if done.error {
            return Err(crate::tools::text_of(&done));
        }
        let Some(dialog) = crate::wait::until(
            Duration::from_secs(5),
            Duration::from_millis(30),
            Some(Duration::from_millis(100)),
            || guard.new_ones().into_iter().next(),
        ) else {
            return Err(
                "that control opened no file dialog (the page may take drag-and-drop only)".into(),
            );
        };
        choose(ctx, &guard, dialog, &files)
    })
}

/// The files `file=` / `files=` name, each checked: a full path to a file that is there, all in
/// one folder (the file dialog picks from one), twenty at most.
fn upload_files(a: &Value) -> Result<Vec<(std::path::PathBuf, crate::gate::Upload)>, String> {
    let mut given: Vec<String> = Vec::new();
    if let Some(f) = arg_str(a, "file") {
        given.push(f.to_string());
    }
    match a.get("files") {
        Some(Value::Array(v)) => {
            for f in v {
                given.push(f.as_str().ok_or("files: a list of full paths")?.to_string());
            }
        }
        Some(Value::String(s)) => given.push(s.clone()),
        Some(_) => return Err("files: a list of full paths".into()),
        None => {}
    }
    if given.is_empty() {
        return Err("give file=<full path> (files=[...] for several)".into());
    }
    if given.len() > 20 {
        return Err("twenty files at most in one upload".into());
    }
    let mut out: Vec<(std::path::PathBuf, crate::gate::Upload)> = Vec::new();
    for g in given {
        let g = g.trim().trim_matches('"').to_string();
        // nothing on the disk is touched for a path that is not a plain local one
        if let Some(why) = crate::gate::upload_path_refusal(&g) {
            return Err(why);
        }
        local_drive(&g)?;
        // the file it really is (a link or junction followed), asked about by that name
        let real = std::fs::canonicalize(&g).map_err(|_| format!("{g}: no such file"))?;
        let shown = real.display().to_string();
        let shown = shown.strip_prefix("\\\\?\\").unwrap_or(&shown).to_string();
        if let Some(why) = crate::gate::upload_path_refusal(&shown) {
            return Err(format!("{g}: it leads to {shown}: {why}"));
        }
        local_drive(&shown)?;
        let path = std::path::PathBuf::from(&shown);
        let md = std::fs::metadata(&path).map_err(|_| format!("{g}: no such file"))?;
        if !md.is_file() {
            return Err(format!("{g}: a folder, not a file"));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| format!("{g}: not a file's path"))?;
        let folder = path
            .parent()
            .map(|f| f.display().to_string())
            .unwrap_or_default();
        out.push((
            path,
            crate::gate::Upload {
                name,
                size: md.len(),
                folder,
            },
        ));
    }
    let first = out[0].1.folder.to_lowercase();
    if out.iter().any(|(_, u)| u.folder.to_lowercase() != first) {
        return Err(
            "files: one folder at a time (a file dialog picks from one folder): upload the others in another call".into(),
        );
    }
    Ok(out)
}

/// A switch a live test adds to clippy's browser's command line (its developer tools open).
/// Tests only.
#[cfg(test)]
pub static TEST_SWITCH: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Several files as one File name entry of a file dialog: each full path in quotes (pure).
fn many_entry(files: &[(std::path::PathBuf, crate::gate::Upload)]) -> String {
    files
        .iter()
        .map(|(p, _)| format!("\"{}\"", p.display()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Ok when `path` (a drive letter's: gate.rs `upload_path_refusal` passed it) is on a fixed or
/// removable drive of this PC: not a network, CD or RAM drive.
fn local_drive(path: &str) -> Result<(), String> {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let root: String = path.chars().take(3).collect();
    let w = crate::util::wide(&root);
    // SAFETY: a NUL-terminated root path.
    let kind = unsafe { GetDriveTypeW(windows::core::PCWSTR(w.as_ptr())) };
    // DRIVE_REMOVABLE 2, DRIVE_FIXED 3
    if matches!(kind, 2 | 3) {
        Ok(())
    } else {
        Err(format!(
            "{path}: not on a drive of this PC's own (a network, CD or RAM drive): copy it to one first"
        ))
    }
}

/// The processes of the browser whose window belongs to `pid`: its file dialog may be shown by
/// one of its own children.
fn browser_tree(pid: u32) -> Vec<u32> {
    let procs = private::snapshot();
    crate::tools::run::tree_of(pid, &procs, &mut private::created, &|_| false)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// The dialogs (`#32770`) of a browser's processes on this desktop that were not there when
/// an upload began: what pressing its control opened. Those still there when it goes are
/// cancelled (a file dialog is never left open). The browser's processes are looked up at each
/// look: Edge opens its file dialog in a process it starts for it, after the press.
struct Dialogs {
    browser: u32,
    /// The browser window pressed in: only dialogs it owns (a file dialog, its messages) are
    /// the press's.
    window: isize,
    before: Vec<isize>,
}

impl Dialogs {
    fn now(browser: u32, window: isize) -> Dialogs {
        let before = dialogs_of(&browser_tree(browser));
        Dialogs {
            browser,
            window,
            before,
        }
    }

    /// The new ones the pressed window owns, front to back.
    fn new_ones(&self) -> Vec<isize> {
        dialogs_of(&browser_tree(self.browser))
            .into_iter()
            .filter(|h| {
                !self.before.contains(h)
                    && win::root_of(HWND(*h as *mut _)).0 as isize == self.window
            })
            .collect()
    }
}

impl Drop for Dialogs {
    fn drop(&mut self) {
        let left = self.new_ones();
        if left.is_empty() {
            return;
        }
        // a message first (it is in front of its dialog), then the dialog: each as its Cancel
        for h in &left {
            let _ = crate::hinput::post_close(HWND(*h as *mut _));
        }
        let until = Instant::now() + Duration::from_secs(2);
        while !self.new_ones().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The visible dialogs (`#32770`) of processes `tree` on this thread's desktop, front to back.
fn dialogs_of(tree: &[u32]) -> Vec<isize> {
    win::windows_here()
        .into_iter()
        .filter(|h| {
            let hw = HWND(*h as *mut _);
            win::class_of(hw) == "#32770" && win::visible(hw) && tree.contains(&win::pid_of(hw))
        })
        .collect()
}

/// Give the file dialog `dialog` the files and press its Open (a command posted to it: a
/// press sent to its button would wait on any message it shows). One file by its full path;
/// several from their folder, by their names in quotes. Ok once it has gone; a dialog that
/// stays is cancelled (by `guard`) and what it said is the error.
fn choose(
    ctx: &mut Ctx,
    guard: &Dialogs,
    dialog: isize,
    files: &[(std::path::PathBuf, crate::gate::Upload)],
) -> Result<(), String> {
    let hd = HWND(dialog as *mut _);
    // the common file dialog's File name box is control 1148 (Save As has 1001); it is there
    // once the dialog has built itself, which in a process just started takes a moment
    let name_box = crate::wait::until(
        Duration::from_secs(10),
        Duration::from_millis(50),
        Some(Duration::from_millis(200)),
        || crate::hinput::dialog_box(hd, 1148),
    )
    .ok_or("the file dialog's File name box wasn't found: cancelled")?;
    let entry = match files {
        [(path, _)] => path.display().to_string(),
        // several: each by its full path, quoted, in one entry: no name is typed against a
        // folder the dialog happens to show
        many => many_entry(many),
    };
    crate::hinput::set_text_waiting(name_box, &entry, 10_000)
        .map_err(|e| format!("the file dialog's File name box: {e}"))?;
    // Open, pressed again (every 1.5 s, for 5 s) while the dialog stays with nothing in front
    // of it: a dialog its process has only just shown may not hear the first press (Firefox
    // starts a process for each file dialog: its first Open went unheard, the second chose the
    // file). A message the dialog shows (no such file) stops the presses
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        crate::hinput::post_command(hd, 1).map_err(|e| format!("the file dialog's Open: {e}"))?;
        let left = until.saturating_duration_since(Instant::now());
        let gone = crate::wait::until(
            left.min(Duration::from_millis(1500)),
            Duration::from_millis(30),
            Some(Duration::from_millis(100)),
            || (!win::is_window(hd) || !win::visible(hd)).then_some(()),
        );
        if gone.is_some() {
            return Ok(());
        }
        // SAFETY: a pure query.
        let open = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hd) };
        if Instant::now() >= until
            || !open.as_bool()
            || guard.new_ones().iter().any(|h| *h != dialog)
        {
            break;
        }
    }
    // it stayed: what its message says (a window of the browser's in front of it)
    let u = ctx.uia()?;
    let none = private::Private::default();
    let said = guard
        .new_ones()
        .into_iter()
        .filter(|h| *h != dialog)
        .filter_map(|h| {
            let r = u.window(HWND(h as *mut _)).ok()?;
            let texts = u
                .find(
                    &r,
                    &none,
                    None,
                    Some(uia::type_id("Text").unwrap_or(0)),
                    None,
                    None,
                    false,
                    20,
                )
                .ok()?;
            let t = texts
                .iter()
                .map(|t| reader::tidy(&t.name))
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!t.is_empty()).then_some(t)
        })
        .next();
    Err(match said {
        Some(s) => format!(
            "the file dialog said: {} (cancelled; nothing was chosen)",
            clip(&s, 300)
        ),
        None => {
            "the file dialog did not take the file and stayed open: cancelled, nothing was chosen"
                .into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Several files go to the dialog as one entry of full quoted paths; an upload's path that
    /// is a network or device one, a shortcut or a relative one is refused before the disk is
    /// touched (no such server or file exists).
    #[test]
    fn several_files_are_one_entry_of_full_paths_and_a_network_path_is_never_opened() {
        let f = |p: &str, n: &str| {
            (
                std::path::PathBuf::from(p),
                crate::gate::Upload {
                    name: n.into(),
                    size: 1,
                    folder: String::new(),
                },
            )
        };
        assert_eq!(
            many_entry(&[f(r"C:\x\a.jpg", "a.jpg"), f(r"C:\x\b c.png", "b c.png")]),
            r#""C:\x\a.jpg" "C:\x\b c.png""#
        );
        for (p, says) in [
            (
                r"\\clippy-no-such-server\share\a.jpg",
                "a network or device path",
            ),
            (
                "//clippy-no-such-server/share/a.jpg",
                "a network or device path",
            ),
            (r"C:\clippy-no-such-folder\a.lnk", "a shortcut"),
            ("a.jpg", "give the full path"),
        ] {
            let e = upload_files(&serde_json::json!({ "file": p })).unwrap_err();
            assert!(e.contains(says), "{p}: {e}");
        }
        let e = upload_files(
            &serde_json::json!({ "files": [r"C:\clippy-no-such-folder\a.jpg", r"\\h\s\b.jpg"] }),
        )
        .unwrap_err();
        assert!(e.contains("no such file") || e.contains("network"), "{e}");
    }

    #[test]
    fn an_address_is_a_page_and_one_word_on_a_command_line() {
        for (given, want) in [
            (
                "https://www.amazon.com/s?k=usb+c+hub",
                "https://www.amazon.com/s?k=usb+c+hub",
            ),
            (" http://localhost:5173/ ", "http://localhost:5173/"),
            (
                "amazon.com/dp/B07ZVKTP53",
                "https://amazon.com/dp/B07ZVKTP53",
            ),
            ("localhost:5173/x", "https://localhost:5173/x"),
            ("file:///C:/x/page.html", "file:///C:/x/page.html"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(target(given).as_deref(), Ok(want), "{given}");
        }
        for bad in [
            "",
            "javascript:alert(1)",
            "data:text/html,<p>x",
            "chrome://settings",
            "edge://flags",
            "https://x.example/ --user-data-dir=C:\\Users\\x",
            "https://x.example/\"",
            "--app=https://x.example",
            "snow blowers",
            "amazon",
        ] {
            assert!(target(bad).is_err(), "{bad}");
        }
    }

    /// `devtools off`: clippy's browser is started with no DevTools port at all; on, with a
    /// named loopback port (never 0, never an address of its own).
    #[test]
    fn the_devtools_setting_decides_whether_the_browser_has_a_port() {
        use crate::desktop::devtools_from;
        assert!(devtools_from(None));
        assert!(devtools_from(Some(r#"{"headless_apps": false}"#)));
        assert!(devtools_from(Some("not json")));
        assert!(devtools_from(Some(r#"{"devtools": true}"#)));
        assert!(!devtools_from(Some(
            r#"{"devtools": false, "headless_apps": true}"#
        )));
        let f = |exe: &str| format!(r"C:\clippy\browser-{exe}");
        let off = private::agent_browser_line("msedge.exe https://x", &f, devtools_port(false));
        assert!(!off.unwrap().contains("remote-debugging"));
        let on =
            private::agent_browser_line("msedge.exe https://x", &f, devtools_port(true)).unwrap();
        assert!(on.contains("--remote-debugging-port="), "{on}");
        assert!(!on.contains("--remote-debugging-port=0 "), "{on}");
        assert!(!on.contains("remote-debugging-address"), "{on}");
    }

    #[test]
    fn a_port_is_had_and_the_profile_is_clippys_own() {
        assert_ne!(free_port(), 0);
        let f = profile("msedge.exe").to_ascii_lowercase();
        assert!(f.ends_with("browser-msedge"), "{f}");
        assert!(
            !f.contains("user data"),
            "never a browser's own folder: {f}"
        );
        assert_eq!(
            profile("msedge.exe"),
            profile_of_key("msedge"),
            "Edge's folder is the one it always had"
        );
    }

    /// R4: what was read of the lent browser's windows is forgotten after every input, act and
    /// web call (a key or a press may take a window to the browser's settings before its title
    /// changes). (What another call keeps isn't tried: a test running alongside forgets all.)
    #[test]
    fn a_key_a_press_or_a_page_change_forgets_what_the_lent_windows_showed() {
        // (a live test may remember windows of its own meanwhile: only this one is looked at)
        let kept = || {
            SEEN.lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|s| s.0 == 0x7A7A)
        };
        let remember = || {
            SEEN.lock().unwrap_or_else(|e| e.into_inner()).push((
                0x7A7A,
                "Shop".into(),
                Instant::now(),
                false,
            ))
        };
        let mut ctx = crate::tools::Ctx::new(false);
        for tool in ["act", "input", "web"] {
            remember();
            assert!(kept());
            // (no action: each answers "give action" and does nothing)
            let _ = crate::tools::call_here(&mut ctx, tool, json!({}));
            assert!(!kept(), "{tool}");
            SEEN.lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|s| s.0 != 0x7A7A);
        }
    }

    /// F7: a small page is taken once it has looked the same for 1.4 s (as built 700 ms: a
    /// listing page whose items came 1.6 s after it loaded read as its empty frame), at 2.1 s
    /// at the latest; a big page or a part at once.
    #[test]
    fn a_small_page_is_read_once_it_has_stood_still_long_enough() {
        let ms = Duration::from_millis;
        assert!(!page_done(false, 12, ms(700), ms(700)), "the empty frame");
        assert!(!page_done(false, 12, ms(1050), ms(1200)));
        assert!(page_done(false, 12, ms(1400), ms(1400)));
        // a press: a new address, or a change in place, ends the wait for one; else 2.5 s
        assert!(page_moved(true, false, ms(0)));
        assert!(page_moved(false, true, ms(300)));
        assert!(!page_moved(false, false, ms(2400)));
        assert!(page_moved(false, false, ms(2600)));
        // a page that looks as the last read of its window left it was still since then
        let t0 = Instant::now();
        let later = t0 + ms(2000);
        assert_eq!(
            carried_still(Some((7, 42, t0)), 7, false, later),
            (Some(42), t0)
        );
        assert_eq!(
            carried_still(Some((7, 42, t0)), 8, false, later),
            (None, later)
        );
        assert_eq!(
            carried_still(Some((7, 42, t0)), 7, true, later),
            (None, later)
        );
        assert_eq!(carried_still(None, 7, false, later), (None, later));
        assert!(page_done(false, 12, ms(0), ms(2100)), "it keeps changing");
        assert!(page_done(false, 40, ms(0), ms(0)), "a big page");
        assert!(page_done(true, 1, ms(0), ms(0)), "a part of it");
    }

    /// A site's sign-in has a profile of its own, beside the one every site shares; the browser
    /// is known by either, and the site can't name a folder.
    #[test]
    fn a_sites_sign_in_has_a_profile_of_its_own() {
        let k = site_key("msedge", "https://www.linkedin.com/feed/");
        assert_eq!(k, "msedge@linkedin.com");
        assert_eq!(
            site_key("chrome", "http://127.0.0.1:81/x"),
            "chrome@127.0.0.1"
        );
        assert_eq!(base_key(&k), "msedge");
        assert_eq!(base_key("msedge"), "msedge");
        for key in ["msedge", "msedge@linkedin.com", "msedge-launch2"] {
            assert_eq!(crate::browser::by_key(key).unwrap().key, "msedge", "{key}");
        }
        let odd = site_key("msedge", "https://..\\..\\x/");
        assert!(!odd.contains('\\') && !odd.contains('/'), "{odd}");
        // nobody signed in to it: the profile every site shares
        assert_eq!(key_for("msedge", "https://never.example/"), "msedge");
        // what `launch` starts is never on the shared browser's folder
        let l = launch_folder("msedge");
        assert!(l.ends_with(r"\browser-msedge-launch"), "{l}");
    }

    /// A page whose menus are there and whose main part is not is read a little later.
    #[test]
    fn a_page_with_an_empty_main_part_is_still_filling_in() {
        let menus = || (0..50).map(|_| (1, "link", "menu"));
        let mut page = vec![(0, "document", "Education")];
        page.extend(menus());
        page.extend([(1, "main", ""), (2, "heading", "Education")]);
        assert!(unfilled(&page));
        // what comes after the main part is not in it
        page.extend((0..9).map(|_| (1, "link", "footer")));
        assert!(unfilled(&page));
        let mut full = vec![(0, "document", "Education"), (1, "main", "")];
        full.extend((0..9).map(|_| (2, "text", "a school")));
        assert!(!unfilled(&full));
        full.push((2, "progressbar", ""));
        assert!(unfilled(&full), "something still loads");
        // a page that names no main part is not judged by one
        let mut plain = vec![(0, "document", "Shop")];
        plain.extend(menus());
        assert!(!unfilled(&plain));
        plain.push((1, "text", "Loading dock equipment for sale here"));
        assert!(!unfilled(&plain), "words about loading");
    }

    /// F5: the owner's browser line has its mark; Firefox's after the address (a switch it
    /// doesn't know may take the next word for its value, and the owner got a blank page).
    #[test]
    fn the_owners_browser_line_keeps_the_address_whole() {
        let f = r"C:\s\browser-x";
        let url = "https://shop.example/a";
        let g = owner_line(
            private::Family::Gecko,
            r"C:\Program Files\Mozilla Firefox\firefox.exe",
            url,
            f,
        )
        .unwrap();
        assert!(
            g.ends_with(&format!(" {url}{}", private::HANDED_SWITCH)),
            "{g}"
        );
        assert!(
            g.contains(r#"-profile "C:\s\browser-x" -no-remote -new-instance"#),
            "{g}"
        );
        assert_eq!(
            private::profile_folder(private::Family::Gecko, &g).as_deref(),
            Some(f)
        );
        let c = owner_line(
            private::Family::Chromium,
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            url,
            f,
        )
        .unwrap();
        assert!(
            c.contains(private::HANDED_SWITCH) && c.ends_with(url),
            "{c}"
        );
        assert!(!c.contains("remote-debugging"), "{c}");
    }

    /// Clippy's browser is found whichever browser it is: by its profile folder under the
    /// settings folder (any `browser-<key>`), its windows by either family's class; a call that
    /// names another browser while one runs gets that one beside it.
    #[test]
    fn clippys_browser_is_known_by_its_folder_whichever_browser_it_is() {
        let base = std::path::Path::new(r"C:\Users\x\AppData\Local\Clippy");
        let k = |f: &str| key_of_folder(f, base);
        assert_eq!(
            k(r"C:\Users\x\AppData\Local\Clippy\browser-msedge").as_deref(),
            Some("msedge")
        );
        assert_eq!(
            k(r"c:\users\x\appdata\local\clippy\Browser-Chrome\").as_deref(),
            Some("chrome")
        );
        assert_eq!(
            k(r"C:\Users\x\AppData\Local\Clippy\browser-chromium-1a2b3c4d").as_deref(),
            Some("chromium-1a2b3c4d")
        );
        assert_eq!(
            k(r"C:\Users\x\AppData\Local\Clippy\browser-firefox").as_deref(),
            Some("firefox")
        );
        for f in [
            r"C:\Users\x\AppData\Local\Clippy\browser-",
            r"C:\Users\x\AppData\Local\Clippy\other",
            r"C:\Users\x\AppData\Local\Clippy\browser-msedge\Default",
            r"C:\Users\x\AppData\Local\Google\Chrome\User Data",
            r"C:\Temp\browser-msedge",
        ] {
            assert_eq!(k(f), None, "{f}");
        }
        assert!(browser_class("Chrome_WidgetWin_1") && browser_class("MozillaWindowClass"));
        assert!(!browser_class("Notepad") && !browser_class("MozillaDialogClass"));
    }

    /// The New tab button is known in Chromium's and Firefox's words.
    #[test]
    fn the_new_tab_button_is_known_in_either_family() {
        for n in [
            "New tab",
            "New Tab (Ctrl+T)",
            "Open a new tab (Ctrl+T)",
            "Neuen Tab öffnen (Strg+T)",
            "Nova guia",
        ] {
            assert!(new_tab_button(n), "{n}");
        }
        for n in ["Close tab", "New window", "Tab search", "Open a new window"] {
            assert!(!new_tab_button(n), "{n}");
        }
    }

    /// An upload names full paths to files that are there, in one folder: anything else is
    /// refused before the owner is asked or anything is pressed.
    #[test]
    fn an_upload_takes_full_paths_to_files_that_are_there_in_one_folder() {
        let dir = std::env::temp_dir().join(format!("clippy-upload-{}", std::process::id()));
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let a = dir.join("a.jpg");
        let b = dir.join("b b.png");
        let c = other.join("c.jpg");
        std::fs::write(&a, b"12345").unwrap();
        std::fs::write(&b, b"1").unwrap();
        std::fs::write(&c, b"1").unwrap();
        let s = |p: &std::path::Path| p.display().to_string();
        let one = upload_files(&json!({"file": s(&a)})).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].1.name, "a.jpg");
        assert_eq!(one[0].1.size, 5);
        // the folder as Windows names it in full (a runner's temp folder is an 8.3 short name)
        let full = s(&std::fs::canonicalize(&dir).unwrap());
        assert_eq!(
            one[0].1.folder,
            full.strip_prefix("\\\\?\\").unwrap_or(&full)
        );
        let two = upload_files(&json!({"files": [s(&a), s(&b)]})).unwrap();
        assert_eq!(two[1].1.name, "b b.png");
        for (args, said) in [
            (json!({}), "give file="),
            (json!({"file": "a.jpg"}), "full path"),
            (json!({"file": s(&dir.join("gone.jpg"))}), "no such file"),
            (json!({"file": s(&dir)}), "a folder"),
            (json!({"files": [s(&a), s(&c)]}), "one folder"),
            (json!({"file": format!("{}*", s(&dir))}), "not a file"),
            (json!({"files": 3}), "list of full paths"),
        ] {
            let e = upload_files(&args).unwrap_err();
            assert!(e.contains(said), "{args}: {e}");
        }
        let many: Vec<String> = (0..21).map(|_| s(&a)).collect();
        assert!(upload_files(&json!({ "files": many })).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_browsers_new_tab_button_is_known_by_its_name() {
        for yes in ["New Tab", "New tab (Ctrl+T)", "Neuer Tab", "Nouvel onglet"] {
            assert!(new_tab_button(yes), "{yes}");
        }
        for no in ["New window", "Tab search", "", "New Tab Page settings"] {
            assert!(!new_tab_button(no), "{no}");
        }
    }
}

/// End to end on a page of the test's own, in clippy's browser (a profile folder of the test
/// run's own: never the owner's, never clippy's standing one) on a private desktop: nothing shows
/// on the owner's screen, nothing leaves the PC, every question is the test's stand-in.
#[cfg(test)]
mod live {
    use super::*;
    use crate::tools::{self, Ctx};

    const D: &str = "clippy-web-live";

    /// Window `w` goes to `url` and its page settles. A browser's own pages (settings above
    /// all) can take longer than 6 s to settle while the whole suite runs beside them: a
    /// second go and 12 s each, as the test is about what is shown there, not how fast.
    fn go_settled(u: &Uia, w: &Win, url: &str) -> Result<(), String> {
        let mut last = String::new();
        for _ in 0..2 {
            match super::go(u, w, url)
                .and_then(|_| settle(u, w.h(), None, Duration::from_secs(12)).map(|_| ()))
            {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// A post box and a chat box (Enter there sends) that log what they hear, a plain box and a
    /// text area, two file pickers (one behind a button), a Post button and a Posts tab.
    const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>Post test</title></head><body>
<h1>Compose</h1>
<div id="ed" contenteditable="true" role="textbox" aria-label="Post text" aria-multiline="true" style="min-height:60px;width:400px;border:1px solid #888"></div>
<div id="ed2" contenteditable="true" role="textbox" aria-label="Second box" aria-multiline="true" style="width:400px;border:1px solid #888"><p>old words</p></div>
<div id="chat" contenteditable="true" role="textbox" aria-label="Chat box" aria-multiline="true" style="min-height:30px;width:400px;border:1px solid #888"></div>
<textarea id="ta" aria-label="Caption" rows="3" cols="40"></textarea>
<p><input type="file" id="f" aria-label="Add photo"> <button id="pick" onclick="document.getElementById('f2').click()">Upload a video</button>
<input type="file" id="f2" style="display:none" multiple></p>
<p><button id="post" onclick="say('POSTED')">Post</button> <button onclick="say('posts tab')">Posts</button>
<button onclick="showSaveFilePicker({suggestedName:'copy.txt'}).then(()=>say('SAVED'),e=>say('save '+e.name))">Save copy</button></p>
<ul id="log" aria-label="log"></ul>
<script>
const say = s => { const li = document.createElement('li'); li.textContent = s; document.getElementById('log').appendChild(li); };
for (const id of ['f','f2']) document.getElementById(id).addEventListener('change', e => say(id + ' files ' + [...e.target.files].map(x => x.name + ' ' + x.size).join(' and ')));
for (const id of ['ed','ed2','chat','ta']) {
  const el = document.getElementById(id);
  let n = 0;
  el.addEventListener('input', e => { n++; if (n === 1 || !e.isTrusted) say(id + ' input trusted ' + e.isTrusted); });
  el.addEventListener('keydown', e => { if (e.key === 'Enter') say(id + ' Enter shift ' + e.shiftKey); });
}
document.getElementById('chat').addEventListener('keydown', e => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); say('SENT'); } });
</script></body></html>"#;

    fn go(ctx: &mut Ctx, mut a: Value) -> (String, bool) {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, "web", a);
        (tools::text_of(&r), r.error)
    }

    fn ok(ctx: &mut Ctx, a: Value) -> String {
        let (t, e) = go(ctx, a.clone());
        assert!(!e, "web {a}: {t}");
        t
    }

    /// The ref right after the first `needle` (a line may hold several).
    fn ref_on(text: &str, needle: &str) -> String {
        let from = text
            .find(needle)
            .unwrap_or_else(|| panic!("no {needle:?} in:\n{text}"));
        let rest = &text[from..];
        let at = rest.find("](e").expect("a ref") + 2;
        rest[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect()
    }

    /// Whether the page's log has a line with `what` now.
    fn seen(ctx: &mut Ctx, what: &str) -> bool {
        let (t, _) = go(ctx, json!({"action": "read", "find": what}));
        !t.contains("no line has")
    }

    /// Whether the page's log has a line with `what`, looked for up to 3 s (the page takes its
    /// events in its own time).
    fn logged(ctx: &mut Ctx, what: &str) -> bool {
        let t0 = Instant::now();
        loop {
            let (t, _) = go(ctx, json!({"action": "read", "find": what}));
            if !t.contains("no line has") {
                return true;
            }
            if t0.elapsed() > Duration::from_secs(3) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// What a box of the page holds, as UI Automation reads it.
    fn holds(ctx: &mut Ctx, r: &str) -> String {
        let a = json!({"ref": r, "action": "read", "desktop": D});
        let t = tools::text_of(&tools::call(ctx, "act", a));
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The browser ends however the test does, its profile folder and the test's files go, and
    /// no test word is left to answer a question.
    struct Tidy(std::path::PathBuf);
    impl Drop for Tidy {
        fn drop(&mut self) {
            crate::private::TEST_OWNERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            crate::gate::TEST_YES_FOR
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            crate::desktop::on_desktop(D, || end_browser(&browser_pids(), &private::scan()));
            let _ = std::fs::remove_dir_all(&self.0);
            let _ = std::fs::remove_dir_all(profile_base());
        }
    }

    /// A site of the test's own on 127.0.0.1: `/home` is for a visitor with the sign-in's cookie
    /// and sends any other to `/login`, whose form gives it (kept for a day, as "Keep me signed
    /// in" is).
    fn sign_in_site() -> u16 {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut b = Vec::new();
                    let mut buf = [0u8; 4096];
                    while !b.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut buf) {
                            Ok(n) if n > 0 => b.extend_from_slice(&buf[..n]),
                            _ => return,
                        }
                    }
                    let q = String::from_utf8_lossy(&b).to_string();
                    let line = q.lines().next().unwrap_or("").to_string();
                    let went = |to: &str, more: &str| {
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {to}\r\n{more}Content-Length: 0\r\nConnection: close\r\n\r\n"
                        )
                    };
                    let page = |body: &str| {
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let answer = if line.starts_with("GET /in") {
                        went("/home", "Set-Cookie: in=1; Max-Age=86400; Path=/\r\n")
                    } else if line.starts_with("GET /home") && q.contains("in=1") {
                        page(
                            "<title>Feed</title><h1>Your feed</h1><p>Hello Sam</p><button>Start a post</button>",
                        )
                    } else if line.starts_with("GET /home") {
                        went("/login", "")
                    } else if line.starts_with("GET /login") {
                        page(
                            "<title>Sign in</title><body style='font:16px Segoe UI;margin:40px'><h1>Sign in</h1><form action='/in'><p><input aria-label='Email' placeholder='Email'></p><p><input type='password' aria-label='Password' placeholder='Password'></p><p><label><input type='checkbox' checked> Keep me signed in</label></p><button>Sign in</button></form>",
                        )
                    } else {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .into()
                    };
                    let _ = s.write_all(answer.as_bytes());
                });
            }
        });
        port
    }

    /// The owner's desktop of a test, and that desktop's browser gone at the end.
    struct OwnerDesk;
    impl OwnerDesk {
        fn new(name: &str) -> OwnerDesk {
            *TEST_OWNER_DESK.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.into());
            OwnerDesk
        }
    }
    impl Drop for OwnerDesk {
        fn drop(&mut self) {
            for t in crate::signin::tickets() {
                crate::signin::forget(&t.key());
            }
            end_browser(&browser_pids(), &private::scan());
            crate::desktop::on_desktop(D, || end_browser(&browser_pids(), &private::scan()));
            let _ = std::fs::remove_dir_all(profile_base());
            *TEST_OWNER_DESK.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// The whole of a sign-in: the page asks for one, the window goes to the owner's screen in
    /// its frame, neither `open` nor `signed_in` takes it for done while it is not, the owner
    /// signs in, it closes by itself, and the hidden browser is signed in. With
    /// `CLIPPY_ASK_SHOTS` set to a folder, the framed window is saved there as a picture.
    #[test]
    fn a_sign_in_is_seen_done_and_stays_and_is_never_taken_for_done_before() {
        const OWNER: &str = "clippy-signin-owner";
        if !crate::live_test::live_desktop("sign-in live")
            || !crate::testkit::has(crate::testkit::Need::Browser, "sign-in live")
        {
            return;
        }
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let _desk = crate::desktop::Desk::create(D).expect("the test's desktop");
        let _owners = crate::desktop::Desk::create(OWNER).expect("the owner's stand-in");
        let _tidy = Tidy(std::env::temp_dir().join("clippy-signin-live-none"));
        let _owner = OwnerDesk::new(OWNER);
        let url = format!("http://127.0.0.1:{}/home", sign_in_site());
        let mut ctx = Ctx::new(false);
        let (t, e) = go(&mut ctx, json!({"action": "signed_in"}));
        assert!(e && t.contains("no sign-in is under way"), "{t}");
        let t = ok(
            &mut ctx,
            json!({"action": "open", "url": url, "browser": "edge"}),
        );
        assert!(t.contains("web action=owner url="), "{t}");

        let t = ok(&mut ctx, json!({"action": "owner", "url": url}));
        assert!(t.contains("in a teal frame"), "{t}");
        let step = |want: &str, secs: u64| {
            let t0 = Instant::now();
            while crate::signin::ticket(None).is_none_or(|t| t.step != want) {
                assert!(
                    t0.elapsed() < Duration::from_secs(secs),
                    "never {want}: {:?}",
                    crate::signin::ticket(None)
                );
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        step("sign-in", 30);
        // not signed in: the window is not taken away, whatever the owner is said to have said
        let (t, e) = go(&mut ctx, json!({"action": "open", "url": url}));
        assert!(e && t.contains("is not signed in yet"), "{t}");
        let (t, e) = go(&mut ctx, json!({"action": "signed_in", "wait_ms": 200}));
        assert!(e && t.starts_with("not yet"), "{t}");

        let ticket = crate::signin::ticket(None).unwrap();
        let shots = std::env::var_os("CLIPPY_ASK_SHOTS").map(std::path::PathBuf::from);
        crate::desktop::on_desktop(OWNER, || {
            let h = handed_windows(ticket.pid, ticket.born)[0];
            let hw = HWND(h as *mut _);
            // SAFETY: a lookup by class on this thread's desktop.
            let frame = unsafe {
                windows::Win32::UI::WindowsAndMessaging::FindWindowW(
                    windows::core::w!("ClippySignIn"),
                    None,
                )
            }
            .expect("the frame");
            let (b, f) = (win::frame_of(hw), win::frame_of(frame));
            assert!(
                f.t < b.t && f.l < b.l && f.r > b.r && f.b > b.b,
                "{f:?} {b:?}"
            );
            assert!(win::is_own_prompt(frame));
            if let Some(d) = &shots {
                let mut img = crate::capture::grab_window(frame, f).unwrap();
                let page = crate::capture::grab_window(hw, b).unwrap();
                for y in 0..page.h as usize {
                    for x in 0..page.w as usize {
                        let (tx, ty) = (x + (b.l - f.l) as usize, y + (b.t - f.t) as usize);
                        if tx < img.w as usize && ty < img.h as usize {
                            let (to, from) = (
                                (ty * img.w as usize + tx) * 4,
                                (y * page.w as usize + x) * 4,
                            );
                            let px: [u8; 4] = page.px[from..from + 4].try_into().unwrap();
                            img.px[to..to + 4].copy_from_slice(&px);
                        }
                    }
                }
                let png = crate::capture::encode(&img, crate::capture::Format::Png).unwrap();
                std::fs::write(d.join("signin.png"), png).unwrap();
            }
            // the owner presses Sign in
            let u = Uia::new().unwrap();
            let root = u.window(hw).unwrap();
            let doc = u.page_doc(&root, win::page_rect(hw)).unwrap();
            let b = u
                .find(
                    &doc.el,
                    &private::Private::default(),
                    Some("Sign in"),
                    Some(uia::type_id("Button").unwrap()),
                    None,
                    None,
                    false,
                    5,
                )
                .unwrap();
            u.act(&b.first().expect("the button").el, "click", &json!({}))
                .unwrap();
        })
        .expect("the owner's stand-in");

        let t = ok(&mut ctx, json!({"action": "signed_in", "wait_ms": 40000}));
        assert!(t.starts_with("signed in"), "{t}");
        // (the hidden page the agent had before stays: the sign-in had a profile of its own)
        let at_sign_in = || browser_procs().iter().filter(|p| p.2.contains('@')).count();
        assert_eq!(at_sign_in(), 0, "the window closed by itself");
        let t = ok(
            &mut ctx,
            json!({"action": "open", "url": url, "browser": "edge"}),
        );
        assert!(t.contains("Your feed"), "{t}");

        // the owner closes the next one without signing in: said as that
        ok(
            &mut ctx,
            json!({"action": "owner", "url": url.replace("/home", "/login")}),
        );
        step("sign-in", 30);
        let ticket = crate::signin::ticket(None).unwrap();
        crate::desktop::on_desktop(OWNER, || close_handed(ticket.pid, ticket.born));
        let t = ok(&mut ctx, json!({"action": "signed_in", "wait_ms": 60000}));
        assert!(t.contains("did not see it signed in"), "{t}");
        assert_eq!(at_sign_in(), 0, "nothing of it is left");
    }

    #[test]
    fn a_rich_editor_is_typed_an_upload_and_a_post_are_asked_and_a_lent_window_is_read() {
        if !crate::live_test::live_desktop("web live")
            || !crate::testkit::has(crate::testkit::Need::Browser, "web live")
        {
            return;
        }
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let pid = std::process::id();
        // the test's own desktop, held for the whole test (the tidy-up ends the browser first)
        let _desk = crate::desktop::Desk::create(D).expect("the test's desktop");
        let dir = std::env::temp_dir().join(format!("clippy-web-live-{pid}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _tidy = Tidy(dir.clone());
        let page = dir.join("page.html");
        std::fs::write(&page, PAGE).unwrap();
        let url = format!("file:///{}", page.display().to_string().replace('\\', "/"));
        let mut ctx = Ctx::new(false);
        // Edge, whatever the owner's setting names (the stand-in's own page below is Edge's)
        let t = ok(
            &mut ctx,
            json!({"action": "open", "url": url, "browser": "edge"}),
        );
        assert!(t.contains("Compose"), "{t}");
        let ed = ref_on(&t, "Post text");
        let ed2 = ref_on(&t, "Second box");
        let chat = ref_on(&t, "Chat box");
        let ta = ref_on(&t, "Caption");
        let photo = ref_on(&t, "Add photo");
        let video = ref_on(&t, "Upload a video");
        let post = ref_on(&t, "button: Post]");
        let posts = ref_on(&t, "button: Posts");

        // P1: an empty rich editor is typed into; the page hears it as typing
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": ed, "value": "Hello world"}),
        );
        assert_eq!(t, "typed 11 characters");
        assert!(logged(&mut ctx, "ed input trusted true"));
        assert!(!seen(&mut ctx, "trusted false"));
        assert_eq!(holds(&mut ctx, &ed), "Hello world");
        // one with text in it: replaced
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": ed2, "value": "new words"}),
        );
        assert_eq!(t, "typed 9 characters");
        assert_eq!(holds(&mut ctx, &ed2), "new words");
        // a line break is Shift+Enter: a new line, and the chat box sends nothing
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": chat, "value": "line one\nline two"}),
        );
        assert_eq!(t, "typed 17 characters");
        assert!(logged(&mut ctx, "chat Enter shift true"));
        assert!(!seen(&mut ctx, "SENT"), "a line break sent the chat");
        assert_eq!(holds(&mut ctx, &chat), "line one line two");
        // an empty value clears it
        let t = ok(&mut ctx, json!({"action": "fill", "ref": ed2, "value": ""}));
        assert!(t.starts_with("cleared it"), "{t}");
        assert_eq!(holds(&mut ctx, &ed2), "");
        // act type goes on at the END of what is there
        let a = json!({"ref": ed, "action": "type", "text": " again", "desktop": D});
        let r = tools::call(&mut ctx, "act", a);
        assert!(!r.error, "{}", tools::text_of(&r));
        let t0 = Instant::now();
        while holds(&mut ctx, &ed) != "Hello world again" && t0.elapsed().as_secs() < 3 {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(holds(&mut ctx, &ed), "Hello world again");
        // an empty text area looks to UI Automation as a textbox role editor does (an empty
        // multiline Edit): typed too
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": ta, "value": "a caption"}),
        );
        assert_eq!(t, "typed 9 characters");
        assert!(logged(&mut ctx, "ta input trusted true"));
        // how long a post takes to type
        for n in [280usize, 2000] {
            let text: String = "abcdefghi ".repeat(n / 10);
            let t0 = Instant::now();
            let t = ok(
                &mut ctx,
                json!({"action": "fill", "ref": ed, "value": text}),
            );
            let took = t0.elapsed();
            assert_eq!(t, format!("typed {n} characters"));
            eprintln!("web live: {n} characters typed in {} ms", took.as_millis());
            assert!(took < Duration::from_secs(30), "{n}: {took:?}");
        }

        // P3: Post asks the owner (the test's no), with what goes out; nothing is posted
        let (t, e) = go(&mut ctx, json!({"action": "click", "ref": post}));
        assert!(e && t.contains("asked (test): Post this as you"), "{t}");
        assert!(t.contains("\"Post\" - Post test"), "{t}");
        assert!(
            t.contains("\"a caption\""),
            "what goes out: the nearest filled box's own text: {t}"
        );
        assert!(!seen(&mut ctx, "POSTED"), "the Post button heard the press");
        // a tab named Posts is pressed as asked
        let t = ok(&mut ctx, json!({"action": "click", "ref": posts}));
        assert!(!t.contains("asked"), "{t}");
        assert!(logged(&mut ctx, "posts tab"));

        // P2: a missing file is refused before anything is asked or pressed
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": dir.join("gone.jpg").display().to_string()}),
        );
        assert!(
            e && t.contains("no such file") && !t.contains("asked"),
            "{t}"
        );
        // the owner's no: nothing is pressed
        let no = dir.join(format!("no-{pid}.jpg"));
        std::fs::write(&no, b"12345").unwrap();
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": no.display().to_string()}),
        );
        assert!(e && t.contains("asked (test): Upload this file"), "{t}");
        assert!(t.contains(&format!("no-{pid}.jpg (5 bytes) from")), "{t}");
        assert!(!seen(&mut ctx, "f files"), "a no pressed the picker");
        // P7: the picker opened by hand takes no name and no Open; its Cancel works
        hand_route_is_refused(&mut ctx, &photo, &no);
        assert!(
            !seen(&mut ctx, "f files"),
            "a file reached the page by hand"
        );
        let save = ref_on(
            &ok(&mut ctx, json!({"action": "read"})),
            "button: Save copy",
        );
        save_dialog_is_not_the_picker(&mut ctx, &save);
        // the owner's yes: the page's change event names the file
        let yes = format!("yes-{pid}");
        crate::gate::TEST_YES_FOR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(yes.clone());
        let one = dir.join(format!("{yes}-a.jpg"));
        let two = dir.join(format!("{yes}-b.jpg"));
        std::fs::write(&one, b"12345").unwrap();
        std::fs::write(&two, b"123").unwrap();
        let t0 = Instant::now();
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": one.display().to_string()}),
        );
        assert!(!e, "{t}");
        eprintln!("web live: one upload in {} ms", t0.elapsed().as_millis());
        assert!(t.starts_with(&format!("Chose {yes}-a.jpg")), "{t}");
        assert!(logged(&mut ctx, &format!("f files {yes}-a.jpg 5")));
        // several, through a button that opens a hidden picker
        let t = ok(
            &mut ctx,
            json!({"action": "upload", "ref": video, "files": [one.display().to_string(), two.display().to_string()]}),
        );
        assert!(t.contains("Chose"), "{t}");
        assert!(logged(&mut ctx, &format!("{yes}-b.jpg 3")), "several files");
        // a control that opens no picker: said, and no dialog is left
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": posts, "file": one.display().to_string()}),
        );
        assert!(e && t.contains("opened no file dialog"), "{t}");
        let (hwnd, bpid) = crate::desktop::on_desktop(D, || {
            let w = window_here(&private::scan()).expect("the browser's window");
            (w.hwnd, w.pid)
        })
        .unwrap();
        let tree = browser_tree(bpid);
        let left = crate::desktop::on_desktop(D, || dialogs_of(&tree)).unwrap();
        assert!(left.is_empty(), "a file dialog was left open: {left:?}");

        // P4: the browser taken as the owner's own (a test's stand-in for their profile)
        let win = crate::util::hwnd_hex(hwnd);
        let owners = || {
            crate::private::TEST_OWNERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        owners().push((bpid, tree.clone(), false));
        let (t, e) = go(&mut ctx, json!({"action": "read", "window": win}));
        assert!(e && t.contains("private"), "not lent: {t}");
        owners()[0].2 = true;
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        assert!(t.contains("Compose"), "lent: {t}");
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "window": win, "ref": ed, "value": "from the lent window"}),
        );
        assert_eq!(t, "typed 20 characters");
        // B4: a tab of the lent browser at one of the browser's own pages (here its version
        // page, gone to by the test, not a tool) is neither read, nor pictured, nor used
        let gone_to = crate::desktop::on_desktop(D, || -> Result<(), String> {
            let u = Uia::new()?;
            let w = window_here(&private::scan())?;
            go_settled(&u, &w, "edge://version")
        })
        .unwrap();
        gone_to.expect("the lent browser at its own page");
        for (tool, a) in [
            ("web", json!({"action": "read", "window": win})),
            ("web", json!({"action": "more", "window": win})),
            ("web", json!({"action": "back", "window": win})),
            ("ui_tree", json!({"window": win})),
            ("find_elements", json!({"window": win, "type": "Document"})),
            ("screenshot", json!({"window": win})),
        ] {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(&mut ctx, tool, a.clone());
            let t = tools::text_of(&r);
            assert!(
                r.error && t.contains("own pages") && t.contains(&win),
                "{tool} {a}: {t}"
            );
        }
        // clippy's own browser (not lent) reads its own pages as before
        owners()[0].2 = false;
        owners().clear();
        let t = ok(&mut ctx, json!({"action": "read"}));
        assert!(t.contains("edge://version"), "own: {t}");
        let t = ok(&mut ctx, json!({"action": "back"}));
        assert!(t.contains("Compose"), "back: {t}");
        owners().push((bpid, tree.clone(), true));
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        let ed = ref_on(&t, "Post text");
        // W1: the lent window is never closed, moved or brought forward, its process never
        // ended, and no key that closes it or a tab of it reaches it
        for (tool, a) in [
            ("window", json!({"window": win, "action": "close"})),
            ("window", json!({"window": win, "action": "minimize"})),
            (
                "window",
                json!({"window": win, "action": "move", "rect": [0, 0, 800, 600]}),
            ),
            ("apps", json!({"action": "close", "app": bpid})),
            ("apps", json!({"action": "stop", "app": bpid})),
            (
                "act",
                json!({"ref": ed, "action": "keys", "keys": ["ctrl+w"]}),
            ),
            (
                "act",
                json!({"ref": ed, "action": "keys", "keys": ["Alt+F4"]}),
            ),
            (
                "input",
                json!({"window": win, "action": "keys", "keys": ["ctrl+shift+t"]}),
            ),
        ] {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(&mut ctx, tool, a.clone());
            let t = tools::text_of(&r);
            assert!(r.error && t == crate::grant::THEIRS, "{tool} {a}: {t}");
        }
        // shown again when it is minimized, its place kept; never closed or moved (above)
        crate::desktop::on_desktop(D, || {
            use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindow};
            let h = HWND(crate::win::parse_hwnd(&win).unwrap() as *mut _);
            // SAFETY: the test's own browser window.
            let _ = unsafe { ShowWindow(h, SW_SHOWMINNOACTIVE) };
        });
        let r = tools::call(
            &mut ctx,
            "window",
            json!({"window": win, "action": "restore", "desktop": D}),
        );
        let t = tools::text_of(&r);
        assert!(!r.error && t.contains("shown above the others"), "{t}");
        let back = crate::desktop::on_desktop(D, || {
            use windows::Win32::UI::WindowsAndMessaging::IsIconic;
            let h = HWND(crate::win::parse_hwnd(&win).unwrap() as *mut _);
            // SAFETY: a query on the test's own window.
            !unsafe { IsIconic(h) }.as_bool()
        });
        assert_eq!(back, Some(true));
        let alive = crate::desktop::on_desktop(D, || window_here(&private::scan()).is_ok());
        assert_eq!(alive, Some(true), "the lent browser is still there");
        for action in ["close", "close_tab"] {
            let (t, e) = go(&mut ctx, json!({"action": action, "window": win}));
            assert!(e && t.contains("never closes"), "{action}: {t}");
        }
        // the loan over: the owner's again
        owners().iter_mut().for_each(|o| o.2 = false);
        let (t, e) = go(&mut ctx, json!({"action": "read", "window": win}));
        assert!(e && !t.contains("Compose"), "no longer lent: {t}");
        owners().clear();

        // W2: a drag from another window into the page is refused; one inside the page is not
        drag_from_another_window_is_refused(&mut ctx, hwnd);
        // W1: the developer tools: their keys refused, and once opened (by the test, not a
        // tool) every tool refuses them
        devtools_are_refused(&mut ctx, hwnd, &ed);

        // what a Chromium window does with keys while another window of its desktop is active
        probe_background_keys(&mut ctx, hwnd, &ed, &chat);
        let t = ok(&mut ctx, json!({"action": "close"}));
        assert!(t.contains("closed"), "{t}");
    }

    /// Chrome as clippy's browser (`browser=chrome`), then lent as the owner's: read, fill,
    /// click, back, reload and tabs work in it as in Edge; its closing and DevTools keys and
    /// its tab's Close are refused; its own pages (chrome://) are neither read nor pictured.
    #[test]
    fn chrome_is_driven_own_and_lent_as_edge_is() {
        if !crate::live_test::live_desktop("web chrome live") {
            return;
        }
        let Ok(chrome) = crate::browser::parse("chrome") else {
            eprintln!("web chrome live: skipped (Chrome is not installed)");
            return;
        };
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let pid = std::process::id();
        let _desk = crate::desktop::Desk::create(D).expect("the test's desktop");
        let dir = std::env::temp_dir().join(format!("clippy-web-chrome-{pid}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _tidy = Tidy(dir.clone());
        let file = |name: &str| {
            format!(
                "file:///{}",
                dir.join(name).display().to_string().replace('\\', "/")
            )
        };
        std::fs::write(
            dir.join("one.html"),
            "<!doctype html><title>One</title><h1>Page one</h1><input aria-label=\"Name\"><a href=\"two.html\">To two</a>",
        )
        .unwrap();
        std::fs::write(
            dir.join("two.html"),
            "<!doctype html><title>Two</title><h1>Page two</h1>",
        )
        .unwrap();
        let mut ctx = Ctx::new(false);
        let t = ok(
            &mut ctx,
            json!({"action": "open", "url": file("one.html"), "browser": "chrome"}),
        );
        assert!(t.contains("Page one"), "{t}");
        // F9: a path is the owner's to choose, never a call's
        let (t, e) = go(
            &mut ctx,
            json!({"action": "open", "url": file("two.html"), "browser": chrome.path.display().to_string()}),
        );
        assert!(e && t.contains("owner's choice"), "{t}");
        // F10: no address bar found: the address goes to the running browser, as a new tab
        NO_BAR_TEST.store(true, std::sync::atomic::Ordering::Relaxed);
        let (t, e) = go(&mut ctx, json!({"action": "open", "url": file("two.html")}));
        NO_BAR_TEST.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(!e && t.contains("Page two"), "handed over: {t}");
        let t = ok(&mut ctx, json!({"action": "tabs"}));
        assert!(t.starts_with("2 tab(s)"), "a new tab: {t}");
        let t = ok(&mut ctx, json!({"action": "close_tab"}));
        assert!(t.contains("Page one"), "{t}");
        let (hwnd, bpid) = crate::desktop::on_desktop(D, || {
            let w = window_here(&private::scan()).expect("Chrome's window");
            (w.hwnd, w.pid)
        })
        .unwrap();
        let exe = private::image_path(bpid)
            .unwrap_or_default()
            .to_ascii_lowercase();
        assert!(
            exe == chrome.path.to_string_lossy().to_ascii_lowercase(),
            "{exe} is not {}",
            chrome.path.display()
        );
        // lent: the owner's own browser (a test's stand-in for their profile)
        let tree = browser_tree(bpid);
        let owners = || {
            crate::private::TEST_OWNERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        owners().push((bpid, tree.clone(), true));
        let win = crate::util::hwnd_hex(hwnd);
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        assert!(t.contains("Page one"), "lent: {t}");
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "window": win, "ref": ref_on(&t, "Name"), "value": "x"}),
        );
        assert!(!t.is_empty(), "{t}");
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        let t = ok(
            &mut ctx,
            json!({"action": "click", "window": win, "ref": ref_on(&t, "To two")}),
        );
        assert!(t.contains("Page two"), "click: {t}");
        let t = ok(&mut ctx, json!({"action": "back", "window": win}));
        assert!(t.contains("Page one"), "back: {t}");
        let t = ok(&mut ctx, json!({"action": "reload", "window": win}));
        assert!(t.contains("Page one"), "reload: {t}");
        let t = ok(&mut ctx, json!({"action": "tabs", "window": win}));
        assert!(t.starts_with("1 tab(s)"), "tabs: {t}");
        let (t, e) = go(&mut ctx, json!({"action": "close_tab", "window": win}));
        assert!(e && t.contains("never closes"), "{t}");
        for (keys, want) in [
            ("ctrl+w", crate::grant::THEIRS),
            ("ctrl+shift+q", crate::grant::THEIRS),
            ("Alt+F4", crate::grant::THEIRS),
            ("f12", crate::gate::DEVTOOLS),
            ("ctrl+shift+i", crate::gate::DEVTOOLS),
        ] {
            let a = json!({"window": win, "action": "keys", "keys": [keys], "desktop": D});
            let r = tools::call(&mut ctx, "input", a);
            let t = tools::text_of(&r);
            assert!(r.error && t == want, "{keys}: {t}");
        }
        // R6: a wait for text in the lent window, which goes to one of the browser's own pages
        // while it waits, says why it stopped (as built: "didn't appear" at its timeout)
        let waiter = std::thread::spawn({
            let win = win.clone();
            move || {
                let mut c = Ctx::new(false);
                let a = json!({"text": "Nothing like this", "in": win, "timeout_ms": 9000, "desktop": D});
                let t0 = Instant::now();
                let r = tools::call(&mut c, "wait_for", a);
                (r.error, tools::text_of(&r), t0.elapsed())
            }
        });
        std::thread::sleep(Duration::from_millis(1500));
        // its own page, gone to by the test (not a tool)
        let gone_to = crate::desktop::on_desktop(D, || -> Result<(), String> {
            let u = Uia::new()?;
            let w = window_here(&private::scan())?;
            go_settled(&u, &w, "chrome://version")
        })
        .unwrap();
        gone_to.expect("Chrome at its own page");
        let (e, t, took) = waiter.join().unwrap();
        assert!(
            e && t.contains("own pages") && took < Duration::from_secs(8),
            "R6 ({took:?}): {t}"
        );
        // F2: private everywhere while it is there (one place decides: the private scan)
        for (tool, a) in [
            ("web", json!({"action": "read", "window": win})),
            ("ui_tree", json!({"window": win})),
            ("screenshot", json!({"window": win})),
            ("ocr", json!({"window": win})),
            ("find_elements", json!({"window": win, "type": "Document"})),
            (
                "wait_for",
                json!({"element": "Version", "in": win, "timeout_ms": 1000}),
            ),
            (
                "wait_for",
                json!({"text": "Version", "in": win, "timeout_ms": 1000}),
            ),
        ] {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(&mut ctx, tool, a.clone());
            let t = tools::text_of(&r);
            // R2: the refusal names the window that is there
            assert!(
                r.error && t.contains("own pages") && t.contains(&win),
                "{tool} {a}: {t}"
            );
        }
        // R3: walled for a call from any desktop (here: the test's own thread, not on the
        // browser's desktop)
        assert_ne!(crate::desktop::thread_desktop().as_deref(), Some(D));
        let p = private::scan();
        assert!(
            p.has(bpid) && p.own_page.contains(&bpid) && !p.granted.contains(&bpid),
            "walled in the scan"
        );
        // `open` still takes it (a new tab, needing the window in front: not here)
        let (t, e) = go(
            &mut ctx,
            json!({"action": "open", "window": win, "url": file("one.html")}),
        );
        assert!(e && t.contains("in front"), "open: {t}");
        owners().clear();
        // clippy's own Chrome goes on reading its own pages
        let t = ok(&mut ctx, json!({"action": "read"}));
        assert!(t.contains("chrome://version"), "own: {t}");
        // R2: a second window on the new-tab page leaves the browser lent; at the browser's
        // settings it keeps the whole browser private, and the refusal names that window
        let back = crate::desktop::on_desktop(D, || -> Result<(), String> {
            let u = Uia::new()?;
            let w = window_here(&private::scan())?;
            go_settled(&u, &w, &file("one.html"))
        })
        .unwrap();
        back.expect("Chrome back at a web page");
        // a second window, handed to the running Chrome by the same program on its desktop
        let r = tools::call(
            &mut ctx,
            "launch",
            json!({"command": format!("\"{}\" --new-window chrome://newtab", chrome.path.display()), "desktop": D}),
        );
        let launched = tools::text_of(&r);
        let t0 = Instant::now();
        let second = loop {
            let tree = browser_tree(bpid);
            let seen = crate::desktop::on_desktop(D, || {
                win::browser_windows_here()
                    .into_iter()
                    .map(|(h, pid)| {
                        let hw = HWND(h as *mut _);
                        (h, pid, win::page_rect(hw).is_some(), win::text_of(hw))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap();
            if let Some((h, ..)) = seen
                .iter()
                .find(|(h, pid, page, _)| *h != hwnd && tree.contains(pid) && *page)
            {
                break *h;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(8),
                "no second window: launch said {launched}; windows {seen:?}"
            );
            std::thread::sleep(Duration::from_millis(200));
        };
        let second_hex = crate::util::hwnd_hex(second);
        let at_newtab = crate::desktop::on_desktop(D, || -> Result<String, String> {
            let u = Uia::new()?;
            let w = win::resolve(&json!(second_hex), &private::Private::default())?;
            settle(&u, w.h(), None, Duration::from_secs(6)).map(|d| d.value.unwrap_or_default())
        })
        .unwrap()
        .expect("the second window's page");
        assert!(crate::gate::start_page(&at_newtab), "{at_newtab}");
        owners().push((bpid, browser_tree(bpid), true));
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        assert!(
            t.contains("Page one"),
            "a window on New Tab: still lent: {t}"
        );
        FRONT_TEST.store(true, std::sync::atomic::Ordering::Relaxed);
        let (t, e) = go(
            &mut ctx,
            json!({"action": "open", "window": win, "url": file("two.html")}),
        );
        FRONT_TEST.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(!e && t.contains("Page two"), "open beside New Tab: {t}");
        let gone_to = crate::desktop::on_desktop(D, || -> Result<(), String> {
            let u = Uia::new()?;
            let w = win::resolve(&json!(second_hex), &private::Private::default())?;
            go_settled(&u, &w, "chrome://settings")
        })
        .unwrap();
        gone_to.expect("the second window at the settings");
        for a in [
            json!({"action": "read", "window": win}),
            json!({"action": "open", "window": win, "url": file("one.html")}),
        ] {
            let (t, e) = go(&mut ctx, a.clone());
            assert!(
                e && t.contains("own pages") && t.contains(&second_hex) && !t.contains(&win),
                "{a}: {t}"
            );
        }
        owners().clear();
        // F8: a second of clippy's browsers (one `launch` started): named, neither driven
        let r = tools::call(
            &mut ctx,
            "launch",
            json!({"command": format!("msedge.exe {}", file("two.html")), "desktop": D}),
        );
        assert!(!r.error, "{}", tools::text_of(&r));
        for action in ["read", "close"] {
            let (t, e) = go(&mut ctx, json!({"action": action}));
            assert!(
                e && t.contains("more than one of clippy's browsers"),
                "{action}: {t}"
            );
        }
        let t = ok(&mut ctx, json!({"action": "close", "everywhere": true}));
        assert!(t.contains("closed"), "{t}");
        assert!(browser_procs().is_empty(), "both ended");
    }

    /// Firefox as clippy's browser (`browser=firefox`: an installed one, or the unpacked copy
    /// CLIPPY_TEST_FIREFOX names), then lent as the owner's: every web action works in it as in
    /// Chrome and Edge (a rich editor and a caption typed, an upload through Firefox's own file
    /// dialog, links, back, reload, a new tab, tabs), its first start shows only the page asked
    /// for, its own pages (about:logins, about:preferences, ...) are walled when lent and its
    /// new-tab page is not, its closing and DevTools keys are refused, and the owner's line
    /// (`web action=owner`, started here on the test's hidden desktop) loads the page.
    #[test]
    fn firefox_is_driven_own_and_lent_as_chrome_is() {
        if !crate::live_test::live_desktop("web firefox live") {
            return;
        }
        // a CI runner's Firefox starts too slowly for the tools' wait (12 s, and over the limit
        // on some runs): there it runs only when named
        if std::env::var_os("CI").is_some() && std::env::var_os("CLIPPY_TEST_FIREFOX").is_none() {
            eprintln!("web firefox live: skipped on CI (set CLIPPY_TEST_FIREFOX to run it)");
            return;
        }
        let Ok(ff) = crate::browser::parse("firefox") else {
            eprintln!(
                "web firefox live: skipped (no Firefox: install one, or name an unpacked copy's firefox.exe in CLIPPY_TEST_FIREFOX)"
            );
            return;
        };
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let pid = std::process::id();
        let desk = crate::desktop::Desk::create(D).expect("the test's desktop");
        let dir = std::env::temp_dir().join(format!("clippy-web-firefox-{pid}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _tidy = Tidy(dir.clone());
        let file = |name: &str| {
            format!(
                "file:///{}",
                dir.join(name).display().to_string().replace('\\', "/")
            )
        };
        std::fs::write(dir.join("page.html"), PAGE).unwrap();
        std::fs::write(
            dir.join("one.html"),
            "<!doctype html><title>One</title><h1>Page one</h1><input aria-label=\"Name\"><a href=\"two.html\">To two</a> <a href=\"two.html\" target=\"_blank\">Two in a new tab</a>",
        )
        .unwrap();
        std::fs::write(
            dir.join("two.html"),
            "<!doctype html><title>Two</title><h1>Page two</h1>",
        )
        .unwrap();
        let mut ctx = Ctx::new(false);
        let t0 = Instant::now();
        let t = ok(
            &mut ctx,
            json!({"action": "open", "url": file("page.html"), "browser": "firefox"}),
        );
        eprintln!(
            "web firefox live: cold open {} ms",
            t0.elapsed().as_millis()
        );
        assert!(t.contains("Compose"), "{t}");
        let (hwnd, bpid) = crate::desktop::on_desktop(D, || {
            let w = window_here(&private::scan()).expect("Firefox's window");
            (w.hwnd, w.pid)
        })
        .unwrap();
        let exe = private::image_path(bpid)
            .unwrap_or_default()
            .to_ascii_lowercase();
        assert_eq!(exe, ff.path.to_string_lossy().to_ascii_lowercase());
        // its first start shows the page asked for and nothing else (no welcome, privacy
        // notice or what's new tab)
        let t = ok(&mut ctx, json!({"action": "tabs"}));
        assert!(t.starts_with("1 tab(s)"), "a first start: {t}");
        let t = ok(&mut ctx, json!({"action": "read"}));
        let ed = ref_on(&t, "Post text");
        let ta = ref_on(&t, "Caption");
        let photo = ref_on(&t, "Add photo");
        let video = ref_on(&t, "Upload a video");
        let post = ref_on(&t, "button: Post]");
        let posts = ref_on(&t, "button: Posts");
        // a rich editor and a caption are typed into, as a person types
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": ed, "value": "Hello world"}),
        );
        assert_eq!(t, "typed 11 characters");
        if !logged(&mut ctx, "ed input trusted true") {
            panic!("the page: {}", ok(&mut ctx, json!({"action": "read"})));
        }
        assert!(!seen(&mut ctx, "trusted false"));
        assert_eq!(holds(&mut ctx, &ed), "Hello world");
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "ref": ta, "value": "a caption"}),
        );
        assert_eq!(t, "typed 9 characters");
        assert!(logged(&mut ctx, "ta input trusted true"));
        // Post asks the owner (the test's no); a tab named Posts is pressed
        let (t, e) = go(&mut ctx, json!({"action": "click", "ref": post}));
        assert!(e && t.contains("asked (test): Post this as you"), "{t}");
        assert!(!seen(&mut ctx, "POSTED"), "the Post button heard the press");
        let t = ok(&mut ctx, json!({"action": "click", "ref": posts}));
        assert!(!t.contains("asked"), "{t}");
        assert!(logged(&mut ctx, "posts tab"));
        // uploads: a missing file and the owner's no are refused, nothing pressed
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": dir.join("gone.jpg").display().to_string()}),
        );
        assert!(e && t.contains("no such file"), "{t}");
        let no = dir.join(format!("no-{pid}.jpg"));
        std::fs::write(&no, b"12345").unwrap();
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": no.display().to_string()}),
        );
        assert!(e && t.contains("asked (test): Upload this file"), "{t}");
        assert!(!seen(&mut ctx, "f files"), "a no pressed the picker");
        // Firefox's file dialog, opened by hand, takes no name and no Open; Cancel works
        hand_route_is_refused(&mut ctx, &photo, &no);
        assert!(
            !seen(&mut ctx, "f files"),
            "a file reached the page by hand"
        );
        // the owner's yes: through Firefox's file dialog, one file, then two
        let yes = format!("yes-{pid}");
        crate::gate::TEST_YES_FOR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(yes.clone());
        let one = dir.join(format!("{yes}-a.jpg"));
        let two = dir.join(format!("{yes}-b.jpg"));
        std::fs::write(&one, b"12345").unwrap();
        std::fs::write(&two, b"123").unwrap();
        let t = ok(
            &mut ctx,
            json!({"action": "upload", "ref": photo, "file": one.display().to_string()}),
        );
        assert!(t.starts_with(&format!("Chose {yes}-a.jpg")), "{t}");
        assert!(logged(&mut ctx, &format!("f files {yes}-a.jpg 5")));
        let t = ok(
            &mut ctx,
            json!({"action": "upload", "ref": video, "files": [one.display().to_string(), two.display().to_string()]}),
        );
        assert!(t.contains("Chose"), "{t}");
        assert!(logged(&mut ctx, &format!("{yes}-b.jpg 3")), "several files");
        let (t, e) = go(
            &mut ctx,
            json!({"action": "upload", "ref": posts, "file": one.display().to_string()}),
        );
        assert!(e && t.contains("opened no file dialog"), "{t}");
        let left = crate::desktop::on_desktop(D, || dialogs_of(&browser_tree(bpid))).unwrap();
        assert!(left.is_empty(), "a file dialog was left open: {left:?}");
        // warm open, a link, back, reload
        let t0 = Instant::now();
        let t = ok(&mut ctx, json!({"action": "open", "url": file("one.html")}));
        eprintln!(
            "web firefox live: warm open {} ms",
            t0.elapsed().as_millis()
        );
        assert!(t.contains("Page one"), "{t}");
        let t = ok(
            &mut ctx,
            json!({"action": "click", "ref": ref_on(&t, "[To two]")}),
        );
        assert!(t.contains("Page two"), "link: {t}");
        let t = ok(&mut ctx, json!({"action": "back"}));
        assert!(t.contains("Page one"), "back: {t}");
        let t = ok(&mut ctx, json!({"action": "reload"}));
        assert!(t.contains("Page one"), "reload: {t}");
        // a link that opens a new tab: that tab is read; tabs, a tab by number, close_tab
        let t = ok(
            &mut ctx,
            json!({"action": "click", "ref": ref_on(&t, "Two in a new tab")}),
        );
        assert!(t.contains("Page two"), "the new tab is read: {t}");
        let t = ok(&mut ctx, json!({"action": "tabs"}));
        assert!(
            t.starts_with("2 tab(s)") && t.contains("2. Two  (showing)"),
            "{t}"
        );
        let t = ok(&mut ctx, json!({"action": "tab", "to": 1}));
        assert!(t.contains("Page one"), "tab 1: {t}");
        let t = ok(&mut ctx, json!({"action": "tab", "to": "Two"}));
        assert!(t.contains("Page two"), "tab Two: {t}");
        let t = ok(&mut ctx, json!({"action": "close_tab"}));
        assert!(t.contains("Page one"), "close_tab: {t}");
        // the same Firefox started again (launch puts it on the same profile folder) is not
        // started: it would only ask to close this one
        let a = json!({"command": format!("\"{}\" {}", ff.path.display(), file("two.html")), "desktop": D});
        let r = tools::call(&mut ctx, "launch", a);
        let t = tools::text_of(&r);
        assert!(r.error && t == GECKO_RUNNING, "a second Firefox: {t}");
        let t = ok(&mut ctx, json!({"action": "tabs"}));
        assert!(t.starts_with("1 tab(s)"), "{t}");
        // its picture on the hidden desktop
        let a = json!({"window": crate::util::hwnd_hex(hwnd), "desktop": D});
        let r = tools::call(&mut ctx, "screenshot", a);
        let shot = tools::text_of(&r);
        assert!(!r.error, "{shot}");
        eprintln!(
            "web firefox live: picture: {}",
            shot.lines().find(|l| l.contains("PNG")).unwrap_or(&shot)
        );

        // lent: the owner's own Firefox (a test's stand-in for their profile)
        let win = crate::util::hwnd_hex(hwnd);
        let owners = || {
            crate::private::TEST_OWNERS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        owners().push((bpid, browser_tree(bpid), true));
        let t = ok(&mut ctx, json!({"action": "read", "window": win}));
        assert!(t.contains("Page one"), "lent: {t}");
        let t = ok(
            &mut ctx,
            json!({"action": "fill", "window": win, "ref": ref_on(&t, "Name"), "value": "x"}),
        );
        assert!(!t.is_empty(), "{t}");
        // its closing and DevTools keys, and its tab's Close
        for (keys, want) in [
            ("ctrl+w", crate::grant::THEIRS),
            ("ctrl+shift+w", crate::grant::THEIRS),
            ("ctrl+shift+q", crate::grant::THEIRS),
            ("Alt+F4", crate::grant::THEIRS),
            ("ctrl+shift+n", crate::grant::THEIRS),
            ("f12", crate::gate::DEVTOOLS),
            ("ctrl+shift+i", crate::gate::DEVTOOLS),
            ("ctrl+shift+k", crate::gate::DEVTOOLS),
            ("ctrl+shift+j", crate::gate::DEVTOOLS),
            ("ctrl+alt+shift+i", crate::gate::DEVTOOLS),
        ] {
            let a = json!({"window": win, "action": "keys", "keys": [keys], "desktop": D});
            let r = tools::call(&mut ctx, "input", a);
            let t = tools::text_of(&r);
            assert!(r.error && t == want, "{keys}: {t}");
        }
        let (t, e) = go(&mut ctx, json!({"action": "close_tab", "window": win}));
        assert!(e && t.contains("never closes"), "{t}");
        // its own pages: walled, the refusal naming the window; its new-tab page is not
        let t0 = Instant::now();
        for own in [
            "about:logins",
            "about:preferences",
            "about:addons",
            "about:config",
            "about:debugging",
        ] {
            let gone_to = crate::desktop::on_desktop(D, || -> Result<(), String> {
                let u = Uia::new()?;
                let w = win::resolve(&json!(win), &private::Private::default())?;
                super::go(&u, &w, own)
            })
            .unwrap();
            gone_to.unwrap_or_else(|e| panic!("Firefox to {own}: {e}"));
            // walled as soon as the window shows it (about:debugging is the developer tools'
            // own page, no page clippy reads: its address bar says where it is)
            let t1 = Instant::now();
            loop {
                let at = crate::desktop::on_desktop(D, || -> Vec<String> {
                    Uia::new()
                        .and_then(|u| {
                            Ok(u.shown_addresses(
                                &u.window(HWND(hwnd as *mut _))?,
                                HWND(hwnd as *mut _),
                            ))
                        })
                        .unwrap_or_default()
                })
                .unwrap_or_default();
                if at.iter().any(|a| a.starts_with(own)) && private::scan().own_page.contains(&bpid)
                {
                    break;
                }
                assert!(
                    t1.elapsed() < Duration::from_secs(12),
                    "{own}: not walled (shows {at:?})"
                );
                std::thread::sleep(Duration::from_millis(200));
            }
            for (tool, a) in [
                ("web", json!({"action": "read", "window": win})),
                ("ui_tree", json!({"window": win})),
                ("find_elements", json!({"window": win, "type": "Document"})),
                ("screenshot", json!({"window": win})),
                ("ocr", json!({"window": win})),
                (
                    "wait_for",
                    json!({"text": "Nothing like this", "in": win, "timeout_ms": 1000}),
                ),
            ] {
                let mut a = a;
                a["desktop"] = json!(D);
                let t2 = Instant::now();
                let r = tools::call(&mut ctx, tool, a.clone());
                let t = tools::text_of(&r);
                assert!(
                    r.error && t.contains("own pages") && t.contains(&win),
                    "{own}: {tool} {a}: {t}"
                );
                if t2.elapsed() > Duration::from_millis(1500) {
                    eprintln!(
                        "web firefox live: {own} {tool} {} ms",
                        t2.elapsed().as_millis()
                    );
                }
            }
            eprintln!(
                "web firefox live: {own} walled at {} ms",
                t0.elapsed().as_millis()
            );
        }
        for start in ["about:newtab", "about:home"] {
            let gone_to = crate::desktop::on_desktop(D, || -> Result<(), String> {
                let u = Uia::new()?;
                let w = win::resolve(&json!(win), &private::Private::default())?;
                go_settled(&u, &w, start)
            })
            .unwrap();
            gone_to.unwrap_or_else(|e| panic!("Firefox at {start}: {e}"));
            let p = crate::desktop::on_desktop(D, private::scan).unwrap();
            assert!(
                p.granted.contains(&bpid) && !p.has(bpid),
                "{start}: the browser stays lent"
            );
            let r = tools::call(&mut ctx, "ui_tree", json!({"window": win, "desktop": D}));
            assert!(!r.error, "{start}: {}", tools::text_of(&r));
        }
        owners().clear();
        // clippy's own Firefox reads its own pages
        let t = ok(&mut ctx, json!({"action": "open", "url": file("two.html")}));
        assert!(t.contains("Page two"), "{t}");
        let t = ok(&mut ctx, json!({"action": "close"}));
        assert!(t.contains("closed"), "{t}");
        assert!(browser_procs().is_empty(), "ended");
        // the owner's line (`web action=owner`), started on this hidden desktop: Firefox takes
        // the address before the mark and loads it
        let folder = profile_of_key(&ff.key);
        let line = owner_line(
            private::Family::Gecko,
            &ff.path.display().to_string(),
            &file("two.html"),
            &folder,
        )
        .unwrap();
        assert_eq!(private::launch_refusal_in(&line, None), None, "{line}");
        crate::browser::prepare_gecko(std::path::Path::new(&folder)).unwrap();
        desk.launch(&line, None).expect("the owner's line");
        // Firefox's launcher process starts the browser as a process of its own and ends: the
        // browser is the one on clippy's profile folder
        let t0 = Instant::now();
        let (shown, main) = loop {
            let main = browser_procs().first().map(|(p, ..)| *p);
            let at = main.and_then(|m| {
                crate::desktop::on_desktop(D, || -> Option<String> {
                    let u = Uia::new().ok()?;
                    let h = win::browser_windows_here()
                        .into_iter()
                        .find(|(_, p)| *p == m)?
                        .0;
                    let root = u.window(HWND(h as *mut _)).ok()?;
                    u.page_doc(&root, None).and_then(|d| d.value)
                })
                .flatten()
            });
            if let Some(u) = at.as_ref().filter(|u| u.ends_with("two.html")) {
                break (u.clone(), main);
            }
            // a cold start of Firefox took 12 s on a CI runner: room for a second one
            if t0.elapsed() > Duration::from_secs(60) {
                break (at.unwrap_or_default(), main);
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        // the browser keeps the mark, so it is the owner's (private) while it is on their screen
        let marked = main.and_then(private::command_line).unwrap_or_default();
        let label = main.map(|m| private::scan().label(m).to_string());
        crate::desktop::on_desktop(D, || end_browser(&browser_pids(), &private::scan()));
        assert!(
            shown.ends_with("two.html"),
            "the owner's line loaded {shown:?}: {line}"
        );
        assert!(
            marked.contains(private::HANDED_SWITCH),
            "the browser lost the mark: {marked}"
        );
        assert_eq!(label.as_deref(), Some(private::HANDED), "{marked}");
        assert!(browser_procs().is_empty(), "the owner's line ended");
    }

    /// The browser's file dialogs opened since `before`, waited for (5 s), front first.
    fn new_dialog(ctx: &mut Ctx, before: &[isize]) -> isize {
        let _ = ctx;
        let t0 = Instant::now();
        loop {
            let now = crate::desktop::on_desktop(D, || {
                let w = window_here(&private::scan()).expect("the browser's window");
                dialogs_of(&browser_tree(w.pid))
            })
            .unwrap();
            if let Some(d) = now.into_iter().find(|d| !before.contains(d)) {
                return d;
            }
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "no file dialog opened"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn dialogs_now() -> Vec<isize> {
        crate::desktop::on_desktop(D, || {
            let w = window_here(&private::scan()).expect("the browser's window");
            dialogs_of(&browser_tree(w.pid))
        })
        .unwrap()
    }

    /// The old way round the upload question: the page's control pressed with act, then the
    /// dialog's File name box filled, Enter, Open. Each is refused with the one sentence; Cancel
    /// is pressed and the dialog goes.
    fn hand_route_is_refused(ctx: &mut Ctx, control: &str, file: &std::path::Path) {
        let before = dialogs_now();
        let a = json!({"ref": control, "action": "click", "desktop": D});
        let r = tools::call(ctx, "act", a);
        assert!(!r.error, "the page's control: {}", tools::text_of(&r));
        let dlg = new_dialog(ctx, &before);
        // fails closed: the picker from the moment it appears, before its boxes are built
        let (early, had_box) = crate::desktop::on_desktop(D, || {
            let h = HWND(dlg as *mut _);
            let had = crate::hinput::dialog_box(h, 1148).is_some();
            (crate::tools::run::file_picker(h), had)
        })
        .unwrap();
        eprintln!("web live: the picker at once: {early} (its File name box there yet: {had_box})");
        assert!(early, "a browser's dialog with no box yet is the picker");
        let picker = crate::desktop::on_desktop(D, || {
            let h = HWND(dlg as *mut _);
            // the box is there once the dialog has built itself
            let t0 = Instant::now();
            while crate::hinput::dialog_box(h, 1148).is_none() && t0.elapsed().as_secs() < 10 {
                std::thread::sleep(Duration::from_millis(100));
            }
            crate::tools::run::file_picker(h)
        })
        .unwrap();
        assert!(picker, "the Open dialog is a browser's file picker");
        let win = crate::util::hwnd_hex(dlg);
        let path = file.display().to_string();
        for (what, a) in [
            (
                "set_value",
                json!({"window": win, "automation_id": "1148", "action": "set_value", "value": path}),
            ),
            (
                "type",
                json!({"window": win, "automation_id": "1148", "action": "type", "text": path}),
            ),
            (
                "Enter",
                json!({"window": win, "automation_id": "1148", "action": "keys", "keys": ["enter"]}),
            ),
            (
                "Alt+O",
                json!({"window": win, "automation_id": "1148", "action": "keys", "keys": ["alt+o"]}),
            ),
            (
                "Open",
                json!({"window": win, "automation_id": "1", "action": "click"}),
            ),
        ] {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(ctx, "act", a);
            let t = tools::text_of(&r);
            assert!(r.error && t == crate::gate::PICKER, "{what}: {t}");
        }
        let a = json!({"window": win, "name": "Cancel", "type": "Button", "action": "click", "desktop": D});
        let r = tools::call(ctx, "act", a);
        if r.error {
            let f = json!({"window": win, "automation_id": "2", "desktop": D});
            let found = tools::text_of(&tools::call(ctx, "find_elements", f));
            let f = json!({"window": win, "name": "Cancel", "desktop": D});
            let named = tools::text_of(&tools::call(ctx, "find_elements", f));
            panic!(
                "Cancel: {}\nid 2: {found}\nnamed: {named}",
                tools::text_of(&r)
            );
        }
        let t0 = Instant::now();
        while dialogs_now().contains(&dlg) {
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "Cancel left the dialog"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A Save dialog of the browser (the page's own Save copy) is not the picker: tools work on
    /// it as before. Its File name box ids are printed.
    fn save_dialog_is_not_the_picker(ctx: &mut Ctx, save: &str) {
        let before = dialogs_now();
        let a = json!({"ref": save, "action": "click", "desktop": D});
        let r = tools::call(ctx, "act", a);
        assert!(!r.error, "Save copy: {}", tools::text_of(&r));
        let dlg = new_dialog(ctx, &before);
        let (open_box, save_box, picker) = crate::desktop::on_desktop(D, || {
            let h = HWND(dlg as *mut _);
            let t0 = Instant::now();
            while crate::hinput::dialog_box(h, 1001).is_none()
                && crate::hinput::dialog_box(h, 1148).is_none()
                && t0.elapsed().as_secs() < 10
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            (
                crate::hinput::dialog_box(h, 1148).is_some(),
                crate::hinput::dialog_box(h, 1001).is_some(),
                crate::tools::run::file_picker(h),
            )
        })
        .unwrap();
        eprintln!("web live: Save dialog: box 1148 {open_box}, box 1001 {save_box}");
        assert!(!picker, "a Save dialog is not the picker");
        let win = crate::util::hwnd_hex(dlg);
        let a = json!({"window": win, "automation_id": "1001", "action": "read", "desktop": D});
        let r = tools::call(ctx, "act", a);
        assert!(!r.error, "the Save dialog reads: {}", tools::text_of(&r));
        crate::desktop::on_desktop(D, || crate::hinput::post_close(HWND(dlg as *mut _)))
            .unwrap()
            .unwrap();
        let t0 = Instant::now();
        while dialogs_now().contains(&dlg) {
            assert!(
                t0.elapsed() < Duration::from_secs(5),
                "the Save dialog stayed"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// A point in window `h` that this desktop shows as that window's (nothing above it),
    /// looked for on a grid inside its rect.
    fn point_of(h: isize, avoid: Option<isize>) -> Option<(i32, i32)> {
        crate::desktop::on_desktop(D, || {
            let r = win::outer_of(HWND(h as *mut _));
            let (w, ht) = (r.r - r.l, r.b - r.t);
            for fy in [0.5f32, 0.75, 0.9, 0.3] {
                for fx in [0.5f32, 0.8, 0.2, 0.9] {
                    let (x, y) = (r.l + (w as f32 * fx) as i32, r.t + (ht as f32 * fy) as i32);
                    let at = win::window_at(x, y).0 as isize;
                    if at == h && avoid.is_none_or(|a| a != at) {
                        return Some((x, y));
                    }
                }
            }
            None
        })
        .flatten()
    }

    fn drag_from_another_window_is_refused(ctx: &mut Ctx, browser: isize) {
        let tw = crate::testkit::TestWindow::open("clippy drag source", Some(D), 0);
        let from = point_of(tw.main, None);
        let to = point_of(browser, Some(tw.main));
        let (Some(from), Some(to)) = (from, to) else {
            eprintln!("web live: drag not tried: no free point (from {from:?}, to {to:?})");
            return;
        };
        let a = json!({"action": "drag", "x": from.0, "y": from.1, "to_x": to.0, "to_y": to.1, "desktop": D});
        let r = tools::call(ctx, "input", a);
        let t = tools::text_of(&r);
        assert!(
            r.error && t == crate::gate::PASTE,
            "a drag into the page: {t}"
        );
        drop(tw);
        if let Some(to2) = point_of(browser, None)
            && let Some(from2) = point_of(browser, None).map(|(x, y)| (x - 20, y))
        {
            let a = json!({"action": "drag", "x": from2.0, "y": from2.1, "to_x": to2.0, "to_y": to2.1, "desktop": D});
            let r = tools::call(ctx, "input", a);
            assert!(!r.error, "a drag inside the page: {}", tools::text_of(&r));
        }
    }

    /// F12 and the other DevTools keys are refused through act and input, and nothing opens.
    fn devtools_are_refused(ctx: &mut Ctx, browser: isize, ed: &str) {
        let win = crate::util::hwnd_hex(browser);
        for (tool, a) in [
            ("act", json!({"ref": ed, "action": "keys", "keys": ["f12"]})),
            (
                "act",
                json!({"ref": ed, "action": "keys", "keys": ["ctrl+shift+i"]}),
            ),
            (
                "input",
                json!({"window": win, "action": "keys", "keys": ["Ctrl+Shift+J"]}),
            ),
        ] {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(ctx, tool, a.clone());
            let t = tools::text_of(&r);
            assert!(r.error && t == crate::gate::DEVTOOLS, "{tool} {a}: {t}");
        }
        let f = json!({"window": win, "type": "Document", "desktop": D});
        let found = tools::text_of(&tools::call(ctx, "find_elements", f));
        assert!(
            !found.contains("devtools://"),
            "a refused key opened them: {found}"
        );
    }

    /// clippy's browser started with its developer tools open (a switch only tests can add):
    /// the tools' pane or window is known, and act, input and web refuse it; the page itself is
    /// still read.
    #[test]
    fn devtools_open_in_clippys_browser_are_known_and_refused() {
        if !crate::live_test::live_desktop("web devtools live")
            || !crate::testkit::has(crate::testkit::Need::Browser, "web devtools live")
        {
            return;
        }
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let pid = std::process::id();
        let _desk = crate::desktop::Desk::create(D).expect("the test's desktop");
        let dir = std::env::temp_dir().join(format!("clippy-web-devtools-{pid}"));
        std::fs::create_dir_all(&dir).unwrap();
        let _tidy = Tidy(dir.clone());
        *TEST_SWITCH.lock().unwrap_or_else(|e| e.into_inner()) =
            Some("--auto-open-devtools-for-tabs");
        struct Off;
        impl Drop for Off {
            fn drop(&mut self) {
                *TEST_SWITCH.lock().unwrap_or_else(|e| e.into_inner()) = None;
            }
        }
        let _off = Off;
        let page = dir.join("page.html");
        std::fs::write(&page, PAGE).unwrap();
        let url = format!("file:///{}", page.display().to_string().replace('\\', "/"));
        let mut ctx = Ctx::new(false);
        let t = ok(&mut ctx, json!({"action": "open", "url": url}));
        assert!(t.contains("Compose"), "{t}");
        let (hwnd, bpid) = crate::desktop::on_desktop(D, || {
            let w = window_here(&private::scan()).expect("the browser's window");
            (w.hwnd, w.pid)
        })
        .unwrap();
        let tree = browser_tree(bpid);
        let win = crate::util::hwnd_hex(hwnd);
        // their own window ("DevTools - ...") or a pane of the page's window (a devtools://
        // document), whichever this browser shows
        let t0 = Instant::now();
        let (mut own, mut pane) = (None, String::new());
        while t0.elapsed() < Duration::from_secs(15) && own.is_none() && pane.is_empty() {
            own = crate::desktop::on_desktop(D, || {
                win::list(true, &private::scan())
                    .into_iter()
                    .find(|w| tree.contains(&w.pid) && crate::tools::run::devtools_window(w.h()))
                    .map(|w| w.hwnd)
            })
            .flatten();
            let f = json!({"window": win, "type": "Document", "desktop": D});
            let found = tools::text_of(&tools::call(&mut ctx, "find_elements", f));
            if let Some(l) = found.lines().find(|l| l.contains("devtools://")) {
                pane = l.to_string();
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        eprintln!("web devtools live: own window {own:?}; pane {pane:?}");
        assert!(
            own.is_some() || !pane.is_empty(),
            "the developer tools were not found"
        );
        let refused = |ctx: &mut Ctx, tool: &str, a: Value| {
            let mut a = a;
            a["desktop"] = json!(D);
            let r = tools::call(ctx, tool, a.clone());
            let t = tools::text_of(&r);
            assert!(r.error && t == crate::gate::DEVTOOLS, "{tool} {a}: {t}");
        };
        if let Some(dt) = own {
            let w = crate::util::hwnd_hex(dt);
            refused(
                &mut ctx,
                "act",
                json!({"window": w, "type": "Document", "action": "read"}),
            );
            refused(
                &mut ctx,
                "input",
                json!({"window": w, "action": "type", "text": "1+1"}),
            );
            refused(
                &mut ctx,
                "input",
                json!({"window": w, "action": "keys", "keys": ["enter"]}),
            );
            refused(&mut ctx, "web", json!({"action": "read", "window": w}));
        }
        if !pane.is_empty() {
            let r = pane
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
            refused(&mut ctx, "act", json!({"ref": r, "action": "click"}));
            refused(&mut ctx, "act", json!({"ref": r, "action": "read"}));
            refused(
                &mut ctx,
                "web",
                json!({"action": "fill", "ref": r, "value": "1+1"}),
            );
            // a click at a point of the pane, through input
            let rect: Vec<i32> = pane
                .rsplit_once('[')
                .and_then(|(_, r)| r.split_once(']'))
                .map(|(r, _)| {
                    r.split([',', ' ', 'x'])
                        .filter_map(|n| n.parse().ok())
                        .collect()
                })
                .unwrap_or_default();
            if let [x, y, w, h] = rect[..] {
                let (cx, cy) = (x + w / 2, y + h / 2);
                refused(
                    &mut ctx,
                    "input",
                    json!({"action": "click", "x": cx, "y": cy}),
                );
            }
        }
        // the page itself is still read
        let t = ok(&mut ctx, json!({"action": "read"}));
        assert!(t.contains("Compose"), "{t}");
        let _ = ok(&mut ctx, json!({"action": "close"}));
    }

    /// Another window of the test's made active on the browser's desktop; then posted
    /// characters (`act type`), sent ones (`web fill`) and a posted Enter (`input keys`), each
    /// looked for on the page. What is found is printed: it decides whether typing into the
    /// owner's lent browser can work without it in front (it is refused there today).
    fn probe_background_keys(ctx: &mut Ctx, browser: isize, ed: &str, chat: &str) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, SetForegroundWindow,
        };
        let tw = crate::testkit::TestWindow::open("clippy front", Some(D), 120);
        let active = |h: isize| {
            crate::desktop::on_desktop(D, || {
                let mut gti = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                // SAFETY: a sized out-struct; the thread id comes from the window.
                unsafe {
                    let tid = GetWindowThreadProcessId(HWND(h as *mut _), None);
                    let _ = GetGUIThreadInfo(tid, &mut gti);
                }
                gti.hwndActive.0 as isize
            })
            .unwrap_or(0)
        };
        let before = active(browser);
        let main = tw.main;
        let set = crate::desktop::on_desktop(D, || {
            // SAFETY: a window of this test's own on its desktop.
            unsafe { SetForegroundWindow(HWND(main as *mut _)).as_bool() }
        })
        .unwrap_or(false);
        let after = active(browser);
        let a = json!({"action": "fill", "ref": ed, "value": "", "desktop": D});
        let _ = tools::call(ctx, "web", a);
        let a = json!({"ref": ed, "action": "type", "text": "posted", "desktop": D});
        let typed = tools::text_of(&tools::call(ctx, "act", a));
        std::thread::sleep(Duration::from_millis(500));
        let posted = holds(ctx, ed);
        let a = json!({"action": "fill", "ref": ed, "value": "sent", "desktop": D});
        let sent = tools::text_of(&tools::call(ctx, "web", a));
        // a posted Enter in the chat box (Enter there sends): the post question's yes stands in
        crate::gate::TEST_YES_FOR
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push("Post this as you".into());
        let a = json!({"ref": chat, "action": "keys", "keys": ["enter"], "desktop": D});
        let enter = tools::text_of(&tools::call(ctx, "act", a));
        let heard = logged(ctx, "chat Enter shift false");
        eprintln!("web live probe: posted Enter: {enter:?}; the page heard it: {heard}");
        eprintln!(
            "web live probe: browser active before {} after {} (SetForegroundWindow {set}); posted chars: {typed:?} -> box {posted:?}; sent chars: {sent:?}",
            before == browser,
            after == browser,
        );
        drop(tw);
    }
}
