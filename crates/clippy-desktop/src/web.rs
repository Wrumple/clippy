//! `web`: clippy's own browser, for looking things up and shopping on the owner's behalf.
//!
//! What was in the way (tried on a shop's results and a marketplace's listings):
//! - the browser said it was a robot. `--remote-debugging-port=0` (and `--remote-debugging-pipe`)
//!   makes Chromium set `navigator.webdriver`, and `--disable-gpu` made it draw with "Microsoft
//!   Basic Render Driver": both are what a site's bot check looks for. The port is now a free
//!   one clippy names, and the GPU is the PC's own (`private::agent_browser_line`).
//! - every agent started on an empty profile: no sign-in, so a marketplace showed its sign-in
//!   wall. The browser is ONE standing profile (`<settings folder>\browser-msedge`)
//!   and `action=owner` puts it on the owner's screen for them to sign in to a site, or to pass
//!   a check that a person is there. Clippy never does either for them.
//! - reading a page took `ui_tree` (10,000 tokens for one product) and going to one took
//!   three calls. `open` / `read` give the page as text (`reader.rs`).
//!
//! How it drives the browser: as a screen reader does. The address bar's value is set and Enter
//! is posted, links and buttons are pressed through UI Automation, Back and Reload are Windows'
//! own app commands. None of that needs the DevTools port.
//!
//! The DevTools port is there for one thing: a LIVE picture of the page on the hidden desktop
//! (Windows does not redraw a Chromium window there; `cdp.rs` asks the browser for the page's
//! picture and for its page list, nothing else). It listens on 127.0.0.1 only and asks for no
//! password: while the browser runs, any program on this PC, under any Windows account, can
//! drive it, with the sites the owner signed it in to and without the purchase question. So it
//! is the owner's setting (`<program> devtools on|off`, on by default): off, the browser is
//! started with no port, everything here works the same, and a picture of the page is a still.
//! `web action=close` ends the browser, and so does the end of the MCP session that started it
//! (from the command line it runs until `web action=close`). The owner's own sign-in browser
//! (`action=owner`) never has a port.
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

/// The browser `web` runs.
const EXE: &str = "msedge.exe";

