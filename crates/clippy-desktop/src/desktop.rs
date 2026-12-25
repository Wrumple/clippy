//! Headless desktops: a hidden Windows desktop in the owner's own session where agents run
//! apps out of the owner's way, by default.
//!
//! A desktop (CreateDesktopW) has its own windows, foreground and focus, and is never drawn on
//! the owner's monitor. Everything that reads or acts on windows runs on a worker thread that has
//! moved itself to that desktop first (SetThreadDesktop): window lists, UI Automation, window
//! pictures (PrintWindow) and window-targeted input all then see that desktop and nothing else.
//! The owner's pointer, keyboard, foreground window and clipboard are never touched: SendInput
//! goes to the input desktop, so every real-input path refuses while the thread is on a hidden
//! desktop ([`guard_real`]). `desktop=real` is the explicit way to the owner's own screen.
//!
//! Which desktop a call means is [`Target`]: `headless` (the default while the "Headless apps"
//! setting is on), `real`, `session` (the AI's own Windows session, `session.rs`), or any other
//! name (a desktop of that name, for tests). Winlogon and the screen saver's desktops are never
//! reachable by name.

use serde_json::Value;
use std::cell::Cell;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, HDESK, OpenDesktopW, SetThreadDesktop,
};
use windows::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION,
    STARTUPINFOW,
};
use windows::core::{PCWSTR, PWSTR};

/// The base of an agent's desktop name ([`crate::ext::Brand::desktop`]). One desktop PER
/// AGENT: the name carries the agent session's id, so two agents never see or end each other's
/// apps.
pub fn headless_base() -> &'static str {
    crate::ext::brand().desktop
}

/// The coding agent CLIs a desktop is named for (their process names, lower case).
const AGENT_EXES: [&str; 8] = [
    "claude.exe",
    "codex.exe",
    "agy.exe",
    "antigravity.exe",
    "gemini.exe",
    "node.exe",
    "bun.exe",
    "cursor-agent.exe",
];

/// Environment variables some coding agents set to their own pid.
const AGENT_PID_VARS: [&str; 1] = ["CLAUDE_PID"];

static AGENT: std::sync::OnceLock<(String, Option<String>)> = std::sync::OnceLock::new();

/// The id of the agent this process works for: `<PREFIX>_AGENT` when the caller names one (a
/// test, a script), else the nearest coding agent above this process (a CLI call, or the MCP
/// server the agent started), else the terminal a person typed it in ([`shell_session`]), else
/// this process's parent.
pub fn agent_id() -> String {
    agent().0.clone()
}

/// Why the agent's desktop is the one it is, when no coding agent was found (the answer's
/// first line says so): None when one was.
pub fn agent_note() -> Option<String> {
    agent().1.clone()
}

fn agent() -> &'static (String, Option<String>) {
    AGENT.get_or_init(|| {
        if let Some(v) = crate::ext::env_var("AGENT")
            .map(|v| v.trim().to_string())
            .filter(|v| {
                !v.is_empty() && v.len() <= 24 && v.bytes().all(|b| b.is_ascii_alphanumeric())
            })
        {
            return (v, None);
        }
        let table = crate::private::snapshot();
        let me = std::process::id();
        let env_pid = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse().ok());
        let named: Vec<u32> = AGENT_PID_VARS.iter().filter_map(|k| env_pid(k)).collect();
        if let Some(agent) = find_agent(&table, me, &console_pids(), &named) {
            return (agent.to_string(), None);
        }
        let pick = crate::ext::brand().env("AGENT");
        if let Some(shell) = shell_session(&table, me) {
            let note = format!(
                "no coding agent found above this process, so its desktop is this terminal's (the shell {shell}): another terminal has its own; {pick} picks one"
            );
            return (shell.to_string(), Some(note));
        }
        let id = match table.iter().find(|p| p.pid == me).map(|p| p.ppid) {
            Some(first) if first != 0 => first.to_string(),
            _ => me.to_string(),
        };
        let note = format!(
            "no coding agent found above this process, so its desktop is named for its parent ({id}); {pick} picks one"
        );
        (id, Some(note))
    })
}

/// The processes attached to this process's console (this one among them).
fn console_pids() -> Vec<u32> {
    let mut buf = vec![0u32; 256];
    // SAFETY: a buffer of the length given; the count says how much was written.
    let n = unsafe { windows::Win32::System::Console::GetConsoleProcessList(&mut buf) } as usize;
    buf.truncate(n.min(buf.len()));
    buf
}

/// The coding agent `me` works for: the nearest above it; when the chain up breaks at a process
/// that has ended (a shell that `exec`s its last command, `timeout 30 clippy ...` from Git Bash,
/// leaves the wrapper's parent gone), the one above another process on the same console, else a
/// live agent the environment names by pid (`CLAUDE_PID`).
pub fn find_agent(
    table: &[crate::private::Proc],
    me: u32,
    console: &[u32],
    named: &[u32],
) -> Option<u32> {
    if let Some(a) = agent_above(table, me) {
        return Some(a);
    }
    let mut seen: Vec<u32> = Vec::new();
    for pid in console.iter().filter(|p| **p != me) {
        if let Some(a) = agent_above(table, *pid)
            && !seen.contains(&a)
        {
            seen.push(a);
        }
    }
    if seen.len() == 1 {
        return seen.first().copied();
    }
    named.iter().copied().find(|pid| {
        table
            .iter()
            .any(|p| p.pid == *pid && AGENT_EXES.contains(&p.name.to_ascii_lowercase().as_str()))
    })
}

/// The nearest coding agent CLI above process `me` in `table` (at most 16 steps up), None when
/// a person's own shell started it or the chain breaks at a process that has ended.
pub fn agent_above(table: &[crate::private::Proc], me: u32) -> Option<u32> {
    let mut at = table.iter().find(|p| p.pid == me)?.ppid;
    for _ in 0..16 {
        let p = table.iter().find(|p| p.pid == at)?;
        if AGENT_EXES.contains(&p.name.to_ascii_lowercase().as_str()) {
            return Some(p.pid);
        }
        if p.ppid == at {
            return None;
        }
        at = p.ppid;
    }
    None
}

/// Shells, and the wrappers a command line puts before a program, that a person's terminal
/// runs a command through (lower case).
const SHELL_EXES: [&str; 16] = [
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "bash.exe",
    "sh.exe",
    "zsh.exe",
    "dash.exe",
    "fish.exe",
    "nu.exe",
    "winpty.exe",
    "env.exe",
    "timeout.exe",
    "time.exe",
    "nohup.exe",
    "xargs.exe",
    "busybox.exe",
];

/// The terminal `me` was typed in, when no coding agent is above it: the outermost of the
/// shells straight above it. A POSIX shell (Git Bash) runs each command through a fork of its
/// own, a new process every time; the shell the terminal started stays, so every command typed
/// in one terminal gets the same id, and a second terminal another one. None when the process
/// above is no shell (a program started it).
pub fn shell_session(table: &[crate::private::Proc], me: u32) -> Option<u32> {
    let mut at = table.iter().find(|p| p.pid == me)?.ppid;
    let mut outer = None;
    for _ in 0..16 {
        let Some(p) = table.iter().find(|p| p.pid == at) else {
            break;
        };
        if !SHELL_EXES.contains(&p.name.to_ascii_lowercase().as_str()) {
            break;
        }
        outer = Some(p.pid);
        if p.ppid == at || p.ppid == 0 {
            break;
        }
        at = p.ppid;
    }
    outer
}

/// Environment variables a coding agent sets for the commands it runs, seen on this PC or in
/// the agent's own code: Claude Code, Codex, Gemini CLI.
const AGENT_ENV_VARS: [&str; 6] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_PID",
    "CODEX_CI",
    "CODEX_SANDBOX_NETWORK_DISABLED",
    "GEMINI_CLI",
];

