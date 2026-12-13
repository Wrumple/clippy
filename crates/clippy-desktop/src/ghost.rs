//! Ghost apps: a program that draws with the graphics card (OpenGL, Vulkan, DirectX: slicers,
//! CAD, games) run out of the owner's way on their OWN desktop, because a hidden desktop is never
//! composed and such a window has no picture there (a slicer is a white page on the hidden
//! desktop under every renderer, and Windows Home has no second session to run it in).
//!
//! Every top-level window of the app is made a ghost as Windows reports it created, by the
//! helper inside the app ([`HELPER`], the `clippy-ghost` crate): CLOAKED (Windows draws its
//! picture, so `wgc` has it, and shows it nowhere; the owner's pointer goes to what lies under
//! it), never activated, without a taskbar button or an Alt+Tab entry (`WS_EX_NOACTIVATE`,
//! `WS_EX_TOOLWINDOW`), and marked with the window property [`PROP`] so every clippy on the
//! PC knows it for one. Measured with a Qt + OpenGL slicer and a model: cloaked from its first
//! show, the 3D view in the picture, a posted click taken, the owner's terminal the window
//! under the pointer and in front throughout.
//!
//! One keeper process per app (`<program> ghost-run`) holds the helper's hook for as long as
//! the app lives - menus, dialogs and tool windows are born later - and five times a second
//! looks at every window of the app again. One the helper didn't reach (a 32-bit app: the
//! helper is 64-bit; a process Windows won't load it into) is made a ghost from outside:
//! transparent and click-through (a layered window at alpha 0), which the owner can see for the
//! moment before its thread answers (46 to 236 ms measured), and which an OpenGL view may draw
//! black under. The app's processes are those of one job object (a parent-pid
//! walk loses windows of apps whose launcher exits, and they show on the owner's screen), and the job ends
//! them all when the keeper goes: nothing is left running unseen. The keeper goes when the server
//! that asked for the app does. It gives the foreground back if the app ever takes it: keys typed
//! by the owner must never land in a window they can't see.

use crate::private;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::Win32::Foundation::{COLORREF, CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, PWSTR};

/// The window property a ghost window carries (its value: the keeper's pid).
pub const PROP: &str = "ClippyGhost";
/// The environment variable a ghost app is started with (its value: the keeper's pid). The
/// helper acts only in a process that has it (`clippy-ghost` `MARKER`): a hook named by pid
/// would load it into whatever program takes that pid next.
pub const MARKER: &str = "CLIPPY_GHOST_APP";
/// The window's own extended styles before it was made a ghost, kept on it (bit 32 set so that
/// a window with none still has the property).
const PROP_EX: &str = "ClippyGhostEx";
const GHOST_EX: u32 =
    WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;