/// What the last read showed, so `more` goes on from there.
#[derive(Default)]
pub struct Memo {
    url: String,
    next: usize,
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {"type": "string", "enum": ["open", "read", "click", "fill", "upload", "more", "back", "reload", "tabs", "tab", "close_tab", "owner", "close"], "description": "open: go to url, read it. click: press ref. fill: value into ref. upload: file(s) via ref. more: a list's next part. owner: to the OWNER's screen for their sign-in or captcha."},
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
            "everywhere": {"type": "boolean", "description": "close: on other agents' desktops too."},
            "wait_ms": {"type": "integer"}
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

/// Clippy's browser profile folder for `exe` (`browser-msedge`): the one place its sign-ins live.
pub fn profile(exe: &str) -> String {
    // this crate's tests: a folder of the test run's own, never the one the owner signs in to
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!("clippy-test-{}", std::process::id()));
    #[cfg(not(test))]
    let base = crate::desktop::settings_dir().unwrap_or_else(std::env::temp_dir);
    base.join(format!("browser-{}", exe.trim_end_matches(".exe")))
        .to_string_lossy()
        .into_owned()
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

/// The main process of every browser running on clippy's profile (not its renderers).
fn browser_pids() -> Vec<(u32, u64)> {
    let folder = profile(EXE).to_ascii_lowercase();
    private::snapshot()
        .into_iter()
        .filter(|p| p.name.eq_ignore_ascii_case(EXE))
        .filter_map(|p| {
            let cmd = private::command_line(p.pid)?;
            if cmd.contains("--type=") {
                return None;
            }
            let on = private::own_profile_folder(EXE, &cmd)?;
            (on.trim_end_matches(['\\', '/']).to_ascii_lowercase() == folder)
                .then(|| (p.pid, private::created(p.pid)))
        })
        .collect()
}

/// The browser's windows on the calling thread's desktop, front to back. On the owner's
/// screen it is private (they are signing in): found there all the same, to be closed.
fn windows_of(pids: &[(u32, u64)], p: &private::Private) -> Vec<Win> {
    win::list(true, p)
        .into_iter()
        .filter(|w| {
            (!w.private || w.private_why == private::HANDED)
                && !w.tool
                && w.class.starts_with("Chrome_WidgetWin")
                && !w.title.trim().is_empty()
                && pids.iter().any(|(pid, _)| *pid == w.pid)
        })
        .collect()
}

/// Run `f` on a thread that is on the owner's own desktop (a tool's thread is on a hidden
/// one). None when this process has no such desktop (it was itself started on a hidden one).
fn on_owner_desktop<T: Send>(f: impl FnOnce() -> T + Send) -> Option<T> {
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
    browser_pids().iter().any(|(pid, _)| {
        private::command_line(*pid).is_some_and(|c| c.contains("--remote-debugging-port="))
    })
}

/// Where the browser is.
enum Place {
    /// Not running.
    Nowhere,
    /// On this agent's hidden desktop.
    Here(Win),
    /// On the owner's screen (handed over with `owner`).
    Owner,
    /// Running, with no window this agent or the owner can see.
    Elsewhere,
}

fn place(p: &private::Private) -> (Place, Vec<(u32, u64)>) {
    let pids = browser_pids();
    if pids.is_empty() {
        return (Place::Nowhere, pids);
    }
    // its developer tools' own window is never the page's
    let mut ws = windows_of(&pids, p);
    let at = ws
        .iter()
        .position(|w| !crate::tools::run::devtools_window(w.h()))
        .unwrap_or(0);
    if at < ws.len() {
        return (Place::Here(ws.swap_remove(at)), pids);
    }
    let there = on_owner_desktop(|| !windows_of(&pids, &private::scan()).is_empty());
    if there == Some(true) {
        (Place::Owner, pids)
    } else {
        (Place::Elsewhere, pids)
    }
}

const ELSEWHERE: &str = "clippy's browser is running where this agent can't see it (another agent's hidden desktop, or one left from an earlier session). It is one profile, used by one agent at a time: web action=close everywhere=true ends it";

/// End the browser: its windows are asked to close (so it writes its cookies), here and on the
/// owner's screen; what is still there after 4 s is ended, each process checked by its birth.
fn end_browser(pids: &[(u32, u64)], p: &private::Private) -> usize {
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
            .filter(|(pid, born)| *born != 0 && private::created(*pid) == *born)
            .count()
    };
    let until = Instant::now() + Duration::from_secs(4);
    while alive() > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(150));
    }
    let procs = private::snapshot();
    let private = private::scan_with(&procs);
    for (pid, born) in pids {
        if private::created(*pid) == *born {
            for m in crate::tools::run::tree_of(*pid, &procs, &mut private::created, &|x| {
                private.has(x) && private.label(x) != private::HANDED
            }) {
                crate::tools::run::terminate(m);
            }
        }
    }
    pids.len()
}