/// Editors whose built-in agent runs commands in a terminal of theirs (lower case).
const IDE_EXES: [&str; 4] = [
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
];

/// Shells a person types commands in (the wrappers of [`SHELL_EXES`] are not).
const TYPED_SHELLS: [&str; 9] = [
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "bash.exe",
    "sh.exe",
    "zsh.exe",
    "dash.exe",
    "fish.exe",
    "nu.exe",
];

/// Whether an agent's mark is in the environment `get` reads (pure).
pub fn agent_env(get: &dyn Fn(&str) -> Option<String>) -> bool {
    AGENT_ENV_VARS
        .iter()
        .any(|k| get(k).is_some_and(|v| !v.trim().is_empty()))
}

/// Whether this same program (by `me`'s file name, or `brand_exe`, its released name) is above
/// process `me` (pure): a command typed into a shell that clippy itself started (`launch`) is the
/// agent's, whatever program hosts the agent, and a copy under another name changes nothing.
pub fn own_above(table: &[crate::private::Proc], me: u32, brand_exe: &str) -> bool {
    let Some(mine) = table.iter().find(|p| p.pid == me) else {
        return false;
    };
    let own = mine.name.to_ascii_lowercase();
    let brand = brand_exe.to_ascii_lowercase();
    let mut at = mine.ppid;
    for _ in 0..24 {
        let Some(p) = table.iter().find(|p| p.pid == at && p.pid != me) else {
            return false;
        };
        let name = p.name.to_ascii_lowercase();
        if name == own || name == brand {
            return true;
        }
        if p.ppid == at || p.ppid == 0 {
            return false;
        }
        at = p.ppid;
    }
    false
}

/// Whether an editor that runs an agent ([`IDE_EXES`]) is above process `me` (pure).
pub fn ide_above(table: &[crate::private::Proc], me: u32) -> bool {
    let mut at = me;
    for _ in 0..24 {
        let Some(p) = table.iter().find(|p| p.pid == at) else {
            return false;
        };
        if at != me && IDE_EXES.contains(&p.name.to_ascii_lowercase().as_str()) {
            return true;
        }
        if p.ppid == at || p.ppid == 0 {
            return false;
        }
        at = p.ppid;
    }
    false
}

/// Whether the chain of parents above `me` breaks (a parent has ended, or its pid now names a
/// process started after its child) before it reaches a shell a person types in whose own
/// parent is alive: what a command run by an agent and left behind looks like (pure; `born`
/// is a process's start time, 0 unknown).
pub fn orphaned(table: &[crate::private::Proc], me: u32, born: &dyn Fn(u32) -> u64) -> bool {
    let Some(mut child) = table.iter().find(|p| p.pid == me) else {
        return true;
    };
    for _ in 0..24 {
        let at = child.ppid;
        if at == 0 || at == child.pid {
            return true;
        }
        let Some(p) = table.iter().find(|p| p.pid == at) else {
            return true;
        };
        let (b_child, b_parent) = (born(child.pid), born(p.pid));
        if b_child != 0 && b_parent > b_child {
            return true;
        }
        if TYPED_SHELLS.contains(&p.name.to_ascii_lowercase().as_str()) {
            let alive = table.iter().any(|q| q.pid == p.ppid && q.pid != p.pid)
                && (born(p.pid) == 0 || born(p.ppid) <= born(p.pid));
            if alive {
                return false;
            }
        }
        child = p;
    }
    true
}

/// Whether this process's input is a console a person types in (not a pipe, a file or NUL).
fn stdin_is_console() -> bool {
    use windows::Win32::System::Console::{
        CONSOLE_MODE, GetConsoleMode, GetStdHandle, STD_INPUT_HANDLE,
    };
    // SAFETY: pure queries of this process's own handle.
    unsafe {
        let Ok(h) = GetStdHandle(STD_INPUT_HANDLE) else {
            return false;
        };
        let mut mode = CONSOLE_MODE::default();
        GetConsoleMode(h, &mut mode).is_ok()
    }
}

/// Whether THIS process may have been started by a coding agent (its shell tool, or as its MCP
/// server), rather than typed by a person in their own terminal: an agent above it, an agent's
/// mark in its environment, an editor that runs agents above it, clippy itself above it (a
/// shell `launch` started), a start on a hidden desktop, a broken chain of parents, or input
/// that is no console. Guards the owner's own settings against an agent's command, not against
/// a program that edits the settings file.
pub fn started_by_agent() -> bool {
    let table = crate::private::snapshot();
    let me = std::process::id();
    !stdin_is_console()
        || agent_env(&|k| std::env::var(k).ok())
        || find_agent(&table, me, &console_pids(), &[]).is_some()
        || ide_above(&table, me)
        || own_above(&table, me, &crate::ext::brand().exe())
        || on_hidden()
        || orphaned(&table, me, &crate::private::created)
}

/// The desktop this thread works on, as a ref records it: a hidden desktop's name, `ghost` for
/// a call on the ghost apps, `real` for the owner's own.
pub fn here_key() -> String {
    if ghost() {
        return "ghost".into();
    }
    let n = NAME.with(|n| n.borrow().clone());
    if n.is_empty() { "real".into() } else { n }
}

/// This agent's hidden desktop (`<desktop base>-<agent id>`).
pub fn headless_name() -> String {
    format!("{}-{}", headless_base(), agent_id())
}

const GENERIC_ALL: u32 = 0x1000_0000;