struct State {
    /// The job every process of the app is in (0: Windows gave none, the tree is used).
    job: isize,
    /// The app by parent pid, each with its birth: the fallback without a job.
    tree: Vec<(u32, u64)>,
    /// Processes already asked about: (pid, birth) -> the app's or not.
    known: HashMap<(u32, u64), bool>,
    /// The window in front before a ghost window took the foreground.
    front: isize,
    /// The helper's module and callback ([`helper`]).
    helper: Option<(isize, usize)>,
    /// The helper's hook in each process of the app, by (pid, birth): one each, taken away as
    /// the process ends.
    hooks: HashMap<(u32, u64), Hooked>,
    log: Option<std::fs::File>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> std::sync::MutexGuard<'static, Option<State>> {
    STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One line into the keeper's log (`<PREFIX>_GHOST_LOG=<file>`; none without it). Never called
/// with the state held.
fn log(line: impl FnOnce() -> String) {
    use std::io::Write;
    let mut g = state();
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ms = START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis();
    if let Some(f) = g.as_mut().and_then(|s| s.log.as_mut()) {
        let _ = writeln!(f, "{ms:>6} {}", line());
    }
}

fn grow(s: &mut State) {
    let procs = private::snapshot();
    let mut i = 0;
    while i < s.tree.len() {
        let (p, pb) = s.tree[i];
        for c in &procs {
            if c.ppid != p || c.pid == p || s.tree.iter().any(|(x, _)| *x == c.pid) {
                continue;
            }
            let cb = private::created(c.pid);
            if cb != 0 && cb >= pb {
                s.tree.push((c.pid, cb));
            }
        }
        i += 1;
    }
}

fn in_job(job: isize, pid: u32) -> bool {
    use windows::Win32::System::JobObjects::IsProcessInJob;
    let Some(h) = private::open_query(pid) else {
        return false;
    };
    let mut yes = BOOL(0);
    // SAFETY: two live handles and an out-pointer to a local.
    unsafe { IsProcessInJob(h.0, Some(HANDLE(job as *mut _)), &mut yes) }.is_ok() && yes.as_bool()
}

/// Whether process `pid` is the app's: in its job (or, with no job, started by it), and not a
/// private one (a browser on the owner's logins the app opened stays an ordinary window).
fn ours(pid: u32) -> bool {
    let born = private::created(pid);
    if born == 0 {
        return false;
    }
    let mut g = state();
    let Some(s) = g.as_mut() else { return false };
    if let Some(v) = s.known.get(&(pid, born)) {
        return *v;
    }
    let mut v = if s.job != 0 {
        in_job(s.job, pid)
    } else {
        grow(s);
        s.tree.contains(&(pid, born))
    };
    if v && private::scan().has(pid) {
        v = false;
    }
    if s.known.len() > 4096 {
        s.known.clear();
    }
    // without a job a process can still turn out to be the app's (its parent not yet seen)
    if v || s.job != 0 {
        s.known.insert((pid, born), v);
    }
    drop(g);
    if v {
        hook_in(pid, born);
    }
    v
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: an out-pointer to a local.
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

fn prop(h: HWND, name: &str) -> usize {
    let name = crate::util::wide(name);
    // SAFETY: a property read by name on a window handle.
    unsafe { GetPropW(h, PCWSTR(name.as_ptr())) }.0 as usize
}

/// Whether `h` carries the ghost mark.
pub fn is_ghost(h: HWND) -> bool {
    prop(h, PROP) != 0
}

/// The extended styles ghost window `h` had as its app made it (None: not a ghost).
pub fn own_ex(h: HWND) -> Option<u32> {
    match prop(h, PROP_EX) {
        0 => None,
        v => Some(v as u32),
    }
}

/// Whether top-level window `h` has to be made a ghost, or one again (its app wrote its styles
/// back). Reads only: never waits on the window's thread. False for a child window.
fn wants(h: HWND) -> bool {
    // SAFETY: pure reads on a window handle (a vanished one answers 0).
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        if style & WS_CHILD.0 != 0 || GetAncestor(h, GA_ROOT) != h {
            return false;
        }
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if !is_ghost(h) || ex & WS_EX_APPWINDOW.0 != 0 {
            return true;
        }
        // cloaked by the helper, transparent, or kept off every monitor by it (a window whose
        // app took the transparency away: `clippy-ghost` `keep_ghost`)
        let mut r = windows::Win32::Foundation::RECT::default();
        let away = GetWindowRect(h, &mut r).is_ok() && r.left >= OFF - 8000;
        !(cloaked(h) || ex & GHOST_EX == GHOST_EX || away)
    }
}

use crate::win::cloaked;

/// How far right of where its app puts it the helper keeps a ghost window (`clippy-ghost`
/// `OFF`).
pub const OFF: i32 = 16000;

/// The windows being made a ghost now, each on a thread of its own.
static PENDING: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// The desktop the keeper works on.
static DESKTOP: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Put this thread on the keeper's desktop (hooks and window calls reach one desktop: the
/// thread's). Before the thread has a window or a hook.
fn enter_desktop() -> Result<(), String> {
    use windows::Win32::System::StationsAndDesktops::{
        DESKTOP_CONTROL_FLAGS, OpenDesktopW, SetThreadDesktop,
    };
    let desktop = DESKTOP.get().map(String::as_str).unwrap_or("Default");
    let name = crate::util::wide(desktop);
    // SAFETY: a NUL-terminated name; the handle stays open for the thread's life.
    unsafe {
        OpenDesktopW(
            PCWSTR(name.as_ptr()),
            DESKTOP_CONTROL_FLAGS(0),
            false,
            windows::Win32::Foundation::GENERIC_ALL.0,
        )
        .and_then(|d| SetThreadDesktop(d))
    }
    .map_err(|e| format!("the {desktop} desktop: {}", e.message()))
}

/// Make `h` a ghost on a thread of its own. A style change is SENT to the window's thread, and
/// one that doesn't answer (a helper window whose thread runs no message loop, an app busy
/// starting) holds the caller for as long: on the keeper's own loop that froze it, and every
/// window born later stayed as it was (an editor's main window came up on the owner's
/// screen).
fn haunt(h: HWND) {
    if !wants(h) {
        return;
    }
    let raw = h.0 as isize;
    {
        // a window that takes no style (an input-method window) is asked three times, and
        // again only while it shows
        static TRIED: Mutex<Option<HashMap<isize, u8>>> = Mutex::new(None);
        let mut t = TRIED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let t = t.get_or_insert_with(HashMap::new);
        if t.len() > 4096 {
            t.clear();
        }
        let n = t.entry(raw).or_insert(0);
        // SAFETY: a pure read on a window handle.
        if *n >= 3 && !unsafe { IsWindowVisible(h) }.as_bool() {
            return;
        }
        *n = n.saturating_add(1);
        let mut p = PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if p.contains(&raw) {
            return;
        }
        p.push(raw);
    }
    std::thread::spawn(move || {
        if enter_desktop().is_ok() {
            ghost(HWND(raw as *mut _));
        }
        PENDING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|x| *x != raw);
    });
}

