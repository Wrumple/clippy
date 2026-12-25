//! Clippy's browser, shared: every agent on this PC has its own window in the one browser, with
//! the sign-ins the owner made in it, at the same time.
//!
//! What was in the way: the browser is one profile, a Chromium profile is one process, and a
//! process's windows are all on one desktop. It ran on the hidden desktop of the agent that
//! opened it, so a second agent was told "another agent has it" and could only end it.
//!
//! - The browser runs on a hidden desktop of its own ([`desk`]). `tools::route` sends every `web`
//!   call there, and any other call that names one of its windows by handle.
//! - A window belongs to the agent that opened it: three window properties say whose it is
//!   ([`claim`]). `win::list` and `win::resolve` leave another agent's windows out ([`foreign`]),
//!   so no tool reads, pictures or presses in them.
//! - The windows of one browser share one thread, so one keyboard focus: a key goes to whichever
//!   window took the focus last. What takes the focus and sends keys holds a lock all of clippy's
//!   processes share ([`hold`]); reading and waiting for a page don't. While the owner is asked
//!   something the lock is let go ([`aside`]), and the focus is put back after it.
//! - A helper process (`<program> web-keep <desktop>`) closes the windows of agents that are gone.

use crate::private;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOTOWNER, GetAncestor, GetPropW, GetWindowThreadProcessId, SetPropW,
};
use windows::core::{PCWSTR, w};

/// The desktop clippy's browser runs on.
pub fn desk() -> String {
    // a debug build tried end to end beside the installed program
    #[cfg(debug_assertions)]
    if let Ok(d) = std::env::var("CLIPPY_DEBUG_WEB_DESK") {
        return d;
    }
    // (an agent's id is letters and digits: no agent's own desktop has this name)
    format!("{}-web-shared", crate::desktop::headless_base())
}

/// Whether the calling thread is on the shared browser's desktop. (This crate's tests run the
/// browser on a private desktop of their own.)
pub fn here() -> bool {
    thread_local! {
        static NAME: RefCell<Option<bool>> = const { RefCell::new(None) };
    }
    // a thread's desktop never changes once it has made a window; before that it moves once,
    // so only a yes is kept
    if NAME.with(|n| *n.borrow() == Some(true)) {
        return true;
    }
    let yes = crate::desktop::thread_desktop().is_some_and(|d| {
        d.eq_ignore_ascii_case(&desk()) || (cfg!(test) && d.starts_with("clippy-web-"))
    });
    if yes {
        NAME.with(|n| *n.borrow_mut() = Some(true));
    }
    yes
}

/// Whether window `h` is on the shared browser's desktop, asked from any thread. (Windows says
/// which desktop a window is on only to a thread of that desktop.)
pub fn on_desk(h: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GA_ROOT;
    crate::desktop::on_desktop(&desk(), || {
        // SAFETY: a pure query on a window handle.
        let r = unsafe { GetAncestor(HWND(h as *mut _), GA_ROOT) };
        !r.0.is_null() && crate::win::windows_here().contains(&(r.0 as isize))
    }) == Some(true)
}

// ---------- whose window ----------

const AGENT: PCWSTR = w!("ClippyAgent");
const AGENT_PID: PCWSTR = w!("ClippyAgentPid");
const AGENT_BORN: PCWSTR = w!("ClippyAgentBorn");

/// Whose a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Whose {
    /// The agent's id, hashed (never 0).
    pub agent: u64,
    /// The process whose end ends the agent, and when it was born; 0: none is known.
    pub pid: u32,
    pub born: u64,
}

impl Whose {
    /// Whether the agent is still there (one with no process known counts as there).
    pub fn alive(&self) -> bool {
        self.pid == 0 || {
            let born = private::created(self.pid);
            born | 1 == self.born && private::running(self.pid, born)
        }
    }
}

/// This process is an MCP server (`serve`): its windows go with it.
static SERVER: AtomicBool = AtomicBool::new(false);

