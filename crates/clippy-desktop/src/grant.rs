//! The owner's own browser, lent to the agent by their yes.
//!
//! A browser on the owner's own profile is private (`private.rs`): never read or driven. The
//! owner may lend ONE such browser for [`LENT_FOR`]: `window action=ask_owner` asks them in the
//! box every question of clippy's uses (`gate::ask`), with words only Windows gives (the
//! browser's product name and the window's title), and their yes is a grant held in this
//! process's memory only. While it lasts, `private::scan` leaves that browser's whole process
//! tree out of the private set, so every tool treats its windows as the owner's other windows.
//! It ends at its time, when that browser's first process is gone (or its pid names another
//! process), and with this process. A no holds for [`NO_HOLDS`]: that browser is not asked
//! about again before then.
//!
//! Only in an MCP server, on the owner's own desktop: a command line call is a process of its
//! own (a yes would end with it), and a hidden desktop, the ghost apps and the AI session have
//! no browser of the owner's. Never for a password manager, the extension's private processes,
//! clippy's question, the browser handed to the owner, or a browser on a folder of its own that a
//! private process started: only a browser private for holding the owner's logins and for
//! nothing else (`Private::grantable`).
//!
//! What a grant leaves as it is (rules of every window, not of a browser's): password fields
//! are never read (`uia`), a press that spends asks the owner (`gate`), a browser's address bar
//! takes no typing (`tools::act`), a clipboard copy its app marked private is not read (`clip`).

use crate::gate::Answer;
use crate::private::Private;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a yes lends the browser.
pub const LENT_FOR: Duration = Duration::from_secs(10 * 60);

/// What clippy says when it would close, end, move or bring forward the owner's lent browser,
/// or one of its tabs: it is theirs, as they left it.
pub const THEIRS: &str = "the owner's own browser is theirs: clippy never closes or ends its windows, tabs or processes, and never moves its windows (close, close_tab, apps close|stop and window actions are for clippy's own browser; window action=restore shows a minimized one, the keyboard left alone)";
/// How long a no holds: the same browser is not asked about again before then.
pub const NO_HOLDS: Duration = Duration::from_secs(5 * 60);

/// The owner's yes: their browser's first process (the root of its tree), when that process
/// was born (a pid alone can name another process later), and until when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub pid: u32,
    pub born: u64,
    pub until: Instant,
    /// The browser's product name ("Microsoft Edge") and the local time the grant ends
    /// ("14:32"), for the answers.
    pub product: String,
    pub ends_at: String,
}

/// One process's grant and the owner's recent noes.
pub struct Book {
    grant: Option<Grant>,
    /// Each browser the owner said no about: its pid, when it was born, when they said it.
    noes: Vec<(u32, u64, Instant)>,
}

impl Book {
    pub const fn new() -> Book {
        Book {
            grant: None,
            noes: Vec::new(),
        }
    }
}

impl Default for Book {
    fn default() -> Book {
        Book::new()
    }
}

/// This process's book: in memory only, gone with the process.
static BOOK: Mutex<Book> = Mutex::new(Book::new());

fn open(book: &Mutex<Book>) -> MutexGuard<'_, Book> {
    book.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The grant in force in this process, if any (`private::scan` checks it against the time and
/// the browser's process itself).
pub fn current() -> Option<Grant> {
    current_in(&BOOK, Instant::now())
}

fn current_in(book: &Mutex<Book>, now: Instant) -> Option<Grant> {
    let mut b = open(book);
    if b.grant.as_ref().is_some_and(|g| now >= g.until) {
        b.grant = None;
    }
    b.grant.clone()
}

/// Where an `ask_owner` call comes from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Caller {
    /// A command line call (a process of its own).
    pub cli: bool,
    /// The extension's AI session.
    pub ai_session: bool,
    /// A hidden desktop.
    pub hidden: bool,
    /// The ghost apps.
    pub ghost: bool,
}