/// Make top-level window `h` a ghost, or one again when its app wrote its styles back. False
/// for a child window; true when it is one now. Waits on the window's thread ([`haunt`]).
pub fn ghost(h: HWND) -> bool {
    if !wants(h) {
        return is_ghost(h);
    }
    // SAFETY: style reads and writes on a window handle; each call checks or ignores failure.
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let marked = is_ghost(h);
        if !marked {
            let name = crate::util::wide(PROP_EX);
            let _ = SetPropW(
                h,
                PCWSTR(name.as_ptr()),
                Some(HANDLE((ex as usize | 1 << 32) as *mut _)),
            );
        }
        // a tool window that is not an app window: the one rule every taskbar and Alt+Tab keeps
        // (a taskbar of its own lists a NOACTIVATE window all the same)
        SetWindowLongPtrW(
            h,
            GWL_EXSTYLE,
            ((ex | GHOST_EX) & !WS_EX_APPWINDOW.0) as isize,
        );
        let alpha = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_ok();
        if !alpha {
            // it draws itself per pixel: no alpha of ours, so off every monitor
            let _ = SetWindowPos(
                h,
                None,
                -30000,
                -30000,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let name = crate::util::wide(PROP);
        let set = SetPropW(
            h,
            PCWSTR(name.as_ptr()),
            Some(HANDLE(std::process::id() as usize as *mut _)),
        )
        .is_ok();
        let now = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        log(|| {
            format!(
                "ghost {} pid {} ex {ex:#x} -> {now:#x} alpha {alpha} mark {set} again {marked}",
                crate::util::hwnd_hex(h.0 as isize),
                pid_of(h),
            )
        });
        set
    }
}

/// Every process of the app is known (and has the helper), and every top-level window of the
/// app that is not a ghost now becomes one.
fn sweep() {
    unsafe extern "system" fn visit(h: HWND, _: LPARAM) -> BOOL {
        if ours(pid_of(h)) {
            haunt(h);
        }
        true.into()
    }
    unhook_ended(None);
    let job = state().as_ref().map(|s| s.job).unwrap_or(0);
    if job != 0 {
        for pid in job_pids(job) {
            ours(pid);
        }
    }
    // SAFETY: the callback only reads windows and starts threads.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(0));
    }
}

/// The helper's file, beside this program.
pub const HELPER: &str = "clippy_ghost.dll";

/// The helper (`clippy-ghost`) and its callback, None when the file isn't there: the app's
/// windows are then made ghosts from outside only, a moment after they show.
fn helper() -> Option<(isize, usize)> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let dll = std::env::current_exe().ok()?.with_file_name(HELPER);
    let w = crate::util::wide(&dll.to_string_lossy());
    // SAFETY: a NUL-terminated path and name; the module stays loaded for the keeper's life.
    unsafe {
        let m = LoadLibraryW(PCWSTR(w.as_ptr())).ok()?;
        let f = GetProcAddress(m, windows::core::s!("clippy_ghost_event"))?;
        Some((m.0 as isize, f as usize))
    }
}

