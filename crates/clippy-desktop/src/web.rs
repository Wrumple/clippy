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
            "action": {"type": "string", "enum": ["open", "read", "click", "fill", "more", "back", "reload", "tabs", "tab", "close_tab", "owner", "close"], "description": "open: go to url, read it. click: press ref, read what follows. fill: value into ref. more: an endless list's next part. owner: show it on the OWNER's screen for their sign-in or captcha."},
            "url": {"type": "string"},
            "ref": {"type": "string"},
            "value": {"type": "string"},
            "submit": {"type": "boolean", "description": "fill: Enter after."},
            "from": {"type": "integer", "description": "read: first line."},
            "max_chars": {"type": "integer", "description": "Default 6000."},
            "find": {"type": "string", "description": "read: only lines with these words."},
            "urls": {"type": "boolean", "description": "read: link addresses too."},
            "all": {"type": "boolean", "description": "read: menus in full."},
            "root": {"type": "string", "description": "read: only under this ref."},
            "to": {"type": ["string", "integer"], "description": "tab: number or title words."},
            "everywhere": {"type": "boolean", "description": "close: on other agents' desktops too."},
            "wait_ms": {"type": "integer", "description": "Default 12000."}
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

/// Clippy's browser profile folder for `exe` (`browser-msedge`): the one place its sign-ins live.
pub fn profile(exe: &str) -> String {
    crate::desktop::settings_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("browser-{}", exe.trim_end_matches(".exe")))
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
    if let Some(w) = windows_of(&pids, p).into_iter().next() {
        return (Place::Here(w), pids);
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
    if !u.take_focus(&bar, &root) {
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
                return Err(format!("{r} is not in clippy's browser"));
            }
            opts.all = true;
            Some(ctx.uia()?.resolve(&e)?)
        }
        None => None,
    };
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let doc = match doc {
        Some(d) => d,
        None => u
            .page_doc(&root, win::page_rect(w.h()))
            .ok_or("the browser shows no page yet (web action=read in a moment)")?,
    };
    let top = part.as_ref().unwrap_or(&doc.el);
    let mut walked = u.page(top, &p)?;
    // a page that fills itself in after it loads (a marketplace's listings): look again
    let mut tries = 0;
    while part.is_none() && walked.0.len() < 40 && tries < 3 {
        std::thread::sleep(Duration::from_millis(700));
        walked = u.page(top, &p)?;
        tries += 1;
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
    let stop = reader::human_check(&plain)
        .or_else(|| reader::sign_in_url(&url).then_some("a sign-in wall"));
    match stop {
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
    read(ctx, &w, a, Some(doc), &lead)
}

/// Do `step` in the window, wait for the page that follows, read it.
fn then_read(
    ctx: &mut Ctx,
    a: &Value,
    lead: &str,
    step: impl FnOnce(&mut Ctx, &Win) -> Result<(), String>,
) -> R {
    let p = private::scan();
    let w = window_here(&p)?;
    let was = current_url(ctx.uia()?, &w);
    step(ctx, &w)?;
    std::thread::sleep(Duration::from_millis(350));
    // a press may open a new tab or page: the window in front of the browser's is the one read
    let w = window_here(&private::scan()).unwrap_or(w);
    let u = ctx.uia()?;
    // a press that changes the page in place (a filter, a menu) changes no address: don't wait
    // for one
    let doc = settle(
        u,
        w.h(),
        was.as_deref(),
        max_wait(a).min(Duration::from_secs(6)),
    )?;
    read(ctx, &w, a, Some(doc), lead)
}

fn more(ctx: &mut Ctx, a: &Value) -> R {
    let p = private::scan();
    let w = window_here(&p)?;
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

fn tabs(ctx: &mut Ctx, a: &Value, action: &str) -> R {
    let p = private::scan();
    let w = window_here(&p)?;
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
    if ctx.desk.is_none() {
        return Err("web works on the hidden desktop only (no desktop argument)".into());
    }
    let action = arg_str(a, "action").unwrap_or("read").to_ascii_lowercase();
    match action.as_str() {
        "open" | "go" | "goto" | "navigate" => open(ctx, a),
        "read" => {
            let w = window_here(&private::scan())?;
            read(ctx, &w, a, None, "")
        }
        "click" | "press" => {
            let r = arg_str(a, "ref")
                .ok_or("give ref (from a read)")?
                .to_string();
            then_read(ctx, a, "", |ctx, _| {
                let done = crate::tools::run::act(ctx, &json!({"action": "click", "ref": r}))?;
                if done.error {
                    return Err(crate::tools::text_of(&done));
                }
                Ok(())
            })
        }
        "fill" | "type" => {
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
            let w = window_here(&p)?;
            let e = ctx
                .refs
                .get(&r)
                .cloned()
                .ok_or_else(|| format!("unknown ref {r} (refs come from a read)"))?;
            if e.hwnd != w.hwnd {
                return Err(format!("{r} is not in clippy's browser"));
            }
            let u = ctx.uia()?;
            let el = u.resolve(&e)?;
            // the address bar goes where its text says (javascript: runs in the signed-in
            // page): a page is opened with `open`, which checks the address
            if crate::tools::run::is_address_bar(&el) {
                return Err(crate::tools::run::ADDRESS_BAR.into());
            }
            let done = u.act(&el, "set_value", &json!({"value": value}))?;
            if !submit {
                return Ok(Res::text(done));
            }
            then_read(ctx, a, "", move |ctx, w| {
                let u = ctx.uia()?;
                let _ = u.act(&el, "focus", &json!({}));
                std::thread::sleep(Duration::from_millis(60));
                // Enter in a box of a checkout's form places the order: the owner's yes first
                crate::tools::run::spend_check_focus(ctx, w.h(), true)?;
                crate::hinput::press_combo(crate::hinput::key_target(w.h()), "enter")
            })
        }
        "more" | "scroll" => more(ctx, a),
        "back" => then_read(ctx, a, "", |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_BACK)
        }),
        "reload" | "refresh" => then_read(ctx, a, "", |_, w| {
            win::app_command(w.h(), win::APPCOMMAND_REFRESH)
        }),
        "tabs" | "tab" | "close_tab" => tabs(ctx, a, &action),
        "owner" | "show" | "sign_in" => owner(ctx, a),
        "close" | "stop" => close(a),
        o => Err(format!(
            "web action {o:?}: open, read, click, fill, more, back, reload, tabs, tab, close_tab, owner or close"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