/// Why an `ask_owner` from `c` is refused before anything is looked at (pure).
fn caller_refusal(c: &Caller) -> Option<String> {
    let program = crate::ext::brand().program;
    if c.cli {
        Some(format!(
            "window action=ask_owner works in an MCP session ({program} serve): a command line call is a process of its own, and the owner's yes would end with it"
        ))
    } else if c.ai_session {
        Some("window action=ask_owner is for the owner's own browser, on their screen: the AI session has none (desktop=real)".into())
    } else if c.ghost {
        Some("window action=ask_owner is for the owner's own browser, on their screen: the ghost apps have none (desktop=real)".into())
    } else if c.hidden {
        Some("window action=ask_owner is for the owner's own browser, on their screen: a hidden desktop has none (desktop=real)".into())
    } else {
        None
    }
}

/// The browser asked about: the first process of its tree and when it was born, its product
/// name, and the title of the window named (shown to the owner only).
pub struct Browser {
    pub root: u32,
    pub born: u64,
    pub product: String,
    pub title: String,
}

/// What the owner is asked: the browser's product name and the window's title as Windows gives
/// them, cleaned as every question's page title is (one line, format characters and look-alike
/// letters gone, the browser's own words at its end gone), the title cut to 60 characters.
pub fn question(product: &str, title: &str) -> String {
    let product = crate::util::clip(&crate::gate::as_shown(product), 40);
    let title = crate::util::clip(&crate::gate::as_shown(&crate::gate::page_title(title)), 60);
    let which = if title.is_empty() {
        product
    } else {
        format!("{product}: \"{title}\"")
    };
    format!(
        "Let the agent use your browser?\n\n{which}\n\nFor {} minutes it can read and click every window and tab of this browser, signed in as you.",
        LENT_FOR.as_secs() / 60
    )
}

/// What a refusal of a private window says (as every tool says it).
fn private_refusal() -> String {
    format!(
        "that window is private ({}): it is never shown or touched",
        crate::ext::brand().private_kind()
    )
}

/// A length of time as an answer says it: "40 s", "3 min".
fn span(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", s.div_ceil(60))
    }
}

fn already(g: &Grant, now: Instant) -> String {
    format!(
        "the owner already allowed their {} until {} ({} left): not asked again. overview desktop=real lists its windows",
        g.product,
        g.ends_at,
        span(g.until.saturating_duration_since(now))
    )
}

/// The local time `d` from now, as "14:32".
fn clock_in(d: Duration) -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: a clock read.
    let t = unsafe { GetLocalTime() };
    let secs =
        u64::from(t.wHour) * 3600 + u64::from(t.wMinute) * 60 + u64::from(t.wSecond) + d.as_secs();
    let mins = (secs / 60) % (24 * 60);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