/// The helper's hook in one process, with an open handle to that process held for as long as
/// the hook is: while it is open Windows gives the pid to no other process, so a hook named by
/// pid can't land in a program started after the app's process ended.
struct Hooked {
    hook: isize,
    process: isize,
    /// The thread-pool wait that tells the keeper the process ended (0: none).
    wait: isize,
}

/// The message the keeper's thread is posted when a hooked process ends (wParam: its pid).
const WM_ENDED: u32 = WM_APP + 0x47;

/// The keeper's thread (where its hooks are and its message loop runs).
static KEEPER_THREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// An open handle to process `pid` that can be waited on, only when it is the process born at
/// `born` (the pid may already be another program's). Closed by the caller.
fn hold(pid: u32, born: u64) -> Option<HANDLE> {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    // SAFETY: OpenProcess with the rights to read its times and wait for its end.
    let h = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }
    .ok()?;
    if private::created_of(h) == born {
        return Some(h);
    }
    // SAFETY: the handle just opened.
    unsafe {
        let _ = CloseHandle(h);
    }
    None
}

/// Have thread `thread` posted [`WM_ENDED`] (wParam `pid`) the moment `process` ends, from the
/// thread pool. -> the wait (for [`UnregisterWaitEx`]), None when Windows gave none.
fn watch_end(process: HANDLE, thread: u32, pid: u32) -> Option<HANDLE> {
    use windows::Win32::System::Threading::{
        INFINITE, RegisterWaitForSingleObject, WT_EXECUTEINWAITTHREAD, WT_EXECUTEONLYONCE,
    };
    unsafe extern "system" fn ended(ctx: *mut core::ffi::c_void, _timed_out: bool) {
        let v = ctx as usize as u64;
        let (thread, pid) = ((v >> 32) as u32, v as u32);
        // SAFETY: posting a plain message to a thread; it fails harmlessly if the thread is gone.
        let _ = unsafe {
            PostThreadMessageW(
                thread,
                WM_ENDED,
                windows::Win32::Foundation::WPARAM(pid as usize),
                LPARAM(0),
            )
        };
    }
    let ctx = ((u64::from(thread) << 32) | u64::from(pid)) as usize;
    let mut wait = HANDLE::default();
    // SAFETY: `process` stays open until the wait is unregistered ([`unhook`]); the context is a
    // number, not a pointer.
    unsafe {
        RegisterWaitForSingleObject(
            &mut wait,
            process,
            Some(ended),
            Some(ctx as *const core::ffi::c_void),
            INFINITE,
            WT_EXECUTEONLYONCE | WT_EXECUTEINWAITTHREAD,
        )
    }
    .ok()
    .map(|()| wait)
}

/// Whether a process handle has ended.
fn has_ended(process: isize) -> bool {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::WaitForSingleObject;
    // SAFETY: a process handle this keeper holds open.
    unsafe { WaitForSingleObject(HANDLE(process as *mut _), 0) == WAIT_OBJECT_0 }
}

/// Have Windows run the helper inside process `pid` (born at `born`): its windows are ghosts as
/// they are created, on their own thread, before they can show. Once per process. On the
/// keeper's thread (the hook is its).
fn hook_in(pid: u32, born: u64) {
    let Some((m, f)) = state()
        .as_ref()
        .filter(|s| !s.hooks.contains_key(&(pid, born)))
        .and_then(|s| s.helper)
    else {
        return;
    };
    // the process held first: the pid is its until the hook is gone
    let Some(process) = hold(pid, born) else {
        return;
    };
    // SAFETY: `f` is the helper's exported WinEvent callback in module `m`, which stays loaded.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_LOCATIONCHANGE,
            Some(windows::Win32::Foundation::HMODULE(m as *mut _)),
            std::mem::transmute::<usize, windows::Win32::UI::Accessibility::WINEVENTPROC>(f),
            pid,
            0,
            WINEVENT_INCONTEXT,
        )
    };
    log(|| format!("helper in pid {pid}: {}", !hook.is_invalid()));
    if hook.is_invalid() {
        // SAFETY: the handle opened above.
        unsafe {
            let _ = CloseHandle(process);
        }
        return;
    }
    let thread = KEEPER_THREAD.load(std::sync::atomic::Ordering::Relaxed);
    let wait = watch_end(process, thread, pid).map_or(0, |w| w.0 as isize);
    let h = Hooked {
        hook: hook.0 as isize,
        process: process.0 as isize,
        wait,
    };
    match state().as_mut() {
        Some(s) => {
            s.hooks.insert((pid, born), h);
        }
        None => unhook(h),
    }
}