thread_local! {
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static GHOST: Cell<bool> = const { Cell::new(false) };
    static NAME: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Whether this call works on the ghost apps (`desktop=ghost`, `ghost.rs`): the owner's own
/// desktop, but only the windows of apps `launch` started as ghosts are seen and touched, their
/// pictures are Windows' capture of the one window, and input is posted to them. The owner's
/// screen, pointer, keyboard, clipboard and foreground window are as out of reach as on a
/// hidden desktop.
pub fn ghost() -> bool {
    GHOST.with(Cell::get)
}

/// Run `f` as a call on the ghost apps, on this thread.
pub fn as_ghost<T>(f: impl FnOnce() -> T) -> T {
    let was = GHOST.with(|g| g.replace(true));
    let name = NAME.with(|n| std::mem::replace(&mut *n.borrow_mut(), "ghost".into()));
    let out = f();
    GHOST.with(|g| g.set(was));
    NAME.with(|n| *n.borrow_mut() = name);
    out
}

/// Run `f` as a call on the ghost apps from a thread that is on a hidden desktop (a worker's):
/// on a thread of its own, put on the owner's desktop first.
pub fn on_ghost_thread<T: Send>(f: impl FnOnce() -> T + Send) -> Result<T, String> {
    let name = crate::util::wide("Default");
    // SAFETY: a NUL-terminated name; the handle is closed below, once no thread is on it.
    let d = unsafe {
        OpenDesktopW(
            PCWSTR(name.as_ptr()),
            DESKTOP_CONTROL_FLAGS(0),
            false,
            GENERIC_ALL,
        )
    }
    .map_err(|e| format!("the owner's desktop: {}", e.message()))?;
    let raw = d.0 as isize;
    let out = std::thread::scope(|s| {
        s.spawn(move || {
            // SAFETY: the handle opened above; the thread has no window or hook yet.
            unsafe { SetThreadDesktop(HDESK(raw as *mut _)) }
                .map_err(|e| format!("the owner's desktop: {}", e.message()))?;
            Ok(as_ghost(f))
        })
        .join()
        .unwrap_or_else(|_| {
            Err("the call to the ghost app stopped with an error: try again".into())
        })
    });
    // the thread that was on it has ended: the handle is let go (as built one leaked per call)
    // SAFETY: the handle opened above, used by no thread now.
    unsafe {
        let _ = CloseDesktop(d);
    }
    out
}

/// Run `f` on a fresh thread placed on desktop `name` (None: no such desktop, or the thread
/// can't go there). A window of another desktop answers few questions (its visibility, its
/// process) to a process none of whose threads is on that desktop: the thread puts this one
/// there for `f`. The handle is closed once the thread has ended.
pub fn on_desktop<T: Send>(name: &str, f: impl FnOnce() -> T + Send) -> Option<T> {
    let d = Desk::open(name)?;
    let raw = d.h.0 as isize;
    std::thread::scope(|s| {
        s.spawn(move || {
            // SAFETY: the handle opened above, alive until after the join; a fresh thread.
            unsafe { SetThreadDesktop(HDESK(raw as *mut _)) }.ok()?;
            Some(f())
        })
        .join()
        .ok()
        .flatten()
    })
}

/// "" on the owner's desktop, "-<name>" on a hidden one: keeps each desktop's refs and last
/// picture's mapping (CLI mode) in files of their own.
pub fn file_tag() -> String {
    NAME.with(|n| {
        let n = n.borrow();
        if n.is_empty() {
            String::new()
        } else {
            format!("-{n}")
        }
    })
}

/// The name of the desktop the calling thread is on, as Windows gives it ("Default" is the
/// owner's own; a process started by `launch` is born on the hidden one). None if unreadable.
pub fn thread_desktop() -> Option<String> {
    use windows::Win32::System::StationsAndDesktops::{
        GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
    };
    use windows::Win32::System::Threading::GetCurrentThreadId;
    // SAFETY: the thread's own desktop handle (not ours to close); the name goes into our buffer.
    unsafe {
        let d = GetThreadDesktop(GetCurrentThreadId()).ok()?;
        let mut buf = [0u16; 128];
        let mut need = 0u32;
        GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(d.0),
            UOI_NAME,
            Some(buf.as_mut_ptr().cast()),
            (buf.len() * 2) as u32,
            Some(&mut need),
        )
        .ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Whether this thread works on a hidden desktop: it entered one ([`Desk::enter`]), or the
/// whole process was born on one (this program run by an app that `launch` started: its
/// "real" desktop is the hidden one, and SendInput from there would still land on the owner's
/// screen). Asked of Windows once per thread, not only remembered.
pub fn on_hidden() -> bool {
    thread_local! {
        static BORN_HIDDEN: bool =
            thread_desktop().is_some_and(|d| !d.eq_ignore_ascii_case("Default"));
    }
    HIDDEN.with(Cell::get) || BORN_HIDDEN.with(|b| *b)
}

/// Real input (SendInput, the real pointer, the clipboard) answers this on a hidden desktop:
/// it would reach the owner's desktop, not the app's.
pub fn guard_real(what: &str) -> Result<(), String> {
    if ghost() {
        return Err(format!(
            "{what} uses the owner's real pointer, keyboard or clipboard: not for a ghost app. Use act (UI Automation) or input's window-targeted clicks and keys"
        ));
    }
    if on_hidden() {
        Err(format!(
            "{what} uses the owner's real pointer, keyboard or clipboard: not on a headless desktop. Use act (UI Automation) or input's window-targeted clicks and keys; desktop=real to work on the owner's screen"
        ))
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The owner's own desktop.
    Real,
    /// A hidden desktop of this name in the owner's session.
    Hidden(String),
    /// The AI's own Windows session.
    Session,
    /// The ghost apps on the owner's desktop ([`ghost`]).
    Ghost,
}

/// Valid desktop names: letters, digits, `_` and `-`, up to 64; never the system's own.
pub fn valid_name(n: &str) -> bool {
    let l = n.to_ascii_lowercase();
    !n.is_empty()
        && n.len() <= 64
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !matches!(l.as_str(), "winlogon" | "screen-saver" | "disconnect")
}

/// What a call's `desktop` argument means. No argument = headless while the setting is on,
/// the owner's desktop while it is off.
pub fn parse_target(arg: Option<&str>, headless_on: bool) -> Result<Target, String> {
    let Some(a) = arg.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(if headless_on {
            Target::Hidden(headless_name())
        } else {
            Target::Real
        });
    };
    match a.to_ascii_lowercase().as_str() {
        "real" | "owner" | "screen" => Ok(Target::Real),
        "default" => Err(
            "desktop=default: the default is the hidden desktop or the owner's screen by the Headless apps switch: say headless or real".into(),
        ),
        "headless" | "hidden" => Ok(Target::Hidden(headless_name())),
        "session" | "ai" => Ok(Target::Session),
        "ghost" => Ok(Target::Ghost),
        _ if valid_name(a) => Ok(Target::Hidden(a.into())),
        _ => Err(format!(
            "desktop {a:?}: headless, ghost, real, session, or a desktop name of letters, digits, - and _"
        )),
    }
}

/// `%LOCALAPPDATA%\<settings folder>` ([`crate::ext::Brand::settings_dir`]): the settings file
/// lives here.
pub fn settings_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|l| std::path::Path::new(&l).join(crate::ext::brand().settings_dir))
}

/// The "Headless apps" setting: on unless `<PREFIX>_HEADLESS` says off, the extension's switch
/// ([`crate::ext::AppSwitch`]: the owner's last word, when they have touched it) or
/// `<program> headless off` (`settings.json`) says false. Read at every call, so the switch
/// needs no restart.
pub fn headless_enabled() -> bool {
    if let Some(v) = crate::ext::env_var("HEADLESS") {
        return !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        );
    }
    headless_from(app_switch().as_deref(), own_switch().as_deref())
}

/// The extension's switch file, as text.
fn app_switch() -> Option<String> {
    crate::ext::ext()
        .headless_switch
        .as_ref()
        .and_then(|s| (s.read)())
}

/// clippy's own `settings.json` (`<program> headless off`), as text.
fn own_switch() -> Option<String> {
    #[cfg(test)]
    if let Some(t) = TEST_SETTINGS.with(|s| s.borrow().clone()) {
        return Some(t);
    }
    settings_dir().and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
}

#[cfg(test)]
thread_local! {
    /// A test's stand-in for `settings.json`, on its own thread: the owner's file is never read
    /// or written by a test.
    pub static TEST_SETTINGS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The owner's questions that have an off switch (`<program> asks post|upload on|off`). The
/// spend question has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Before a press that publishes or sends as the owner.
    Post,
    /// Before a file of theirs goes up to a site.
    Upload,
}

impl Ask {
    /// Its key in `settings.json`.
    fn key(self) -> &'static str {
        match self {
            Ask::Post => "ask_post",
            Ask::Upload => "ask_upload",
        }
    }

    /// Its word on the command line.
    pub fn word(self) -> &'static str {
        match self {
            Ask::Post => "post",
            Ask::Upload => "upload",
        }
    }
}

/// Whether the owner is asked `q` (on unless they turned it off): read at every call, so the
/// switch needs no restart.
pub fn asks(q: Ask) -> bool {
    asks_from(own_switch().as_deref(), q)
}

/// [`asks`] for a settings file's text (pure): off only when it says false.
pub fn asks_from(own: Option<&str>, q: Ask) -> bool {
    own.and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|v| v.get(q.key()).and_then(Value::as_bool))
        != Some(false)
}

/// Write the owner's switch for `q`. Only their own command line calls this
/// (`cli::asks_refusal` says when it may not).
pub fn set_asks(q: Ask, on: bool) -> Result<(), String> {
    set_own_switch(q.key(), on)
}