pub fn serving() {
    SERVER.store(true, Ordering::Relaxed);
}

/// An agent's id as a window keeps it (pure): FNV-1a, never 0.
fn hashed(id: &str) -> u64 {
    let h = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    h.max(1)
}

#[cfg(test)]
thread_local! {
    /// A second agent of a test, by its id.
    pub static TEST_AGENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The agent this process works for.
pub fn me() -> Whose {
    #[cfg(test)]
    if let Some(id) = TEST_AGENT.with(|t| t.borrow().clone()) {
        return Whose {
            agent: hashed(&id),
            pid: 0,
            born: 0,
        };
    }
    static ME: std::sync::OnceLock<Whose> = std::sync::OnceLock::new();
    *ME.get_or_init(|| {
        let id = crate::desktop::agent_id();
        // an agent is named by its process; one named another way by the server it talks to
        let agent = id.parse::<u32>().ok().filter(|p| private::created(*p) != 0);
        let pid = agent.or_else(|| SERVER.load(Ordering::Relaxed).then(std::process::id));
        Whose {
            agent: hashed(&id),
            pid: pid.unwrap_or(0),
            born: pid.map_or(0, |p| private::created(p) | 1),
        }
    })
}

/// The window a window belongs to (a browser's dialog, its menu): that one carries the mark.
fn top(h: HWND) -> HWND {
    // SAFETY: a pure query on a window handle.
    let r = unsafe { GetAncestor(h, GA_ROOTOWNER) };
    if r.0.is_null() { h } else { r }
}

/// Whose window `h` is, None for one nobody has claimed.
pub fn whose(h: HWND) -> Option<Whose> {
    let h = top(h);
    // SAFETY: property reads by handle.
    let get = |k: PCWSTR| unsafe { GetPropW(h, k) }.0 as usize as u64;
    let agent = get(AGENT);
    (agent != 0).then(|| Whose {
        agent,
        pid: get(AGENT_PID) as u32,
        born: get(AGENT_BORN),
    })
}

pub fn mine(h: HWND) -> bool {
    whose(h).is_some_and(|w| w.agent == me().agent)
}

/// Whether `h` is another agent's window in the shared browser: no tool of this agent's lists or
/// touches it.
pub fn foreign(h: HWND) -> bool {
    here() && whose(h).is_some_and(|w| w.agent != me().agent)
}

/// `h` is this agent's from now on.
pub fn claim(h: HWND) {
    let m = me();
    let v = |n: u64| Some(HANDLE(n as usize as *mut _));
    // SAFETY: plain numbers kept as properties of a window; the agent last, so a mark is whole
    // once it is seen.
    unsafe {
        let _ = SetPropW(h, AGENT_PID, v(u64::from(m.pid)));
        let _ = SetPropW(h, AGENT_BORN, v(m.born));
        let _ = SetPropW(h, AGENT, v(m.agent));
    }
}

/// Whether the keyboard focus of `h`'s thread is in another window than `h`.
pub fn focus_is_elsewhere(h: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetGUIThreadInfo};
    let mut g = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized out-struct; the thread comes from the window.
    let ok = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(h, None), &mut g) }.is_ok();
    ok && !g.hwndFocus.0.is_null() && top(g.hwndFocus) != top(h)
}

/// What a call answers that names another agent's window.
pub const THEIRS: &str = "that is another agent's page in clippy's browser: yours are the ones web action=open opens for you";

// ---------- one at the keyboard ----------

thread_local! {
    /// How many times over this thread holds the lock, and its handle.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static HANDLE_: Cell<isize> = const { Cell::new(0) };
}

/// The lock, held until this goes.
pub struct Held(());

fn named(what: &str) -> Vec<u16> {
    crate::util::wide(&format!(
        "Local\\ClippyWeb-{what}-{}",
        crate::desktop::thread_desktop().unwrap_or_default()
    ))
}