/// Take one hook away: the hook first, then the wait and the process handle (the pid stays the
/// process's until the hook is gone). On the keeper's thread.
fn unhook(h: Hooked) {
    use windows::Win32::System::Threading::UnregisterWaitEx;
    // SAFETY: a hook this thread set, a wait and a handle this keeper holds; each released once.
    unsafe {
        let _ = UnhookWinEvent(HWINEVENTHOOK(h.hook as *mut _));
        if h.wait != 0 {
            let _ = UnregisterWaitEx(HANDLE(h.wait as *mut _), None);
        }
        let _ = CloseHandle(HANDLE(h.process as *mut _));
    }
}

/// Take the helper's hook away from every process of the app that has ended (only `pid`'s,
/// when one was named: the message its end posted). The five-a-second look calls it with none,
/// for a wait Windows didn't give.
fn unhook_ended(pid: Option<u32>) {
    let ended: Vec<Hooked> = {
        let mut g = state();
        let Some(s) = g.as_mut() else { return };
        let keys: Vec<(u32, u64)> = s
            .hooks
            .iter()
            .filter(|((p, _), h)| pid.is_none_or(|x| x == *p) && has_ended(h.process))
            .map(|(k, _)| *k)
            .collect();
        keys.iter().filter_map(|k| s.hooks.remove(k)).collect()
    };
    for h in ended {
        unhook(h);
    }
    if let Some(pid) = pid {
        log(|| format!("helper out of ended pid {pid}"));
    }
}

/// The processes in the job now.
fn job_pids(job: isize) -> Vec<u32> {
    use windows::Win32::System::JobObjects::{
        JobObjectBasicProcessIdList, QueryInformationJobObject,
    };
    // JOBOBJECT_BASIC_PROCESS_ID_LIST: two u32 counts, then the pids as pointer-sized numbers
    let mut buf = vec![0usize; 1 + 1024];
    // SAFETY: an out-buffer of the size passed.
    let ok = unsafe {
        QueryInformationJobObject(
            Some(HANDLE(job as *mut _)),
            JobObjectBasicProcessIdList,
            buf.as_mut_ptr().cast(),
            (buf.len() * size_of::<usize>()) as u32,
            None,
        )
    };
    if ok.is_err() {
        return Vec::new();
    }
    let n = ((buf[0] as u64 >> 32) as usize).min(1024);
    buf[1..1 + n].iter().map(|p| *p as u32).collect()
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if h.0.is_null() || object != 0 || child != 0 {
        return;
    }
    if event == EVENT_SYSTEM_FOREGROUND {
        let mine = is_ghost(h) || ours(pid_of(h));
        let back = {
            let mut g = state();
            g.as_mut().and_then(|s| {
                if mine {
                    (s.front != 0).then_some(s.front)
                } else {
                    s.front = h.0 as isize;
                    None
                }
            })
        };
        if mine {
            haunt(h);
            log(|| format!("foreground taken by {:?}, back to {back:?}", h.0));
        }
        if let Some(b) = back {
            // the owner's keys must not go to a window they can't see (off this loop: the call
            // waits on that window's thread)
            std::thread::spawn(move || {
                if enter_desktop().is_ok() {
                    // SAFETY: a window handle; Windows refuses a process with no right to it.
                    let _ = unsafe { SetForegroundWindow(HWND(b as *mut _)) };
                }
            });
        }
        return;
    }
    if ours(pid_of(h)) {
        if event == EVENT_OBJECT_SHOW {
            log(|| format!("shown {:?} ghost {} cloaked {}", h.0, !wants(h), cloaked(h)));
        }
        haunt(h);
    }
}