fn switch_of(text: Option<&str>) -> Option<bool> {
    serde_json::from_str::<Value>(text?)
        .ok()
        .and_then(|v| v.get("headless_apps").and_then(Value::as_bool))
}

/// Headless is ON unless one of the two switches says off: the extension's switch or
/// `<program> headless off` (`settings.json`). As built the app's file was read FIRST and the
/// other only when the app's had no such key - and an app that writes the key (true) with every
/// save made `<program> headless off` answer "off" and change nothing.
pub fn headless_from(app: Option<&str>, own: Option<&str>) -> bool {
    switch_of(app) != Some(false) && switch_of(own) != Some(false)
}

/// Which switch holds headless off, for `<program> headless`: None when it is on.
pub fn headless_off_by() -> Option<String> {
    if switch_of(own_switch().as_deref()) == Some(false) {
        return Some(format!("{} headless off", crate::ext::brand().program));
    }
    let label = crate::ext::ext().headless_switch.as_ref()?.label;
    (switch_of(app_switch().as_deref()) == Some(false)).then(|| label.to_string())
}

/// Write the setting (what the app's "Headless apps" switch does).
pub fn set_headless_enabled(on: bool) -> Result<(), String> {
    set_own_switch("headless_apps", on)
}

/// Set `key` of clippy's own `settings.json` to `on`, keeping the rest of the file.
fn set_own_switch(key: &str, on: bool) -> Result<(), String> {
    set_own_value(key, Value::Bool(on))
}

/// Clippy's own `settings.json`, as text (a test's stand-in in the tests).
pub fn own_settings() -> Option<String> {
    own_switch()
}

/// Set `key` of clippy's own `settings.json` to `value`, keeping the rest of the file.
pub fn set_own_value(key: &str, value: Value) -> Result<(), String> {
    #[cfg(test)]
    if TEST_SETTINGS.with(|s| s.borrow().is_some()) {
        return TEST_SETTINGS.with(|s| {
            let mut s = s.borrow_mut();
            let mut v = s
                .as_deref()
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| serde_json::json!({}));
            v[key] = value;
            *s = Some(v.to_string());
            Ok(())
        });
    }
    let d = settings_dir().ok_or("LOCALAPPDATA is not set")?;
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let f = d.join("settings.json");
    let mut v = std::fs::read_to_string(&f)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    v[key] = value;
    std::fs::write(&f, v.to_string()).map_err(|e| format!("{}: {e}", f.display()))
}

/// The DevTools setting (`<program> devtools on|off`, `settings.json` `"devtools"`): on unless
/// turned off. On, clippy's own browser is started with a DevTools port on loopback, the only
/// way to a LIVE picture of its page on a hidden desktop (Windows does not redraw it there). The
/// port asks for no password: any program of this PC, under any account, can drive that browser
/// and its sign-ins while it runs. Off, it is started with none: `web`, `ui_tree` and `act` read
/// and drive it as before, and a picture of its page is a still. Read at every launch; a
/// browser running keeps how it was started.
pub fn devtools_enabled() -> bool {
    devtools_from(own_switch().as_deref())
}

/// [`devtools_enabled`] for a settings file's text (pure): off only when it says false.
pub fn devtools_from(own: Option<&str>) -> bool {
    own.and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|v| v.get("devtools").and_then(Value::as_bool))
        != Some(false)
}

/// Write the DevTools setting.
pub fn set_devtools_enabled(on: bool) -> Result<(), String> {
    set_own_switch("devtools", on)
}

/// The desktops of this session's window station that a call may name (the system's own
/// left out), as Windows lists them.
pub fn existing() -> Vec<String> {
    use windows::Win32::System::StationsAndDesktops::{EnumDesktopsW, GetProcessWindowStation};
    unsafe extern "system" fn each(
        name: windows::core::PCWSTR,
        lp: windows::Win32::Foundation::LPARAM,
    ) -> windows::core::BOOL {
        // SAFETY: lp is the &mut Vec below, alive for the whole enumeration; the name is a
        // NUL-terminated string Windows gives.
        unsafe {
            if let Ok(n) = name.to_string() {
                (*(lp.0 as *mut Vec<String>)).push(n);
            }
        }
        true.into()
    }
    let mut out: Vec<String> = Vec::new();
    // SAFETY: the station handle is this process's own (not to be closed); the callback only
    // pushes into `out`.
    unsafe {
        if let Ok(ws) = GetProcessWindowStation() {
            let _ = EnumDesktopsW(
                Some(ws),
                Some(each),
                windows::Win32::Foundation::LPARAM(&mut out as *mut Vec<String> as isize),
            );
        }
    }
    out.retain(|n| valid_name(n));
    out
}

/// An open desktop handle; closed on drop (the desktop lives while a handle or a thread is on it).
pub struct Desk {
    h: HDESK,
    pub name: String,
}

impl Drop for Desk {
    fn drop(&mut self) {
        // SAFETY: a handle this struct owns.
        unsafe {
            let _ = CloseDesktop(self.h);
        }
    }
}

impl Desk {
    /// Open the desktop of this name in the owner's window station, making it if it isn't there.
    pub fn create(name: &str) -> Result<Desk, String> {
        if !valid_name(name) {
            return Err(format!("{name:?} is not a usable desktop name"));
        }
        let w = crate::util::wide(name);
        // SAFETY: a NUL-terminated name; the handle is wrapped at once.
        let h = unsafe {
            CreateDesktopW(
                PCWSTR(w.as_ptr()),
                PCWSTR::null(),
                None,
                DESKTOP_CONTROL_FLAGS(0),
                GENERIC_ALL,
                None,
            )
        }
        .map_err(|e| format!("CreateDesktop {name}: {}", e.message()))?;
        Ok(Desk {
            h,
            name: name.into(),
        })
    }

    /// Open one that exists (None when no such desktop).
    pub fn open(name: &str) -> Option<Desk> {
        if !valid_name(name) {
            return None;
        }
        let w = crate::util::wide(name);
        // SAFETY: a NUL-terminated name; the handle is wrapped at once.
        let h = unsafe {
            OpenDesktopW(
                PCWSTR(w.as_ptr()),
                DESKTOP_CONTROL_FLAGS(0),
                false,
                GENERIC_ALL,
            )
        }
        .ok()?;
        Some(Desk {
            h,
            name: name.into(),
        })
    }

    /// Move the calling thread here. Only possible before the thread makes a window or a hook:
    /// call it first thing on a fresh thread.
    pub fn enter(&self) -> Result<(), String> {
        // SAFETY: a desktop handle we own.
        unsafe { SetThreadDesktop(self.h) }
            .map_err(|e| format!("SetThreadDesktop {}: {}", self.name, e.message()))?;
        HIDDEN.with(|c| c.set(true));
        NAME.with(|n| *n.borrow_mut() = self.name.clone());
        Ok(())
    }

    /// Start a program on this desktop; its window can only show here. Returns its pid and when
    /// it was born (read from its own handle: the pid alone can name another process later).
    pub fn launch(&self, command_line: &str, cwd: Option<&str>) -> Result<(u32, u64), String> {
        launch_at(Some(&self.name), command_line, cwd, false, false)
    }

    /// [`Desk::launch`], and with `job` the program (and all it starts) goes into this
    /// process's job: Windows ends them when this process ends, however it ends ([`job`]).
    pub fn launch_held(
        &self,
        command_line: &str,
        cwd: Option<&str>,
        job: bool,
    ) -> Result<(u32, u64), String> {
        launch_at(Some(&self.name), command_line, cwd, job, false)
    }
}