fn take(wait: Duration) -> bool {
    let name = named("keys");
    // SAFETY: a named mutex, waited for by the thread that will release it.
    unsafe {
        let Ok(m) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) else {
            return false;
        };
        let until = Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            // (in short waits, so a cancelled call ends)
            let r = WaitForSingleObject(m, left.as_millis().min(200) as u32);
            // (abandoned: its holder's process ended in the middle; the lock is this thread's)
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                HANDLE_.with(|h| h.set(m.0 as isize));
                return true;
            }
            if left.is_zero() || crate::wait::cancelled() {
                let _ = CloseHandle(m);
                return false;
            }
        }
    }
}

fn give() {
    let m = HANDLE(HANDLE_.with(|h| h.replace(0)) as *mut _);
    // SAFETY: the mutex this thread took in [`take`], released and closed once.
    unsafe {
        let _ = ReleaseMutex(m);
        let _ = CloseHandle(m);
    }
}

/// How long a call waits for its turn: another agent's long text or upload, at most.
const TURN: Duration = Duration::from_secs(45);

/// Take the browser's keyboard and focus for one step (again in the same thread: held already).
/// Off the shared browser's desktop there is nothing to take.
pub fn hold() -> Result<Held, String> {
    hold_for(TURN).ok_or_else(|| {
        "another agent is typing in clippy's browser and didn't finish in 45 s: try again".into()
    })
}

fn hold_for(wait: Duration) -> Option<Held> {
    if here() {
        if DEPTH.with(Cell::get) == 0 && !take(wait) {
            return None;
        }
        DEPTH.with(|d| d.set(d.get() + 1));
    }
    Some(Held(()))
}

/// The lock if it is free now.
pub fn hold_now() -> Option<Held> {
    hold_for(Duration::ZERO)
}

impl Drop for Held {
    fn drop(&mut self) {
        let left = DEPTH.with(|d| {
            let n = d.get();
            d.set(n.saturating_sub(1));
            n
        });
        if left == 1 {
            give();
        }
    }
}

/// Run `f` (the owner is asked something: up to 90 s) with the lock let go, so other agents work
/// on meanwhile; then take it again and put the focus back where it was in this agent's window.
pub fn aside<T>(f: impl FnOnce() -> T) -> T {
    let depth = DEPTH.with(Cell::get);
    if depth == 0 {
        return f();
    }
    let u = crate::uia::Uia::new().ok();
    let had = u.as_ref().and_then(|u| {
        crate::web::my_windows().into_iter().find_map(|h| {
            let root = u.window(HWND(h as *mut _)).ok()?;
            let el = u.focused_in(&root)?.el;
            Some((root, el))
        })
    });
    DEPTH.with(|d| d.set(0));
    give();
    let out = f();
    // (the step that asked goes on only with the lock: it waits as long as it takes)
    while !take(TURN) && !crate::wait::cancelled() {}
    DEPTH.with(|d| d.set(depth));
    if let (Some(u), Some((root, el))) = (u, had) {
        let _ = u.take_focus(&el, &root);
    }
    out
}

// ---------- the helper process ----------

/// How often the windows are looked at.
const LOOK: Duration = Duration::from_secs(5);
/// How long a window of a gone agent may take to close before its browser is ended, when
/// nobody else is in it.
const CLOSING: Duration = Duration::from_secs(20);
/// How long a window nobody claimed stays in a browser no agent has a window in.
const NOBODYS: Duration = Duration::from_secs(60);

/// `<program> web-keep <desktop>` started, unless one runs.
pub fn ensure_keeper() {
    #[cfg(not(test))]
    {
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        let name = named("keep");
        // SAFETY: a look at whether the mutex is there, its handle closed at once.
        let there =
            unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) }
                .map(|m| unsafe {
                    let _ = CloseHandle(m);
                })
                .is_ok();
        if !there {
            let d = desk();
            let _ = crate::desktop::launch_quiet(&d, &format!("web-keep {d}"));
        }
    }
}