/// A job that ends its processes when its last handle closes (the keeper's).
fn new_job() -> Option<HANDLE> {
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    // SAFETY: a job handle we own; the limits struct is a local of the size passed.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .ok()?;
        Some(job)
    }
}

/// How many processes of the job are alive.
fn job_alive(job: isize) -> u32 {
    use windows::Win32::System::JobObjects::{
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
        QueryInformationJobObject,
    };
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    // SAFETY: an out-struct of the size passed.
    let ok = unsafe {
        QueryInformationJobObject(
            Some(HANDLE(job as *mut _)),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast(),
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
            None,
        )
    };
    if ok.is_ok() { info.ActiveProcesses } else { 1 }
}

fn start(command: &str, cwd: Option<&str>, desktop: &str) -> Result<(u32, u64), String> {
    use windows::Win32::System::JobObjects::AssignProcessToJobObject;
    use windows::Win32::System::Threading::{
        CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        PROCESS_INFORMATION, ResumeThread, STARTF_USESHOWWINDOW, STARTUPINFOW,
    };
    let mut dt = crate::util::wide(&format!("WinSta0\\{desktop}"));
    let mut cmd = crate::util::wide(command);
    let env = env_block(&format!("{MARKER}={}", std::process::id()));
    let cwd_w = cwd.map(crate::util::wide);
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(dt.as_mut_ptr()),
        // a first window shown the default way comes up without taking the foreground
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_SHOWNOACTIVATE.0 as u16,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: writable NUL-terminated buffers that outlive the call; handles closed below. The
    // process starts suspended: it is in its job before it can make a window or a child.
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED,
            Some(env.as_ptr().cast()),
            cwd_w
                .as_ref()
                .map(|c| PCWSTR(c.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            &si,
            &mut pi,
        )
        .map_err(|e| format!("couldn't start it: {}", e.message()))?;
        let born = private::created_of(pi.hProcess);
        let job = new_job().filter(|j| AssignProcessToJobObject(*j, pi.hProcess).is_ok());
        {
            let mut g = state();
            if let Some(s) = g.as_mut() {
                s.job = job.map(|j| j.0 as isize).unwrap_or(0);
                s.tree = vec![(pi.dwProcessId, born)];
                s.front = GetForegroundWindow().0 as isize;
                s.known.insert((pi.dwProcessId, born), true);
            }
        }
        log(|| format!("started pid {} job {}", pi.dwProcessId, job.is_some()));
        hook_in(pi.dwProcessId, born);
        ResumeThread(pi.hThread);
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        Ok((pi.dwProcessId, born))
    }
}