/// The subsystem a program's file says it runs in (2: windows, 3: a console), None when the
/// file can't be read as a program.
pub fn pe_subsystem(bytes: &[u8]) -> Option<u16> {
    let at = |o: usize, n: usize| bytes.get(o..o + n);
    if at(0, 2)? != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(at(0x3C, 4)?.try_into().ok()?) as usize;
    if at(pe, 4)? != b"PE\0\0" {
        return None;
    }
    // the optional header's Subsystem sits at the same place in PE32 and PE32+
    Some(u16::from_le_bytes(at(pe + 0x5C, 2)?.try_into().ok()?))
}

/// Whether a command line starts a console program (or a batch file, which `cmd` runs). False
/// when that can't be told.
fn starts_console(command_line: &str) -> bool {
    let (program, _) = split_program(command_line);
    let lower = program.to_ascii_lowercase();
    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        return true;
    }
    let path = if program.contains(['\\', '/', ':']) {
        let p = std::path::PathBuf::from(program);
        if p.extension().is_none() {
            p.with_extension("exe")
        } else {
            p
        }
    } else {
        let name = crate::util::wide(program);
        let ext = crate::util::wide(".exe");
        let mut buf = vec![0u16; 1024];
        // SAFETY: NUL-terminated strings and a buffer of the length given.
        let n = unsafe {
            windows::Win32::Storage::FileSystem::SearchPathW(
                PCWSTR::null(),
                PCWSTR(name.as_ptr()),
                PCWSTR(ext.as_ptr()),
                Some(&mut buf),
                None,
            )
        } as usize;
        if n == 0 || n >= buf.len() {
            return false;
        }
        std::path::PathBuf::from(String::from_utf16_lossy(&buf[..n]))
    };
    let mut head = vec![0u8; 4096];
    let read = std::fs::File::open(&path)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);
    head.truncate(read);
    pe_subsystem(&head) == Some(3)
}

/// How `command_line` starts in a console window of its own on the desktop it is started on:
/// `(line, through conhost)`. None: not a console program.
pub fn own_console_line(command_line: &str) -> Option<(String, bool)> {
    if !starts_console(command_line) {
        return None;
    }
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let handoff = console_handoff(delegation_console_set(), crate::doctor::os::build());
    Some(console_line(command_line, &windir, handoff))
}

/// The line of a console program (pure): where Windows can hand a new console to another
/// terminal (`handoff`: a "default terminal" app would open it on the OWNER's screen),
/// `conhost.exe` run directly and told not to (`-ForceNoHandoff`); elsewhere the program itself,
/// given a new console the plain way (a conhost from before the feature does not know the
/// switch, and may take it for the program to run).
pub fn console_line(command_line: &str, windir: &str, handoff: bool) -> (String, bool) {
    let line = command_line.trim();
    if handoff {
        (
            format!("\"{windir}\\System32\\conhost.exe\" -ForceNoHandoff -- {line}"),
            true,
        )
    } else {
        (line.to_string(), false)
    }
}

/// Whether a new console may be handed to another terminal (pure): the owner chose a default
/// terminal (`DelegationConsole` is set), or the build has the feature (Windows 11, 22000 on).
pub fn console_handoff(delegation_set: bool, build: u32) -> bool {
    delegation_set || build >= 22000
}

/// Whether `HKCU\Console\%%Startup` has a `DelegationConsole` value (the default terminal the
/// owner picked; Windows 10 builds with the feature write it there).
fn delegation_console_set() -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let sub = crate::util::wide(r"Console\%%Startup");
    let name = crate::util::wide("DelegationConsole");
    let mut bytes = 0u32;
    // SAFETY: NUL-terminated names; no buffer, only its size asked for.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
    };
    r == ERROR_SUCCESS
}

/// The job the apps an MCP server starts are held in: it is closed when the server's process
/// ends, crashed or killed included, and Windows then ends every process in it (nothing is left
/// running on a hidden desktop where nobody can see it). A process in it may still start one
/// that breaks away (it asks for that itself).
pub fn job() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    static JOB: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let h = *JOB.get_or_init(|| {
        // SAFETY: an unnamed job this process holds for its whole life (never closed: closing
        // it is what ends its processes, and that is for the process's end).
        unsafe {
            let Ok(j) = CreateJobObjectW(None, PCWSTR::null()) else {
                return 0;
            };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            if SetInformationJobObject(
                j,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_err()
            {
                let _ = windows::Win32::Foundation::CloseHandle(j);
                return 0;
            }
            j.0 as isize
        }
    });
    (h != 0).then_some(windows::Win32::Foundation::HANDLE(h as *mut _))
}

/// Start a program on the desktop of this name in the owner's window station (None: this
/// process's own). Never with this process's handles: a console program gets a console of its
/// own ([`own_console_line`]) and every program empty standard handles, so nothing it writes
/// reaches the MCP channel and no caller's pipe is held open by it. `job`: into [`job`].
/// Returns its pid and when it was born.
fn launch_at(
    desktop: Option<&str>,
    command_line: &str,
    cwd: Option<&str>,
    job: bool,
    // its first window shows without becoming the active one
    unfocused: bool,
) -> Result<(u32, u64), String> {
    use windows::Win32::System::Threading::{
        CREATE_SUSPENDED, DETACHED_PROCESS, ResumeThread, STARTF_USESHOWWINDOW,
        STARTF_USESTDHANDLES,
    };
    let mut dt = desktop.map(|d| crate::util::wide(&format!("WinSta0\\{d}")));
    let (line, console, host) = match own_console_line(command_line) {
        Some((l, host)) => (l, true, host),
        None => (command_line.to_string(), false, false),
    };
    let mut cmd = crate::util::wide(&line);
    let cwd_w = cwd.map(crate::util::wide);
    // the console window is titled for the program, not for its host
    let mut title = console.then(|| crate::util::wide(command_line.trim()));
    let si = STARTUPINFOW {
        lpTitle: title
            .as_mut()
            .map(|t| PWSTR(t.as_mut_ptr()))
            .unwrap_or(PWSTR::null()),
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: dt
            .as_mut()
            .map(|d| PWSTR(d.as_mut_ptr()))
            .unwrap_or(PWSTR::null()),
        // empty standard handles: never this process's own (bInheritHandles stays false)
        dwFlags: if unfocused {
            STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW
        } else {
            STARTF_USESTDHANDLES
        },
        // (read only with STARTF_USESHOWWINDOW)
        wShowWindow: windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE.0 as u16,
        ..Default::default()
    };
    let held = if job { self::job() } else { None };
    let mut flags = CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_PROCESS_GROUP;
    if !console {
        // a program not known to be a console one never shares this process's console
        flags |= DETACHED_PROCESS;
    } else if !host {
        // a console program started the plain way: a console window of its own
        flags |= windows::Win32::System::Threading::CREATE_NEW_CONSOLE;
    }
    if held.is_some() {
        flags |= CREATE_SUSPENDED;
    }
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: writable NUL-terminated buffers that outlive the call; handles closed below.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            flags,
            None,
            cwd_w
                .as_ref()
                .map(|c| PCWSTR(c.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            &si,
            &mut pi,
        )
        .map_err(|e| format!("couldn't start it: {}", e.message()))?;
        if let Some(j) = held {
            // in the job before its first instruction: what it starts is in it too
            let _ = windows::Win32::System::JobObjects::AssignProcessToJobObject(j, pi.hProcess);
            ResumeThread(pi.hThread);
        }
        let born = crate::private::created_of(pi.hProcess);
        let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
        // the program asked for is the console host's child: that one is the app (its windows,
        // its tree; the host goes when it ends)
        let got = if host {
            console_client(pi.dwProcessId, born, pi.hProcess)
        } else {
            None
        };
        let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
        Ok(got.unwrap_or((pi.dwProcessId, born)))
    }
}