/// Go to `url` in the window: the address bar's value, then Enter, as a person would. Enter is
/// posted to the window, so it goes where the focus is: only once the address bar is seen to
/// hold it (a page's button an earlier `act focus` left focused would be pressed instead).
fn go(u: &Uia, w: &Win, url: &str) -> Result<(), String> {
    let root = u.window(w.h())?;
    let bar = u
        .address_bar(&root)
        .ok_or("the browser's address bar wasn't found (web action=close, then open again)")?;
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

/// What `open` answers when the address bar would not take the focus.
const ADDRESS_BAR_FOCUS: &str = "the browser's address bar would not take the focus, so Enter was not pressed (it would have gone to the page). web action=open again; if it keeps failing, web action=close, then open";

/// Wait for the window's page: its address has changed from `was` (when given), it no longer
/// says it is loading, and its address and title were the same three looks running. The page
/// as it is when `max` runs out is returned all the same (a page that never stops loading).
fn settle(u: &Uia, h: HWND, was: Option<&str>, max: Duration) -> Result<uia::Node, String> {
    let start = Instant::now();
    let mut last: Option<uia::Node> = None;
    let mut sig: Option<(String, String)> = None;
    let mut same = 0;
    loop {
        let root = u.window(h)?;
        if let Some(doc) = u.page_doc(&root, win::page_rect(h)) {
            let url = doc.value.clone().unwrap_or_default();
            let moved =
                was.is_none_or(|w| w != url) || start.elapsed() > Duration::from_millis(2500);
            let blank = url.is_empty() || url == "about:blank";
            let ready =
                moved && (!blank || start.elapsed() > Duration::from_secs(4)) && !u.busy(&doc.el);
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
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let mut doc = match doc {
        Some(d) => d,
        None => u
            .page_doc(&root, win::page_rect(w.h()))
            .ok_or("the browser shows no page yet (web action=read in a moment)")?,
    };
    // a page that fills itself in after it loads (a marketplace's listings) is looked at again,
    // up to three times; a page that sends the browser on while it is read (a signed-out mail
    // page to its maker's site) is gone: the page it went to is taken and read, three times too
    let mut walked;
    let (mut tries, mut gone) = (0, 0);
    loop {
        match u.page(part.as_ref().unwrap_or(&doc.el), &p) {
            Ok(got) => {
                let enough = part.is_some() || got.0.len() >= 40 || tries >= 3;
                walked = got;
                if enough {
                    break;
                }
                tries += 1;
            }
            Err(e) if part.is_none() && gone < 3 && e.contains("element is gone") => {
                gone += 1;
                if let Some(d) = u.page_doc(&root, win::page_rect(w.h())) {
                    doc = d;
                }
            }
            Err(e) => return Err(e),
        }
        std::thread::sleep(Duration::from_millis(700));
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
            "NOTE: this looks like a sign-in step. Signing in is the owner's, on their own screen: web action=owner (then open again when they say it is done). Never type their password. (A sign-in box with its own Close button may leave the page readable without an account.)\n",
        ),
        Some(what) => head.push_str(&format!(
            "NOTE: this looks like {what}. It is the owner's to pass, on their own screen: web action=owner (then open again when they say it is done). Never solve a check for them\n"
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
    if find.is_none() {
        ctx.web = Memo {
            url,
            next: last + 1,
        };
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

/// The browser a call names: `window=` (the owner's own, lent: only with desktop=real, in an
/// MCP session), else clippy's own on the hidden desktop.
fn site_of(ctx: &Ctx, a: &Value) -> Result<Site, String> {
    let Some(want) = a.get("window") else {
        if ctx.desk.is_none() {
            return Err("web works on the hidden desktop only (no desktop argument); web window=<handle> desktop=real is the owner's own browser, once they lend it".into());
        }
        return Ok(Site::Own);
    };
    // (this crate's tests lend a test browser of their own on a private desktop: never one on
    // the owner's screen)
    if (ctx.desk.is_some() && !cfg!(test)) || crate::desktop::ghost() || ctx.ai_session {
        return Err("web window=<handle> is the owner's own browser, on their screen: add desktop=real (after window action=ask_owner)".into());
    }
    let p = private::scan();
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

/// The browser's window here, or why there is none.
fn window_here(p: &private::Private) -> Result<Win, String> {
    match place(p).0 {
        Place::Here(w) => Ok(w),
        Place::Nowhere => Err("clippy's browser isn't open: web action=open url=...".into()),
        Place::Owner => Err("clippy's browser is on the owner's screen (handed over with action=owner). When they say they are done: web action=open url=... brings it back".into()),
        Place::Elsewhere => Err(ELSEWHERE.into()),
    }
}

fn current_url(u: &Uia, w: &Win) -> Option<String> {
    let root = u.window(w.h()).ok()?;
    u.page_doc(&root, win::page_rect(w.h()))?.value
}

fn open(ctx: &mut Ctx, a: &Value) -> R {
    let url = target(arg_str(a, "url").ok_or("give url")?)?;
    let p = private::scan();
    let (at, pids) = place(&p);
    let mut lead = String::new();
    let (w, was) = match at {
        Place::Here(w) => {
            let u = ctx.uia()?;
            let was = current_url(u, &w);
            go(u, &w, &url)?;
            (w, was)
        }
        Place::Elsewhere => return Err(ELSEWHERE.into()),
        other => {
            if matches!(other, Place::Owner) {
                // the owner is done there: it closes (its cookies written) and comes back hidden
                end_browser(&pids, &p);
                lead = "Closed clippy's browser on the owner's screen; it is hidden again, with what they signed in to".into();
            }
            crate::tools::run::launch(
                ctx,
                &json!({"command": format!("{EXE} {url}"), "wait_ms": 20_000}),
            )?;
            let p = private::scan();
            match place(&p).0 {
                Place::Here(w) => (w, None),
                _ => return Err("the browser started and showed no window on the hidden desktop (apps lists what is there)".into()),
            }
        }
    };
    let u = ctx.uia()?;
    let doc = settle(u, w.h(), was.as_deref(), max_wait(a))?;
    read_settled(ctx, &w, a, doc, &lead)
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

/// Do `step` in the window, wait for the page that follows, read it.
fn then_read(
    ctx: &mut Ctx,
    a: &Value,
    site: Site,
    lead: &str,
    step: impl FnOnce(&mut Ctx, &Win) -> Result<(), String>,
) -> R {
    let p = private::scan();
    let w = window_of(site, &p)?;
    let was = current_url(ctx.uia()?, &w);
    step(ctx, &w)?;
    std::thread::sleep(Duration::from_millis(350));
    // a press may open a new tab or page: the window in front of the browser's is the one read.
    // The owner's window is read only while it is still lent
    let w = match site {
        Site::Own => window_here(&private::scan()).unwrap_or(w),
        Site::Lent(_) => window_of(site, &private::scan())?,
    };
    let u = ctx.uia()?;
    // a press that changes the page in place (a filter, a menu) changes no address: don't wait
    // for one
    let doc = settle(
        u,
        w.h(),
        was.as_deref(),
        max_wait(a).min(Duration::from_secs(6)),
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
    let (at, pids) = place(&p);
    let url = match (arg_str(a, "url"), &at) {
        (Some(u), _) => target(u)?,
        (None, Place::Here(w)) => current_url(ctx.uia()?, w)
            .filter(|u| u.starts_with("http"))
            .ok_or("give url (the page they should see)")?,
        (None, _) => return Err("give url (the page they should see)".into()),
    };
    if matches!(at, Place::Elsewhere) {
        return Err(ELSEWHERE.into());
    }
    if win::session_locked() {
        return Err(
            "the PC is locked: the owner isn't at it. Ask them first, then try again".into(),
        );
    }
    if win::attention() == "fullscreen game" {
        return Err("the owner is in a fullscreen game: nothing is put on their screen. Ask them first, then try again".into());
    }
    if matches!(at, Place::Owner) {
        return Ok(Res::text(
            "clippy's browser is already on the owner's screen. When they say they are done: web action=open url=... brings it back",
        ));
    }
    end_browser(&pids, &p);
    let folder = |exe: &str| profile(exe);
    // no DevTools port: nothing reads the page while it is the owner's, and a port would let
    // any program on the PC drive the browser they are signing in with
    let line = private::agent_browser_line(
        &format!("{EXE}{} {url}", private::HANDED_SWITCH),
        &folder,
        0,
    )
    .ok_or("the browser's command line could not be made")?;
    let line = crate::desktop::app_paths_line(&line).unwrap_or(line);
    if let Some(why) = private::launch_refusal_in(&line, None) {
        return Err(format!("not started: {why}"));
    }
    crate::desktop::launch_on_owner(&line)?;
    Ok(Res::text(format!(
        "Clippy's browser is now on the OWNER's screen at {url}. Tell them what it is for (signing in to the site - ticking \"Keep me signed in\" - or passing its check) and wait for them to say it is done. Then web action=open url=... closes it there and carries on hidden, signed in. While it is on their screen it is private: clippy doesn't read or drive it"
    )))
}

fn close(a: &Value) -> R {
    let p = private::scan();
    let (at, pids) = place(&p);
    match at {
        Place::Nowhere => Ok(Res::text("clippy's browser isn't open")),
        Place::Elsewhere if !arg_bool(a, "everywhere").unwrap_or(false) => Err(ELSEWHERE.into()),
        _ => {
            end_browser(&pids, &p);
            Ok(Res::text(
                "closed clippy's browser (its sign-ins stay in its profile)",
            ))
        }
    }
}

pub fn web(ctx: &mut Ctx, a: &Value) -> R {
    let site = site_of(ctx, a)?;
    let action = arg_str(a, "action").unwrap_or("read").to_ascii_lowercase();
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
            then_read(ctx, a, site, "", |ctx, _| {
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
        "back" => then_read(ctx, a, site, "", |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_BACK)
        }),
        "reload" | "refresh" => then_read(ctx, a, site, "", |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_REFRESH)
        }),
        "tabs" | "tab" | "close_tab" => tabs(ctx, a, &action, site),
        "owner" | "show" | "sign_in" if site != Site::Own => Err(
            "that is the owner's own browser already: a sign-in or a check there is theirs to do; ask them".into(),
        ),
        "owner" | "show" | "sign_in" => owner(ctx, a),
        "close" | "stop" if site != Site::Own => Err(THEIRS.into()),
        "close" | "stop" => close(a),
        o => Err(format!(
            "web action {o:?}: open, read, click, fill, upload, more, back, reload, tabs, tab, close_tab, owner or close"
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
    // a docked pane of the browser's developer tools runs what is typed in the page
    if u.page_of(&el)
        .as_deref()
        .is_some_and(crate::gate::devtools_url)
    {
        return Err(crate::gate::DEVTOOLS.into());
    }
    let done = if crate::tools::run::typed_box(ctx, w.h(), &el)? {
        crate::tools::run::type_into(ctx, w.h(), &el, &value, true)?
    } else {
        ctx.uia()?.act(&el, "set_value", &json!({"value": value}))?
    };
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
    then_read(ctx, a, site, "", move |ctx, w| {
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

/// `open url=... window=<h>` on the owner's lent browser: the address in a NEW tab of that
/// window (their tabs are never navigated away). It takes the browser's own New tab button and
/// Enter in its address bar: only while that window is in front (nothing takes the owner's
/// foreground, keyboard or pointer).
fn open_lent(ctx: &mut Ctx, a: &Value, site: Site) -> R {
    let url = target(arg_str(a, "url").ok_or("give url")?)?;
    let w = window_of(site, &private::scan())?;
    if win::foreground() != w.hwnd {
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
/// carry (pure).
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
        "novo separador",
        "nieuw tabblad",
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
    then_read(ctx, a, site, &lead, move |ctx, w| {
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
    let put = |text: &str| -> Result<(), String> {
        crate::hinput::set_text_waiting(name_box, text, 10_000)
            .map_err(|e| format!("the file dialog's File name box: {e}"))?;
        crate::hinput::post_command(hd, 1).map_err(|e| format!("the file dialog's Open: {e}"))
    };
    match files {
        [(path, _)] => put(&path.display().to_string())?,
        // several: each by its full path, quoted, in one entry: no name is typed against a
        // folder the dialog happens to show
        many => put(&many_entry(many))?,
    }
    let gone = crate::wait::until(
        Duration::from_secs(5),
        Duration::from_millis(30),
        Some(Duration::from_millis(100)),
        || (!win::is_window(hd) || !win::visible(hd)).then_some(()),
    );
    if gone.is_some() {
        return Ok(());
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
        assert_eq!(one[0].1.folder, s(&dir));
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
            let profile = std::path::PathBuf::from(profile(EXE));
            if let Some(run) = profile.parent() {
                let _ = std::fs::remove_dir_all(run);
            }
        }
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
        let t = ok(&mut ctx, json!({"action": "open", "url": url}));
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
        // W1: the lent window is never closed, moved or brought forward, its process never
        // ended, and no key that closes it or a tab of it reaches it
        for (tool, a) in [
            ("window", json!({"window": win, "action": "close"})),
            ("window", json!({"window": win, "action": "minimize"})),
            ("window", json!({"window": win, "action": "focus"})),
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
        let alive = crate::desktop::on_desktop(D, || window_here(&private::scan()).is_ok());
        assert_eq!(alive, Some(true), "the lent browser is still there");
        for action in ["close", "close_tab"] {
            let (t, e) = go(&mut ctx, json!({"action": action, "window": win}));
            assert!(e && t.contains("never closes"), "{action}: {t}");
        }
        owners().clear();
        let (t, e) = go(&mut ctx, json!({"action": "read", "window": win}));
        assert!(e && t.contains("while they lend it"), "no longer lent: {t}");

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