/// This process's environment with `extra` (`NAME=value`) put in, as a block CreateProcessW
/// takes: `NAME=value` strings, each NUL-ended, sorted by name, and one more NUL.
fn env_block(extra: &str) -> Vec<u16> {
    let name = extra.split('=').next().unwrap_or("").to_ascii_uppercase();
    let mut vars: Vec<String> = std::env::vars_os()
        .filter(|(k, _)| k.to_string_lossy().to_ascii_uppercase() != name)
        .map(|(k, v)| format!("{}={}", k.to_string_lossy(), v.to_string_lossy()))
        .collect();
    vars.push(extra.to_string());
    vars.sort_by_key(|v| v.split('=').next().unwrap_or("").to_ascii_uppercase());
    let mut out: Vec<u16> = Vec::new();
    for v in vars {
        out.extend(v.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// `<program> ghost-run <server pid or 0> <desktop> <cwd or -> <command line>`: the keeper of
/// one ghost app (`desktop`: `Default`, the owner's; a hidden one's name in a test). Prints `pid
/// born` of the app (or `error ...`) as its one line, then stays until the app's last process is
/// gone; goes, and the app with it, when the server that asked for it is gone.
pub fn keeper_main(args: &[String]) -> i32 {
    use std::io::Write;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, HIGH_PRIORITY_CLASS, SetPriorityClass,
        SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    let (Some(server), Some(desktop), Some(cwd), Some(command)) =
        (args.first(), args.get(1), args.get(2), args.get(3))
    else {
        eprintln!("ghost-run <server pid or 0> <desktop> <cwd or -> <command line>");
        return 2;
    };
    let server: u32 = server.parse().unwrap_or(0);
    let server_born = if server == 0 {
        0
    } else {
        private::created(server)
    };
    let cwd = (cwd != "-").then_some(cwd.as_str());
    *state() = Some(State {
        job: 0,
        tree: Vec::new(),
        known: HashMap::new(),
        front: 0,
        helper: helper(),
        hooks: HashMap::new(),
        log: std::env::var_os(crate::ext::brand().env("GHOST_LOG")).and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        }),
    });
    // SAFETY: the desktop is entered before this thread has a window or a hook (hooks see one
    // desktop: the thread's); then hooks and a timer on this thread, which runs the message loop
    // they need. The priority is raised so a new window is restyled before the app's next frame.
    unsafe {
        let _ = DESKTOP.set(desktop.clone());
        if let Err(e) = enter_desktop() {
            println!("error {e}");
            return 1;
        }
        let _ = SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        // this thread's message queue made now: a hooked process's end is posted to it
        let mut first = MSG::default();
        let _ = PeekMessageW(&mut first, None, 0, 0, PM_NOREMOVE);
        KEEPER_THREAD.store(
            windows::Win32::System::Threading::GetCurrentThreadId(),
            std::sync::atomic::Ordering::Relaxed,
        );
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let windows = SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_event),
            0,
            0,
            flags,
        );
        let front = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_event),
            0,
            0,
            flags,
        );
        if windows.is_invalid() || front.is_invalid() {
            println!("error Windows gave no window-event hook");
            return 1;
        }
        let (pid, born) = match start(command, cwd, desktop) {
            Ok(x) => x,
            Err(e) => {
                println!("error {e}");
                return 1;
            }
        };
        println!("{pid} {born}");
        let _ = std::io::stdout().flush();
        let mut gone = 0;
        SetTimer(None, 0, 200, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_ENDED {
                // a hooked process ended: its hook goes now, not at the next look
                unhook_ended(Some(msg.wParam.0 as u32));
                continue;
            }
            if msg.message != WM_TIMER {
                DispatchMessageW(&msg);
                continue;
            }
            sweep();
            if server != 0 && private::created(server) != server_born {
                // the job ends the app as this process goes
                log(|| "the server is gone".into());
                return 0;
            }
            let alive = {
                let mut g = state();
                match g.as_mut() {
                    Some(s) if s.job != 0 => job_alive(s.job) > 0,
                    Some(s) => {
                        grow(s);
                        s.tree.iter().any(|(p, b)| private::created(*p) == *b)
                    }
                    None => false,
                }
            };
            // three looks in a row: one failed read must not end the watch over a live app
            gone = if alive { 0 } else { gone + 1 };
            if gone >= 3 {
                return 0;
            }
        }
    }
    0
}