/// The program a console host started (its first child born after it), waited for up to 2 s
/// or until the host ends.
fn console_client(
    host: u32,
    host_born: u64,
    h: windows::Win32::Foundation::HANDLE,
) -> Option<(u32, u64)> {
    use windows::Win32::System::Threading::WaitForSingleObject;
    let t0 = std::time::Instant::now();
    while t0.elapsed() < std::time::Duration::from_secs(2) {
        if let Some(c) = crate::private::snapshot()
            .into_iter()
            .filter(|p| p.ppid == host)
            .map(|p| (p.pid, crate::private::created(p.pid)))
            .find(|(_, b)| *b != 0 && *b >= host_born)
        {
            return Some(c);
        }
        // SAFETY: a wait on a process handle this function's caller holds open.
        if unsafe { WaitForSingleObject(h, 15) }.0 == 0 {
            return None; // the host has ended
        }
    }
    None
}

/// Start a program on the OWNER's own desktop, named outright, from any thread (a tool's
/// thread is on a hidden one, and a program started with no desktop named may be born there).
/// Only for what the owner must see and do themselves (`web action=owner`).
pub fn launch_on_owner(command_line: &str) -> Result<(u32, u64), String> {
    launch_at(Some("Default"), command_line, None, false, true)
}

/// Start this program again on `desktop` with no window of its own, none of this process's
/// handles and, where Windows allows it, outside this process's job: it stays when the agent's
/// session ends (the helper that watches a sign-in: `signin.rs`).
pub fn launch_quiet(desktop: &str, args: &str) -> Result<(), String> {
    use windows::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, PROCESS_CREATION_FLAGS,
    };
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let line = format!("\"{}\" {args}", me.display());
    let mut dt = crate::util::wide(&format!("WinSta0\\{desktop}"));
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(dt.as_mut_ptr()),
        ..Default::default()
    };
    let mut last = String::new();
    for job in [CREATE_BREAKAWAY_FROM_JOB, PROCESS_CREATION_FLAGS(0)] {
        let mut cmd = crate::util::wide(&line);
        let mut pi = PROCESS_INFORMATION::default();
        // SAFETY: writable NUL-terminated buffers that outlive the call; handles closed at once.
        unsafe {
            match CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmd.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | job,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            ) {
                Ok(()) => {
                    let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
                    let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
                    return Ok(());
                }
                Err(e) => last = e.message(),
            }
        }
    }
    Err(format!("couldn't start the sign-in helper: {last}"))
}

/// Start a program in the ordinary way (this session's own desktop, visible there).
pub fn launch_plain(command_line: &str, cwd: Option<&str>) -> Result<u32, String> {
    launch_at(None, command_line, cwd, false, false).map(|(pid, _)| pid)
}

/// The program a command line starts and the rest of the line (from the first character after
/// the program): a quoted first run, or the first word.
pub fn split_program(cmd: &str) -> (&str, &str) {
    let cmd = cmd.trim_start();
    if let Some(rest) = cmd.strip_prefix('"') {
        return match rest.find('"') {
            Some(end) => (&rest[..end], &rest[end + 1..]),
            None => (rest, ""),
        };
    }
    match cmd.find(char::is_whitespace) {
        Some(end) => (&cmd[..end], &cmd[end..]),
        None => (cmd, ""),
    }
}

/// A command line whose program is a bare name CreateProcess can't find (`msedge.exe`, `chrome`,
/// `winword`: installed, not on PATH), with the program's full path from Windows' "App Paths"
/// in its place - the way the Run box and `start` find it. None when the line is fine as it is:
/// a program named with a folder, one on the search path, one App Paths doesn't know.
/// `on_path` / `app_path` are the two questions asked of Windows (given, for the tests).
pub fn app_paths_line_with(
    cmd: &str,
    on_path: impl Fn(&str) -> bool,
    app_path: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let (program, rest) = split_program(cmd);
    if program.is_empty() || program.contains(['\\', '/', ':']) {
        return None;
    }
    let name = if program.contains('.') {
        program.to_string()
    } else {
        format!("{program}.exe")
    };
    if on_path(&name) {
        return None;
    }
    let full = app_path(&name)?;
    let full = full.trim().trim_matches('"').trim();
    if full.is_empty() {
        return None;
    }
    Some(format!("\"{full}\"{rest}"))
}

/// [`app_paths_line_with`] asking this PC.
pub fn app_paths_line(cmd: &str) -> Option<String> {
    app_paths_line_with(cmd, on_search_path, app_path)
}

/// Whether CreateProcess would find a bare program name (its folder, the current folder,
/// System32, Windows, PATH).
fn on_search_path(name: &str) -> bool {
    let name_w = crate::util::wide(name);
    let mut buf = [0u16; 4];
    // SAFETY: a NUL-terminated name and a buffer of the length given; only the count is used
    // (a count above the buffer's length is "found, needs more room").
    unsafe {
        windows::Win32::Storage::FileSystem::SearchPathW(
            PCWSTR::null(),
            PCWSTR(name_w.as_ptr()),
            PCWSTR::null(),
            Some(&mut buf),
            None,
        ) > 0
    }
}