/// The helper: closes the windows of agents that are gone, and goes when the browser has.
pub fn keep_main(args: &[String]) -> i32 {
    let Some(name) = args.first() else {
        eprintln!("web-keep <desktop>");
        return 2;
    };
    let on = crate::desktop::thread_desktop().is_some_and(|d| d.eq_ignore_ascii_case(name));
    // (held for as long as this runs)
    let desk = match crate::desktop::Desk::create(name) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if !on && let Err(e) = desk.enter() {
        eprintln!("{e}");
        return 1;
    }
    let mutex = named("keep");
    // SAFETY: a named mutex this process holds until it ends; a second helper sees it is there.
    let one = unsafe { CreateMutexW(None, false, PCWSTR(mutex.as_ptr())) };
    // SAFETY: read right after the call it is about.
    let second = unsafe { windows::Win32::Foundation::GetLastError() }
        == windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
    if one.is_err() || second {
        return 0;
    }
    let mut asked: Vec<(isize, Instant)> = Vec::new();
    let mut idle = 0;
    // three looks with no browser: it is gone (one is a start under way)
    while idle < 3 {
        std::thread::sleep(LOOK);
        let ws = crate::web::shared_windows();
        idle = if ws.is_empty() { idle + 1 } else { 0 };
        asked.retain(|(h, _)| ws.iter().any(|w| w.0 == *h));
        for (h, pid, _) in &ws {
            let hw = HWND(*h as *mut _);
            let left = |x: &(isize, u32, String)| {
                x.1 == *pid && whose(HWND(x.0 as *mut _)).is_some_and(|w| w.alive())
            };
            let company = ws.iter().any(left);
            let (gone, patience) = match whose(hw) {
                Some(w) => (!w.alive(), Duration::ZERO),
                None => (!company, NOBODYS),
            };
            if !gone {
                asked.retain(|(x, _)| x != h);
                continue;
            }
            let since = match asked.iter().find(|(x, _)| x == h) {
                Some((_, t)) => t.elapsed(),
                None => {
                    asked.push((*h, Instant::now()));
                    Duration::ZERO
                }
            };
            if since >= patience {
                let _ = crate::win::act(hw, "close", &serde_json::json!({}));
            }
            // a page that asks "leave this page?" holds its window: nobody will answer
            if since >= patience + CLOSING && !company {
                crate::web::end_process(*pid);
            }
        }
    }
    drop(desk);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_known_by_its_id_and_gone_with_its_process() {
        assert_eq!(hashed("18800"), hashed("18800"));
        assert_ne!(hashed("18800"), hashed("18801"));
        assert_ne!(hashed(""), 0);
        let pid = std::process::id();
        let born = private::created(pid) | 1;
        let w = |pid, born| Whose {
            agent: 1,
            pid,
            born,
        };
        assert!(w(pid, born).alive());
        // the pid taken by a later process; no process known
        assert!(!w(pid, born + 2).alive());
        assert!(w(0, 0).alive());
    }

    /// The lock is one thread's at a time, its holder takes it again freely, and it is let go
    /// while the owner is asked.
    #[test]
    fn one_agent_at_a_time_has_the_keyboard_and_a_question_lets_it_go() {
        const D: &str = "clippy-web-lock";
        let _d = crate::desktop::Desk::create(D).unwrap();
        let other =
            || crate::desktop::on_desktop(D, || hold_now().is_some()).expect("the test's desktop");
        crate::desktop::on_desktop(D, || {
            let a = hold().unwrap();
            let b = hold().unwrap();
            assert!(!other());
            drop(b);
            assert!(!other(), "held once still");
            assert!(aside(other), "let go while the owner is asked");
            assert!(!other(), "taken again after");
            drop(a);
            assert!(other());
        })
        .unwrap();
        // off the shared desktop there is nothing to hold
        let _a = hold().unwrap();
        let _b = hold_now().unwrap();
    }
}