/// The ghost windows on this thread's desktop now (top-level, marked), front to back.
pub fn windows() -> Vec<isize> {
    unsafe extern "system" fn visit(h: HWND, lp: LPARAM) -> BOOL {
        if is_ghost(h) {
            // SAFETY: lp is the &mut Vec passed below, alive for the whole EnumWindows call.
            unsafe { (*(lp.0 as *mut Vec<isize>)).push(h.0 as isize) };
        }
        true.into()
    }
    let mut out: Vec<isize> = Vec::new();
    // SAFETY: the callback only pushes handles into `out`.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Start `command` as a ghost app through a keeper of its own, on `desktop` (`Default`: the
/// owner's). `keep`: it outlives this process. -> the app's (pid, birth).
pub fn launch(
    command: &str,
    cwd: Option<&str>,
    keep: bool,
    desktop: &str,
) -> Result<(u32, u64), String> {
    use std::io::BufRead;
    use std::os::windows::process::CommandExt;
    use windows::Win32::Foundation::{
        GetHandleInformation, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    use windows::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let server = if keep { 0 } else { std::process::id() };
    // The keeper outlives this call, and a child is born with every inheritable handle of its
    // parent: with this process's own output pipe in it, whoever reads that pipe (the agent's
    // shell; for a server, the agent itself) waits for an end that never comes
    // (`clippy launch ... | cut` never returns). So the three are not
    // inheritable while the keeper is born.
    let mut own: Vec<(HANDLE, u32)> = Vec::new();
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: flag reads and writes on this process's own standard handles.
        unsafe {
            let Ok(h) = GetStdHandle(which) else { continue };
            let mut flags = 0u32;
            if !h.is_invalid()
                && GetHandleInformation(h, &mut flags).is_ok()
                && flags & HANDLE_FLAG_INHERIT.0 != 0
                && SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)).is_ok()
            {
                own.push((h, flags));
            }
        }
    }
    let spawned = std::process::Command::new(me)
        .arg("ghost-run")
        .arg(server.to_string())
        .arg(desktop)
        .arg(cwd.unwrap_or("-"))
        .arg(command)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
    for (h, _) in own {
        // SAFETY: the flag this process's own handle had is put back.
        let _ = unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) };
    }
    let mut child = spawned.map_err(|e| format!("couldn't start the keeper: {e}"))?;
    let mut line = String::new();
    let out = child.stdout.take().ok_or("no keeper output")?;
    std::io::BufReader::new(out)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let line = line.trim();
    if let Some(e) = line.strip_prefix("error ") {
        return Err(e.to_string());
    }
    let mut it = line.split_whitespace();
    match (
        it.next().and_then(|p| p.parse().ok()),
        it.next().and_then(|b| b.parse().ok()),
    ) {
        (Some(pid), Some(born)) => Ok((pid, born)),
        _ => Err("the ghost app's keeper process didn't start it: try launch again".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hooked process is held open (its pid can't go to another program while the hook is
    /// there), only when it is the process born then, and its end is posted to the keeper's
    /// thread the moment it ends, not at the next five-a-second look.
    #[test]
    fn a_hooked_process_is_held_and_its_end_is_posted_at_once() {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        // a console with no window that waits for its input to close
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/q", "/k"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .expect("cmd starts");
        let pid = child.id();
        let born = private::created(pid);
        assert_ne!(born, 0);
        assert!(
            hold(pid, born + 1).is_none(),
            "another birth is another process"
        );
        let process = hold(pid, born).expect("held");
        // SAFETY: a message queue for this thread, made before the end can be posted.
        let me = unsafe {
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            GetCurrentThreadId()
        };
        let wait = watch_end(process, me, pid).expect("a wait");
        assert!(!has_ended(process.0 as isize));
        drop(child.stdin.take()); // cmd ends at the end of its input
        let started = std::time::Instant::now();
        let mut msg = MSG::default();
        // SAFETY: waits for this thread's own message; the timer bounds it if the post never comes.
        let got = unsafe {
            let guard = SetTimer(None, 0, 5000, None);
            let ok = GetMessageW(&mut msg, None, 0, 0).as_bool();
            let _ = KillTimer(None, guard);
            ok
        };
        assert!(got && msg.message == WM_ENDED, "message {:#x}", msg.message);
        assert_eq!(msg.wParam.0 as u32, pid);
        assert!(started.elapsed() < std::time::Duration::from_millis(1000));
        assert!(has_ended(process.0 as isize));
        // the handle kept the process's record: its birth is still there to read
        assert_eq!(private::created_of(process), born);
        unhook(Hooked {
            hook: 0,
            process: process.0 as isize,
            wait: wait.0 as isize,
        });
        let _ = child.wait();
    }

    /// The app starts with the marker in its environment (and the rest of this one's), one
    /// marker only, in the sorted block CreateProcessW takes.
    #[test]
    fn the_app_is_started_with_the_marker_in_its_environment() {
        let block = env_block(&format!("{MARKER}=4242"));
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let text = String::from_utf16_lossy(&block[..block.len() - 2]);
        let vars: Vec<&str> = text.split('\0').collect();
        assert_eq!(
            vars.iter()
                .filter(|v| v.to_ascii_uppercase().starts_with(&format!("{MARKER}=")))
                .count(),
            1
        );
        assert!(vars.contains(&format!("{MARKER}=4242").as_str()));
        assert!(
            vars.iter()
                .any(|v| v.to_ascii_uppercase().starts_with("PATH="))
        );
        let names: Vec<String> = vars
            .iter()
            .map(|v| v.split('=').next().unwrap_or("").to_ascii_uppercase())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        // the helper's own name for it is the same
        assert_eq!(MARKER, "CLIPPY_GHOST_APP");
    }
}