/// Where Windows' "App Paths" says a program lives: this user's entry, then the machine's
/// (64-bit view, then 32-bit).
fn app_path(name: &str) -> Option<String> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RegGetValueW,
    };
    let sub = crate::util::wide(&format!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{name}"
    ));
    let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    [
        (HKEY_CURRENT_USER, REG_ROUTINE_FLAGS(0)),
        (HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS(0)),
        (HKEY_LOCAL_MACHINE, RRF_SUBKEY_WOW6432KEY),
    ]
    .into_iter()
    .find_map(|(root, view)| {
        let mut buf = vec![0u16; 1024];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: a NUL-terminated key name, a buffer and its size in bytes; the default value.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub.as_ptr()),
                PCWSTR::null(),
                kinds | view,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]);
        (!s.trim().is_empty()).then_some(s)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_program_name_windows_knows_by_app_paths_gets_its_full_path() {
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let known = |n: &str| (n == "msedge.exe").then(|| edge.to_string());
        let line = |cmd: &str| app_paths_line_with(cmd, |n| n == "charmap.exe", known);
        // the arguments stay as they were, the program is quoted (its folder has spaces)
        assert_eq!(
            line("msedge.exe --user-data-dir=C:\\p \"a b\"").as_deref(),
            Some(format!("\"{edge}\" --user-data-dir=C:\\p \"a b\"").as_str())
        );
        // without the extension, and quoted
        assert_eq!(
            line("msedge").as_deref(),
            Some(format!("\"{edge}\"").as_str())
        );
        assert_eq!(
            line("\"msedge.exe\" https://example.com").as_deref(),
            Some(format!("\"{edge}\" https://example.com").as_str())
        );
        // a registry value that is itself quoted
        let quoted = app_paths_line_with(
            "x.exe 1",
            |_| false,
            |_| Some(" \"C:\\a b\\x.exe\" ".into()),
        );
        assert_eq!(quoted.as_deref(), Some("\"C:\\a b\\x.exe\" 1"));
        // left alone: on the search path, named with a folder, unknown, empty
        assert_eq!(line("charmap.exe"), None);
        assert_eq!(line("charmap"), None);
        assert_eq!(line(r"C:\tools\msedge.exe --x"), None);
        assert_eq!(line(r".\msedge.exe"), None);
        assert_eq!(line("nothing-here.exe"), None);
        assert_eq!(line("  "), None);
    }

    #[test]
    fn either_switch_off_turns_headless_off() {
        let (on, off) = (
            r#"{"headless_apps": true, "x": 1}"#,
            r#"{"headless_apps": false}"#,
        );
        assert!(headless_from(None, None), "on by default");
        assert!(headless_from(Some(on), None) && headless_from(Some("{}"), Some(on)));
        assert!(!headless_from(Some(off), None), "the app's Settings switch");
        assert!(!headless_from(Some(off), Some(on)));
        // the case that was lost: the app's file says true (it always carries the key) and the
        // owner ran `<program> headless off`
        assert!(!headless_from(Some(on), Some(off)));
        assert!(!headless_from(None, Some(off)));
        // a file that isn't JSON, or a value that isn't a bool, switches nothing off
        assert!(headless_from(
            Some("not json"),
            Some(r#"{"headless_apps": "no"}"#)
        ));
    }

    #[test]
    fn the_agent_above_a_process_is_found_and_a_persons_shell_has_none() {
        let row = |pid, ppid, name: &str| crate::private::Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let table = vec![
            row(1, 0, "explorer.exe"),
            row(10, 1, "WindowsTerminal.exe"),
            row(11, 10, "pwsh.exe"),
            row(12, 11, "clippy.exe"), // the owner typed it
            row(20, 1, "claude.exe"),
            row(21, 20, "bash.exe"),
            row(22, 21, "clippy.exe"), // an agent's shell tool ran it
            row(23, 20, "clippy.exe"), // the agent's MCP server
            row(30, 1, "Codex.exe"),
            row(31, 30, "cmd.exe"),
            row(32, 31, "powershell.exe"),
            row(33, 32, "clippy.exe"),
        ];
        assert_eq!(agent_above(&table, 12), None);
        assert_eq!(agent_above(&table, 22), Some(20));
        assert_eq!(agent_above(&table, 23), Some(20));
        assert_eq!(agent_above(&table, 33), Some(30));
        assert_eq!(agent_above(&table, 999), None);
    }

    /// With no coding agent above, the commands typed in one terminal share its desktop (and its
    /// apps and refs): Git Bash runs each through a fork of its own, a new pid every time, so
    /// the parent alone would give each command a desktop of its own.
    #[test]
    fn the_terminal_a_person_types_in_is_one_session_whatever_its_shell_forks() {
        let row = |pid, ppid, name: &str| crate::private::Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let table = vec![
            row(1, 0, "explorer.exe"),
            row(10, 1, "WindowsTerminal.exe"),
            row(11, 10, "pwsh.exe"),
            row(12, 11, "clippy.exe"), // typed in PowerShell
            row(13, 11, "clippy.exe"), // the next command there
            row(20, 1, "mintty.exe"),
            row(21, 20, "bash.exe"), // Git Bash
            row(22, 21, "bash.exe"), // its fork for one command
            row(23, 22, "clippy.exe"),
            row(24, 21, "bash.exe"), // the fork for the next
            row(25, 24, "clippy.exe"),
            row(30, 10, "bash.exe"), // Git Bash in a terminal tab: its launcher
            row(31, 30, "bash.exe"),
            row(32, 31, "bash.exe"),
            row(33, 32, "clippy.exe"),
            row(40, 1, "python.exe"), // a program, not a person's shell
            row(41, 40, "clippy.exe"),
        ];
        assert_eq!(shell_session(&table, 12), Some(11));
        assert_eq!(shell_session(&table, 13), Some(11));
        // each command's own fork: one session all the same
        assert_eq!(shell_session(&table, 23), Some(21));
        assert_eq!(shell_session(&table, 25), Some(21));
        assert_eq!(
            shell_session(&table, 33),
            Some(30),
            "a second terminal, its own"
        );
        assert_eq!(shell_session(&table, 41), None);
        assert_eq!(shell_session(&table, 999), None);
    }

    /// `timeout 30 clippy ...` from Git Bash: the wrapper's shell has exec'd away, so the
    /// chain up from clippy breaks at a pid that is gone. The agent is then found above another
    /// process on the same console, or by the pid the environment names; never by a guess when
    /// two agents share the console, and never a named pid that is no agent.
    #[test]
    fn the_agent_is_found_past_a_wrapper_whose_parent_has_gone() {
        let row = |pid, ppid, name: &str| crate::private::Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let table = vec![
            row(1, 0, "explorer.exe"),
            row(20, 1, "claude.exe"),
            row(21, 20, "bash.exe"),    // the agent's shell, on the console
            row(40, 39, "timeout.exe"), // 39 (the bash that exec'd it) is gone
            row(41, 40, "clippy.exe"),  // me
            row(50, 1, "codex.exe"),
            row(51, 50, "cmd.exe"),
            row(60, 1, "pwsh.exe"), // a person's shell
        ];
        assert_eq!(agent_above(&table, 41), None, "the chain breaks");
        // another process on the console has the agent above it
        assert_eq!(find_agent(&table, 41, &[41, 40, 21], &[]), Some(20));
        // the console's other processes lead to two agents: not guessed, the named one taken
        assert_eq!(find_agent(&table, 41, &[41, 21, 51], &[]), None);
        assert_eq!(find_agent(&table, 41, &[41, 21, 51], &[50]), Some(50));
        // a named pid that is no agent (or gone) is not taken
        assert_eq!(find_agent(&table, 41, &[41], &[60, 77]), None);
        assert_eq!(find_agent(&table, 41, &[41], &[20]), Some(20));
        // the chain wins over the console
        assert_eq!(find_agent(&table, 21, &[21, 51], &[50]), Some(20));
    }

    /// The owner's switches are changed only from a terminal a person types in: an agent's mark
    /// in the environment, an editor that runs agents, or a chain of parents that breaks (an
    /// ended parent, a reused pid) before a typing shell with a live parent all say an agent.
    #[test]
    fn an_agents_mark_an_editor_or_a_broken_chain_says_an_agent() {
        let env = |set: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                set.iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        for mark in [
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_PID",
            "CODEX_CI",
            "CODEX_SANDBOX_NETWORK_DISABLED",
            "GEMINI_CLI",
        ] {
            let set: &'static [(&str, &str)] = Box::leak(Box::new([(mark, "1")]));
            assert!(agent_env(&env(set)), "{mark}");
        }
        assert!(!agent_env(&env(&[("PATH", "C:\\"), ("CLAUDECODE", " ")])));
        assert!(!agent_env(&env(&[])));

        let row = |pid, ppid, name: &str| crate::private::Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let table = vec![
            row(1, 0, "explorer.exe"),
            row(2, 1, "WindowsTerminal.exe"),
            row(3, 2, "pwsh.exe"),   // the owner's terminal
            row(4, 3, "clippy.exe"), // typed there
            row(5, 3, "python.exe"),
            row(6, 5, "clippy.exe"), // a script the owner ran there
            row(10, 1, "Code.exe"),
            row(11, 10, "pwsh.exe"),
            row(12, 11, "clippy.exe"), // an editor's terminal
            row(20, 19, "bash.exe"),   // 19 has ended: a shell left behind
            row(21, 20, "clippy.exe"),
            row(30, 29, "timeout.exe"), // its bash has ended
            row(31, 30, "clippy.exe"),
            row(40, 1, "svchost.exe"),
            row(41, 40, "clippy.exe"), // no shell at all above it
            row(50, 2, "cmd.exe"),     // pid 50 reused: started after its child
            row(51, 50, "clippy.exe"),
        ];
        assert!(!ide_above(&table, 4));
        assert!(ide_above(&table, 12));
        assert!(
            !own_above(&table, 4, "clippy.exe"),
            "typed in the owner's terminal"
        );
        assert!(!own_above(&table, 6, "clippy.exe"));
        let launched = vec![
            row(1, 0, "explorer.exe"),
            row(60, 1, "goose.exe"), // an agent host clippy doesn't know by name
            row(61, 60, "clippy.exe"), // its MCP server
            row(62, 61, "cmd.exe"),  // a shell the agent had clippy launch
            row(63, 62, "Clippy.exe"), // the command typed there by the agent's keys
            row(64, 62, "c.exe"),    // a copy of it under another name
        ];
        assert!(own_above(&launched, 63, "clippy.exe"));
        assert!(own_above(&launched, 64, "clippy.exe"), "a renamed copy");
        assert!(
            !own_above(&launched, 61, "clippy.exe"),
            "the server itself has no clippy above it"
        );
        assert!(
            !ide_above(&table, 10),
            "the editor itself is no agent above it"
        );
        let born = |pid: u32| match pid {
            50 => 900,
            51 => 500,
            _ => 100 + u64::from(pid),
        };
        assert!(!orphaned(&table, 4, &born));
        assert!(!orphaned(&table, 6, &born));
        for me in [21, 31, 41, 51, 999] {
            assert!(orphaned(&table, me, &born), "{me}");
        }
        // start times unknown (0): the chain alone
        assert!(!orphaned(&table, 51, &|_| 0));
        assert!(orphaned(&table, 21, &|_| 0));
    }

    /// A program file's subsystem is read from its headers (PE32 and PE32+ alike); anything
    /// else is no program.
    #[test]
    fn a_programs_subsystem_is_read_from_its_headers() {
        let image = |subsystem: u16| {
            let mut b = vec![0u8; 0x200];
            b[..2].copy_from_slice(b"MZ");
            b[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            b[0x80..0x84].copy_from_slice(b"PE\0\0");
            b[0x80 + 0x5C..0x80 + 0x5E].copy_from_slice(&subsystem.to_le_bytes());
            b
        };
        assert_eq!(pe_subsystem(&image(3)), Some(3));
        assert_eq!(pe_subsystem(&image(2)), Some(2));
        assert_eq!(pe_subsystem(b""), None);
        assert_eq!(pe_subsystem(b"#!/bin/sh\n"), None);
        let mut no_pe = image(3);
        no_pe[0x80..0x84].copy_from_slice(b"NE\0\0");
        assert_eq!(pe_subsystem(&no_pe), None);
        // a header offset past the end
        let mut short = image(3);
        short.truncate(0x90);
        assert_eq!(pe_subsystem(&short), None);
        // the real files: a console program and a windows one
        let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let head = |f: &str| std::fs::read(format!(r"{sys}\System32\{f}")).unwrap();
        assert_eq!(pe_subsystem(&head("cmd.exe")), Some(3));
        assert_eq!(pe_subsystem(&head("charmap.exe")), Some(2));
    }

    /// A call on the ghost apps from a hidden desktop's thread lets go of the owner's desktop's
    /// handle it opened (as built every call leaked one).
    #[test]
    fn a_ghost_call_leaves_no_desktop_handle_open() {
        if !crate::testkit::has(
            crate::testkit::Need::Desktop,
            "a_ghost_call_leaves_no_handle",
        ) {
            return;
        }
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let count = || {
            let mut n = 0u32;
            // SAFETY: this process's pseudo handle and an out-pointer to a local.
            let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
            n
        };
        on_ghost_thread(|| ()).unwrap();
        // other tests open and close handles meanwhile: a leak is one a call, 300 every round,
        // where the others' come and go (the least of three rounds is this test's own)
        let grown = (0..3)
            .map(|_| {
                let before = count();
                for _ in 0..300 {
                    assert!(on_ghost_thread(ghost).unwrap());
                }
                count().saturating_sub(before)
            })
            .min()
            .unwrap();
        assert!(grown < 150, "{grown} handles more after 300 calls");
    }

    /// A console program (or a batch file) starts in a console window of its own, never handed
    /// to a default terminal on the owner's screen; a windows program and an unknown one start
    /// as asked.
    #[test]
    fn a_console_program_gets_a_console_of_its_own() {
        // where a console may be handed to a default terminal: conhost, told not to
        let (line, host) = console_line("  cmd.exe /c echo hi ", r"C:\Windows", true);
        assert_eq!(
            line,
            r#""C:\Windows\System32\conhost.exe" -ForceNoHandoff -- cmd.exe /c echo hi"#
        );
        assert!(host);
        // where it may not (an older conhost does not know the switch): the program itself
        let (line, host) = console_line("  cmd.exe /c echo hi ", r"C:\Windows", false);
        assert_eq!(line, "cmd.exe /c echo hi");
        assert!(!host);
        // Windows 11 has the feature; Windows 10 has it once the owner picked a terminal
        assert!(console_handoff(false, 22000) && console_handoff(false, 26100));
        assert!(!console_handoff(false, 19045) && console_handoff(true, 19045));
        assert!(!console_handoff(false, 17763));
        // this PC: the line as its build and setting decide
        let (line, host) = own_console_line("  cmd.exe /c echo hi ").unwrap();
        assert_eq!(host, line.contains("-ForceNoHandoff"), "{line}");
        assert!(own_console_line(r#""C:\no where\job.CMD" x"#).is_some());
        assert!(own_console_line("build.bat").is_some());
        assert_eq!(own_console_line("charmap.exe"), None);
        assert_eq!(own_console_line("charmap"), None);
        assert_eq!(own_console_line("no-such-program-anywhere-x9"), None);
        assert!(
            own_console_line("where").is_some(),
            "found on the path, .exe added"
        );
    }

    #[test]
    fn no_argument_means_headless_while_the_setting_is_on() {
        assert_eq!(
            parse_target(None, true).unwrap(),
            Target::Hidden(headless_name())
        );
        assert_eq!(
            parse_target(Some(" "), true).unwrap(),
            parse_target(None, true).unwrap()
        );
        assert_eq!(parse_target(None, false).unwrap(), Target::Real);
    }

    #[test]
    fn the_owners_desktop_is_reached_only_by_asking_for_it() {
        for w in ["real", "Real", "owner"] {
            assert_eq!(parse_target(Some(w), true).unwrap(), Target::Real);
        }
        // "default" names either one, by the switch: refused (as built it was the owner's
        // screen, while the tools' own texts call the hidden desktop the default)
        for w in ["default", "Default"] {
            let e = parse_target(Some(w), true).unwrap_err();
            assert!(e.contains("say headless or real"), "{e}");
        }
        assert_eq!(
            parse_target(Some("session"), true).unwrap(),
            Target::Session
        );
        assert_eq!(
            parse_target(Some("headless"), false).unwrap(),
            Target::Hidden(headless_name())
        );
        assert_eq!(parse_target(Some("ghost"), true).unwrap(), Target::Ghost);
    }

    #[test]
    fn system_desktops_and_odd_names_are_refused() {
        for w in [
            "Winlogon",
            "screen-saver",
            "Disconnect",
            "a b",
            "x\\y",
            "WinSta0\\Default",
            &"a".repeat(65),
        ] {
            assert!(parse_target(Some(w), true).is_err(), "{w}");
        }
        assert!(!valid_name(""));
        assert!(valid_name("clippy-test_1"));
    }

    #[test]
    fn a_desktop_is_made_entered_and_marked_hidden_on_its_own_thread() {
        if !crate::live_test::live_desktop("a_desktop_is_made_entered") {
            return;
        }
        let name = format!("clippy-unit-{}", std::process::id());
        let t = std::thread::spawn(move || {
            let d = Desk::create(&name).unwrap();
            assert!(!on_hidden());
            d.enter().unwrap();
            assert!(on_hidden());
            assert_eq!(thread_desktop().as_deref(), Some(name.as_str()));
            assert!(guard_real("x").is_err());
            assert!(Desk::open(&name).is_some());
        });
        t.join().unwrap();
        // this thread never moved
        assert!(!on_hidden());
        assert!(guard_real("x").is_ok());
    }
}