/// One `ask_owner`, every look outside passed in: the call's origin, the scan, the window's
/// process (`pid`) and whether the window is clippy's own question (`own_prompt`), the browser
/// behind a root process, the box (`ask`: `gate::ask` in use) and the clock. The book is read
/// and written only before and after the box, never held while it is up.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decide(
    book: &Mutex<Book>,
    caller: Caller,
    p: &Private,
    pid: u32,
    own_prompt: bool,
    browser: &dyn Fn(u32) -> Browser,
    ask: &dyn Fn(&str) -> Answer,
    clock: &dyn Fn() -> Instant,
) -> Result<String, String> {
    if let Some(r) = caller_refusal(&caller) {
        return Err(r);
    }
    if own_prompt {
        return Err("that is clippy's question to the owner: theirs to answer".into());
    }
    let now = clock();
    if p.granted.contains(&pid)
        && let Some(g) = current_in(book, now)
    {
        return Ok(already(&g, now));
    }
    if !p.has(pid) {
        return Err("that window is not private: use it as it is".into());
    }
    let Some(root) = p.grantable.get(&pid).copied() else {
        return Err(private_refusal());
    };
    let b = browser(root);
    {
        let mut k = open(book);
        k.noes
            .retain(|(_, _, t)| now.saturating_duration_since(*t) < NO_HOLDS);
        if let Some(g) = k.grant.as_ref().filter(|g| now < g.until) {
            if g.pid == b.root && g.born == b.born {
                return Ok(already(g, now));
            }
            return Err(format!(
                "the owner has lent their {} until {}: one browser at a time. Ask for this one once that ends",
                g.product, g.ends_at
            ));
        }
        if let Some((_, _, t)) = k
            .noes
            .iter()
            .find(|(n, born, _)| *n == b.root && *born == b.born)
        {
            return Err(format!(
                "asked {} ago: the owner did not allow it. Leave their browser alone",
                span(now.saturating_duration_since(*t))
            ));
        }
    }
    let answer = ask(&question(&b.product, &b.title));
    let now = clock();
    let said_no = |book: &Mutex<Book>| open(book).noes.push((b.root, b.born, now));
    match answer {
        Answer::Yes => {
            let g = Grant {
                pid: b.root,
                born: b.born,
                until: now + LENT_FOR,
                product: crate::util::clip(&crate::gate::as_shown(&b.product), 40),
                ends_at: clock_in(LENT_FOR),
            };
            let line = format!(
                "the owner allowed their {} until {} ({} minutes): overview desktop=real lists its windows, and every tool works on them there, web window=<its handle> too. Password fields stay unread; a press that spends still asks them. A minimized window's page draws nothing new: window action=restore shows it. For more than a look, clippy's own browser is better (web with no window: nothing has to be in front, and one sign-in with web action=owner stays).",
                g.product,
                g.ends_at,
                LENT_FOR.as_secs() / 60
            );
            open(book).grant = Some(g);
            Ok(line)
        }
        Answer::No => {
            said_no(book);
            Err("the owner did not allow it: leave their browser alone".into())
        }
        Answer::Late => {
            said_no(book);
            Err(format!(
                "the owner did not answer in {} s, so it is not allowed: leave their browser alone",
                crate::gate::WAIT_MS / 1000
            ))
        }
        Answer::Test(t) => {
            said_no(book);
            Err(t)
        }
        Answer::Locked => {
            Err("the PC is locked: the owner was not asked. Leave their browser alone".into())
        }
        Answer::Game => {
            Err("the owner is in a fullscreen game: not asked. Leave their browser alone".into())
        }
        Answer::Busy => Err(
            "another question is on the owner's screen: not asked. Try again once it is answered"
                .into(),
        ),
        Answer::Unreachable => {
            Err("the owner's screen can't be reached from this process: not asked".into())
        }
    }
}

/// The window an ask names: a handle or "foreground", as its top-level window on this desktop.
/// Words are not taken (a private window is never found by its title).
fn target(want: &serde_json::Value) -> Result<windows::Win32::Foundation::HWND, String> {
    use crate::util::hwnd_hex;
    use crate::win;
    use windows::Win32::Foundation::HWND;
    let text = match want {
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let lower = text.trim().to_ascii_lowercase();
    let h = if matches!(lower.as_str(), "foreground" | "active" | "focused") {
        let fg = win::foreground();
        if fg == 0 {
            return Err("no window is in front (the desktop, or the session is locked)".into());
        }
        win::root_of(HWND(fg as *mut _))
    } else if let Some(h) = win::parse_hwnd(&text) {
        let hw = HWND(h as *mut _);
        if !win::is_window(hw) {
            return Err(format!("window {}: no such window (closed?)", hwnd_hex(h)));
        }
        win::root_of(hw)
    } else {
        return Err("window action=ask_owner takes the window's handle (overview desktop=real lists it) or foreground".into());
    };
    if !win::windows_here().contains(&(h.0 as isize)) {
        return Err(format!(
            "window {}: not on the owner's desktop",
            hwnd_hex(h.0 as isize)
        ));
    }
    Ok(h)
}

/// The browser whose tree's first process is `root`, as the owner is asked about it: its
/// product name from its file (its file name when the file has none) and window `h`'s title.
fn browser_of(root: u32, h: windows::Win32::Foundation::HWND) -> Browser {
    let file = crate::private::image_path(root);
    let product = file
        .as_deref()
        .and_then(crate::private::product_of)
        .or_else(|| {
            file.as_deref()
                .and_then(|f| f.rsplit('\\').next())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "the browser".into());
    Browser {
        root,
        born: crate::private::created(root),
        product,
        title: crate::win::text_of(h),
    }
}

/// `window action=ask_owner window=<handle|foreground>`.
pub fn ask_owner(ctx: &mut crate::tools::Ctx, a: &serde_json::Value) -> crate::tools::R {
    let caller = Caller {
        cli: ctx.cli,
        ai_session: ctx.ai_session,
        hidden: ctx.desk.is_some() || crate::desktop::on_hidden(),
        ghost: crate::desktop::ghost(),
    };
    // refused before any window is looked at
    if let Some(r) = caller_refusal(&caller) {
        return Err(r);
    }
    let want = a
        .get("window")
        .ok_or("give window: its handle (overview desktop=real lists it) or foreground")?;
    let h = target(want)?;
    let p = crate::private::scan();
    let pid = crate::win::pid_of(h);
    decide(
        &BOOK,
        caller,
        &p,
        pid,
        crate::win::is_own_prompt(h),
        &|root| browser_of(root, h),
        &crate::gate::ask,
        &Instant::now,
    )
    .map(crate::tools::Res::text)
}

thread_local! {
    /// The call running on this thread is an MCP server's on the owner's desktop: a refusal
    /// of the owner's browser may name `ask_owner`.
    static OFFER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run one tool call (`on`: an MCP server's call on the owner's desktop, where `ask_owner`
/// works), so its refusals of the owner's browser say how to ask for it.
pub fn offering<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            OFFER.with(|o| o.set(self.0));
        }
    }
    let _back = Back(OFFER.with(|o| o.replace(on)));
    f()
}

/// What a refusal of the owner's browser by handle adds, when the call can ask for it: None on
/// a hidden desktop, the ghost apps, the command line or the AI session.
pub fn hint(root: isize) -> Option<String> {
    (OFFER.with(std::cell::Cell::get)
        && !crate::desktop::on_hidden()
        && !crate::desktop::ghost())
    .then(|| {
        format!(
            "it is the owner's own browser: window action=ask_owner window={} asks them to let you use it for {} minutes",
            crate::util::hwnd_hex(root),
            LENT_FOR.as_secs() / 60
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private::{HANDED_SWITCH, Proc, scan_granted};
    use std::cell::Cell;
    use std::collections::HashMap;

    fn row(pid: u32, ppid: u32, name: &str) -> Proc {
        Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        }
    }

    /// The table every test here scans: the owner's Edge (three processes, each on the owner's
    /// profile by its own line) and its window's renderer, the owner's Chrome beside it, a
    /// password manager, clippy with its question box and the browser it handed the owner, and
    /// an agent's own browser.
    fn table() -> (Vec<Proc>, HashMap<u32, String>) {
        let procs = vec![
            row(40, 2, "msedge.exe"), // the owner's Edge
            row(41, 40, "msedge.exe"),
            row(42, 40, "msedge.exe"),
            row(43, 41, "msedgewebview2.exe"), // a WebView2 under it
            row(50, 2, "chrome.exe"),          // the owner's Chrome
            row(51, 50, "chrome.exe"),
            row(60, 2, "KeePassXC.exe"),
            row(61, 40, "1Password.exe"), // a manager Edge started
            row(80, 24, "clippy.exe"),    // clippy: its question box
            row(90, 80, "msedge.exe"),    // clippy's browser, in the owner's hands
            row(91, 90, "msedge.exe"),
            row(30, 24, "chrome.exe"), // an agent's own browser
        ];
        let edge = r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe""#;
        let lines: HashMap<u32, String> = [
            (40, format!("{edge} --profile-directory=Default")),
            (41, format!("{edge} --type=renderer")),
            (42, format!("{edge} --type=gpu-process")),
            (50, r#""C:\Program Files\Google\Chrome\Application\chrome.exe""#.into()),
            (51, r"chrome.exe --type=renderer".into()),
            (
                90,
                format!(r"msedge.exe --user-data-dir=C:\Temp\clippy-browser{HANDED_SWITCH} https://example.com/"),
            ),
            (91, r"msedge.exe --type=renderer --user-data-dir=C:\Temp\clippy-browser".into()),
            (30, r"chrome.exe --user-data-dir=C:\Temp\agent".into()),
        ]
        .into();
        (procs, lines)
    }

    fn born(pid: u32) -> u64 {
        100 + u64::from(pid)
    }

    fn scan_at(
        procs: &[Proc],
        lines: &HashMap<u32, String>,
        grant: Option<&Grant>,
        now: Instant,
    ) -> Private {
        scan_granted(
            procs,
            &|pid| lines.get(&pid).cloned(),
            &|_| None,
            &mut born,
            &|_| false,
            grant,
            now,
        )
    }

    fn grant(pid: u32, born: u64, until: Instant) -> Grant {
        Grant {
            pid,
            born,
            until,
            product: "Microsoft Edge".into(),
            ends_at: "14:32".into(),
        }
    }

    fn sorted(p: &Private) -> Vec<u32> {
        let mut v: Vec<u32> = p.pids.iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// Every process of the owner's Edge is the tree of its first process, the one a grant
    /// names; nothing else is grantable.
    #[test]
    fn only_the_owners_browsers_are_grantable_each_as_one_tree() {
        let (procs, lines) = table();
        let p = scan_at(&procs, &lines, None, Instant::now());
        assert_eq!(sorted(&p), [40, 41, 42, 43, 50, 51, 60, 61, 80, 90, 91]);
        for pid in [40, 41, 42, 43] {
            assert_eq!(p.grantable.get(&pid), Some(&40), "{pid}");
        }
        assert_eq!(p.grantable.get(&51), Some(&50));
        for pid in [60, 61, 80, 90, 91, 30] {
            assert!(!p.grantable.contains_key(&pid), "{pid}");
        }
    }

    /// With a grant, the granted browser's whole tree is not private; a password manager (one
    /// it started too), the other owner's browser, clippy's question box and the handed browser
    /// stay private.
    #[test]
    fn a_grant_opens_that_browsers_tree_and_nothing_else() {
        let (procs, lines) = table();
        let now = Instant::now();
        let g = grant(40, born(40), now + LENT_FOR);
        let p = scan_at(&procs, &lines, Some(&g), now);
        assert_eq!(sorted(&p), [50, 51, 60, 61, 80, 90, 91]);
        let mut lent: Vec<u32> = p.granted.iter().copied().collect();
        lent.sort_unstable();
        assert_eq!(lent, [40, 41, 42, 43]);
        assert_eq!(p.label(90), crate::private::HANDED);
        assert_eq!(p.label(80), "clippy's question to the owner");
        // a grant naming anything but a browser tree's first process opens nothing
        for pid in [41, 51, 60, 61, 80, 90] {
            let g = grant(pid, born(pid), now + LENT_FOR);
            let q = scan_at(&procs, &lines, Some(&g), now);
            assert!(q.granted.is_empty(), "{pid}");
            assert_eq!(sorted(&q).len(), 11, "{pid}");
        }
    }

    /// A grant past its time, or whose pid now names a process born at another time, opens
    /// nothing.
    #[test]
    fn a_grant_past_its_time_or_on_a_reused_pid_gives_nothing() {
        let (procs, lines) = table();
        let now = Instant::now();
        let late = grant(40, born(40), now);
        assert!(scan_at(&procs, &lines, Some(&late), now).has(40));
        let reused = grant(40, born(40) + 1, now + LENT_FOR);
        assert!(scan_at(&procs, &lines, Some(&reused), now).has(40));
        let unborn = grant(40, 0, now + LENT_FOR);
        assert!(scan_at(&procs, &lines, Some(&unborn), now).has(40));
        // and the book forgets a grant past its time
        let book = Mutex::new(Book::new());
        open(&book).grant = Some(grant(40, born(40), now + Duration::from_secs(1)));
        assert!(current_in(&book, now).is_some());
        assert!(current_in(&book, now + Duration::from_secs(2)).is_none());
    }

    /// A browser on a folder of its own that a private process started, come up signed in (a
    /// private app's own browser), is that app's: never grantable. The owner's browser on their
    /// own profile is theirs whoever started it (a link a private app opened, a taskbar that is
    /// a private app's): grantable, and the private process stays private.
    #[test]
    fn a_private_apps_own_browser_is_never_grantable_the_owners_is() {
        let procs = vec![
            row(10, 1, "KeePassXC.exe"),
            row(20, 10, "msedge.exe"), // the app's own browser, its folder signed in
            row(21, 20, "msedge.exe"),
            row(40, 10, "msedge.exe"), // the owner's Edge, first started from the app
            row(41, 40, "msedge.exe"),
        ];
        let lines: HashMap<u32, String> = [
            (20, r"msedge.exe --user-data-dir=C:\Temp\app-in".to_string()),
            (
                21,
                r"msedge.exe --type=renderer --user-data-dir=C:\Temp\app-in".to_string(),
            ),
            (
                40,
                r"msedge.exe --single-argument https://example.com/".to_string(),
            ),
            (41, r"msedge.exe --type=renderer".to_string()),
        ]
        .into();
        let now = Instant::now();
        let scan = |g: Option<&Grant>| {
            scan_granted(
                &procs,
                &|pid| lines.get(&pid).cloned(),
                &|_| None,
                &mut born,
                &|folder| folder.ends_with("app-in"),
                g,
                now,
            )
        };
        let p = scan(None);
        assert!(p.has(20) && p.has(21) && p.label(20).contains("owner's logins"));
        assert!(!p.grantable.contains_key(&20) && !p.grantable.contains_key(&21));
        assert_eq!(p.grantable.get(&41), Some(&40));
        let p = scan(Some(&grant(20, born(20), now + LENT_FOR)));
        assert!(p.has(20) && p.has(21) && p.granted.is_empty());
        let p = scan(Some(&grant(40, born(40), now + LENT_FOR)));
        assert!(!p.has(40) && !p.has(41));
        assert!(p.has(10) && p.has(20) && p.has(21));
    }

    /// Chrome that the owner's Edge started is a browser of its own: lending Edge does not
    /// lend it.
    #[test]
    fn another_browser_under_the_granted_one_stays_private() {
        let procs = vec![row(40, 2, "msedge.exe"), row(70, 40, "chrome.exe")];
        let lines: HashMap<u32, String> = [
            (40, "msedge.exe".to_string()),
            (70, "chrome.exe".to_string()),
        ]
        .into();
        let now = Instant::now();
        let g = grant(40, born(40), now + LENT_FOR);
        let p = scan_at(&procs, &lines, Some(&g), now);
        assert!(!p.has(40) && p.has(70));
    }

    fn browser(root: u32) -> Browser {
        Browser {
            root,
            born: born(root),
            product: "Microsoft Edge".into(),
            title: "Settings - Profile 1 - Microsoft\u{200B} Edge".into(),
        }
    }

    fn mcp() -> Caller {
        Caller::default()
    }

    /// One ask through the box's own path (`gate::ask_in`: the test hook, never a box), the PC
    /// unlocked unless `locked`.
    fn ask_once(
        book: &Mutex<Book>,
        caller: Caller,
        p: &Private,
        pid: u32,
        locked: bool,
        clock: &dyn Fn() -> Instant,
    ) -> Result<String, String> {
        decide(
            book,
            caller,
            p,
            pid,
            false,
            &browser,
            &|t| crate::gate::ask_in(t, locked, false),
            clock,
        )
    }

    fn asked() -> Vec<String> {
        crate::gate::ASKED.with(|a| std::mem::take(&mut *a.borrow_mut()))
    }

    /// Refused with nothing asked: a window that is not private, a password manager's, the
    /// question box, the handed browser, a call from a hidden desktop, the ghost apps, the AI
    /// session or the command line, a locked PC.
    #[test]
    fn ask_owner_refuses_without_asking() {
        let (procs, lines) = table();
        let p = scan_at(&procs, &lines, None, Instant::now());
        let book = Mutex::new(Book::new());
        asked();
        let r = ask_once(&book, mcp(), &p, 30, false, &Instant::now).unwrap_err();
        assert_eq!(r, "that window is not private: use it as it is");
        for pid in [60, 61, 90, 91] {
            let r = ask_once(&book, mcp(), &p, pid, false, &Instant::now).unwrap_err();
            assert!(r.starts_with("that window is private ("), "{pid}: {r}");
        }
        let r = decide(
            &book,
            mcp(),
            &p,
            80,
            true,
            &browser,
            &|_| Answer::Yes,
            &Instant::now,
        )
        .unwrap_err();
        assert!(r.contains("question to the owner"), "{r}");
        for (c, word) in [
            (
                Caller {
                    hidden: true,
                    ..mcp()
                },
                "hidden desktop",
            ),
            (
                Caller {
                    ghost: true,
                    ..mcp()
                },
                "ghost apps",
            ),
            (
                Caller {
                    ai_session: true,
                    ..mcp()
                },
                "AI session",
            ),
            (
                Caller {
                    cli: true,
                    hidden: true,
                    ..mcp()
                },
                "works in an MCP session (clippy serve)",
            ),
        ] {
            let r = ask_once(&book, c, &p, 40, false, &Instant::now).unwrap_err();
            assert!(r.contains(word), "{r}");
        }
        let r = ask_once(&book, mcp(), &p, 41, true, &Instant::now).unwrap_err();
        assert!(
            r.starts_with("the PC is locked: the owner was not asked"),
            "{r}"
        );
        assert!(asked().is_empty(), "a question was asked");
        // a locked PC is not a no: the next ask (unlocked) asks
        let r = ask_once(&book, mcp(), &p, 41, false, &Instant::now).unwrap_err();
        assert!(r.starts_with("asked (test): "), "{r}");
        assert_eq!(asked().len(), 1);
    }

    /// The question names the product and the cleaned title, cut to 60 characters, in the
    /// fixed sentences; nothing the agent says is in it.
    #[test]
    fn the_question_holds_the_product_the_cleaned_title_and_the_fixed_words() {
        assert_eq!(
            question(
                "Microsoft Edge",
                "Settings - Profile 1 - Microsoft\u{200B} Edge"
            ),
            "Let the agent use your browser?\n\nMicrosoft Edge: \"Settings\"\n\nFor 10 minutes it can read and click every window and tab of this browser, signed in as you."
        );
        // format characters and look-alike letters do not reach the box; a line break is a space
        let q = question(
            "Google Chrome",
            "Р\u{0430}y\u{200E}Pal\nlogin - Google Chrome",
        );
        assert!(q.contains("Google Chrome: \"PayPal login\""), "{q}");
        // a long title is cut to 60 characters
        let long = "x".repeat(200);
        let q = question("Microsoft Edge", &long);
        let shown = q.split('"').nth(1).unwrap();
        assert_eq!(shown.chars().count(), 60);
        assert!(shown.ends_with('…'));
        assert!(question("Firefox", "").contains("\n\nFirefox\n\n"));
        // the ask asks exactly that
        let (procs, lines) = table();
        let p = scan_at(&procs, &lines, None, Instant::now());
        let book = Mutex::new(Book::new());
        asked();
        let _ = ask_once(&book, mcp(), &p, 42, false, &Instant::now);
        assert_eq!(
            asked(),
            [question(
                "Microsoft Edge",
                "Settings - Profile 1 - Microsoft\u{200B} Edge"
            )]
        );
    }

    /// After a no, the same browser is refused at once for 5 minutes, then asked again; another
    /// browser is asked meanwhile.
    #[test]
    fn a_no_holds_five_minutes_for_that_browser() {
        let (procs, lines) = table();
        let p = scan_at(&procs, &lines, None, Instant::now());
        let book = Mutex::new(Book::new());
        let t0 = Instant::now();
        let at = Cell::new(t0);
        let clock = || at.get();
        asked();
        let r = ask_once(&book, mcp(), &p, 40, false, &clock).unwrap_err();
        assert!(r.starts_with("asked (test): "), "{r}");
        assert_eq!(asked().len(), 1);
        at.set(t0 + Duration::from_secs(40));
        let r = ask_once(&book, mcp(), &p, 41, false, &clock).unwrap_err();
        assert_eq!(
            r,
            "asked 40 s ago: the owner did not allow it. Leave their browser alone"
        );
        assert!(asked().is_empty());
        // Chrome is another browser: asked
        let _ = ask_once(&book, mcp(), &p, 50, false, &clock);
        assert_eq!(asked().len(), 1);
        // a real no and a late answer hold the same way
        for (answer, said) in [
            (
                Answer::No,
                "the owner did not allow it: leave their browser alone",
            ),
            (Answer::Late, "the owner did not answer in 90 s"),
        ] {
            let b = Mutex::new(Book::new());
            let a = answer.clone();
            let r = decide(&b, mcp(), &p, 40, false, &browser, &|_| a.clone(), &clock).unwrap_err();
            assert!(r.starts_with(said), "{r}");
            let r =
                decide(&b, mcp(), &p, 40, false, &browser, &|_| Answer::Yes, &clock).unwrap_err();
            assert!(r.starts_with("asked 0 s ago"), "{r}");
        }
        at.set(t0 + NO_HOLDS + Duration::from_secs(1));
        let _ = ask_once(&book, mcp(), &p, 40, false, &clock);
        assert_eq!(asked().len(), 1, "asked again after 5 minutes");
    }

    /// A yes grants that browser for 10 minutes; a second ask answers with the time left and
    /// asks nothing (and does not extend it); another browser is refused while it lasts.
    #[test]
    fn after_a_yes_the_next_ask_says_the_time_left_and_asks_nothing() {
        let (procs, lines) = table();
        let book = Mutex::new(Book::new());
        let t0 = Instant::now();
        let at = Cell::new(t0);
        let clock = || at.get();
        let p = scan_at(&procs, &lines, None, t0);
        asked();
        crate::gate::TEST_YES.with(|y| y.set(true));
        let r = ask_once(&book, mcp(), &p, 41, false, &clock);
        crate::gate::TEST_YES.with(|y| y.set(false));
        let r = r.unwrap();
        assert!(
            r.starts_with("the owner allowed their Microsoft Edge until ")
                && r.contains(" (10 minutes): overview desktop=real lists its windows"),
            "{r}"
        );
        assert_eq!(asked().len(), 1);
        let g = current_in(&book, t0).unwrap();
        assert_eq!((g.pid, g.born, g.until), (40, born(40), t0 + LENT_FOR));
        // the scan with that grant: Edge is open, so its window is now asked about as lent
        at.set(t0 + Duration::from_secs(150));
        let p = scan_at(&procs, &lines, Some(&g), at.get());
        assert!(!p.has(41));
        let r = ask_once(&book, mcp(), &p, 41, false, &clock).unwrap();
        assert!(
            r.starts_with("the owner already allowed their Microsoft Edge until"),
            "{r}"
        );
        assert!(r.contains("(8 min left)"), "{r}");
        // the owner's Chrome, while Edge is lent: refused, not asked
        let r = ask_once(&book, mcp(), &p, 51, false, &clock).unwrap_err();
        assert!(r.contains("one browser at a time"), "{r}");
        assert!(asked().is_empty());
        assert_eq!(current_in(&book, at.get()).unwrap().until, t0 + LENT_FOR);
    }

    /// A refusal of the owner's browser by handle names the ask only for an MCP server's call
    /// on the owner's desktop.
    #[test]
    fn the_hint_is_offered_only_where_the_ask_works() {
        assert_eq!(hint(0x1A2B), None);
        let h = offering(true, || hint(0x1A2B)).unwrap();
        assert_eq!(
            h,
            "it is the owner's own browser: window action=ask_owner window=0x1A2B asks them to let you use it for 10 minutes"
        );
        assert_eq!(offering(false, || hint(0x1A2B)), None);
        assert_eq!(hint(0x1A2B), None, "set back after the call");
        let ghost = offering(true, || crate::desktop::as_ghost(|| hint(0x1A2B)));
        assert_eq!(ghost, None);
    }
}
