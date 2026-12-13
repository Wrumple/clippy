//! Waiting for something to happen, on Windows' own events rather than a poll: an
//! out-of-context WinEvent hook (window created / shown / renamed / brought to front / an
//! object's name or value changed) wakes the wait, and the condition is checked at most every
//! `gap` after an event. A WinEvent hook is not a low-level input hook: it never delays the
//! owner's mouse or keyboard (game mode's rule is about those). OCR conditions are also checked
//! on a slow clock, since a canvas can repaint without any event.

use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_VALUECHANGE, EVENT_SYSTEM_FOREGROUND, MSG,
    MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

thread_local! {
    static WOKEN: Cell<bool> = const { Cell::new(false) };
    /// The request this thread runs now: its cancel and where its progress goes.
    static JOB: RefCell<Option<(Cancel, Option<Progress>)>> = const { RefCell::new(None) };
}

/// A request's cancel: a flag for loops ([`Cancel::is_set`]) and an event for waits
/// ([`until`] wakes on it). Cloned, it is the same cancel.
#[derive(Clone)]
pub struct Cancel(Arc<CancelInner>);

struct CancelInner {
    flag: AtomicBool,
    /// A manual-reset event (as a raw value: a HANDLE is not `Send`), 0 when none was made.
    event: isize,
}

impl Drop for CancelInner {
    fn drop(&mut self) {
        if self.event != 0 {
            // SAFETY: the event this struct made and alone owns.
            unsafe {
                let _ = CloseHandle(HANDLE(self.event as *mut _));
            }
        }
    }
}

impl Default for Cancel {
    fn default() -> Self {
        Cancel::new()
    }
}

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cancel({})", self.is_set())
    }
}

impl Cancel {
    pub fn new() -> Cancel {
        // SAFETY: an unnamed manual-reset event, not signalled; owned by the inner struct.
        let event = unsafe { CreateEventW(None, true, false, None) }
            .map(|h| h.0 as isize)
            .unwrap_or(0);
        Cancel(Arc::new(CancelInner {
            flag: AtomicBool::new(false),
            event,
        }))
    }
    /// Cancel the request: loops see [`Cancel::is_set`], waits wake.
    pub fn set(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        if self.0.event != 0 {
            // SAFETY: an event handle this cancel owns.
            unsafe {
                let _ = SetEvent(HANDLE(self.0.event as *mut _));
            }
        }
    }
    pub fn is_set(&self) -> bool {
        self.0.flag.load(Ordering::SeqCst)
    }
    /// The event a wait can take with its others (None: none could be made).
    pub fn event(&self) -> Option<HANDLE> {
        (self.0.event != 0).then(|| HANDLE(self.0.event as *mut _))
    }
    /// Sleep up to `d`, ending early when cancelled. False: cancelled.
    pub fn sleep(&self, d: Duration) -> bool {
        match self.event() {
            Some(e) => {
                // SAFETY: a wait on an event this cancel owns.
                unsafe {
                    windows::Win32::System::Threading::WaitForSingleObject(
                        e,
                        d.as_millis().min(u128::from(u32::MAX - 1)) as u32,
                    );
                }
            }
            None => std::thread::sleep(d),
        }
        !self.is_set()
    }
}

/// Where a request's progress goes (`notifications/progress` when the request carried a
/// `progressToken`): at most about one a second.
#[derive(Clone)]
pub struct Progress {
    pub token: Value,
    pub send: Arc<dyn Fn(Value) + Send + Sync>,
    last: Arc<std::sync::Mutex<(Instant, f64)>>,
}

impl Progress {
    pub fn new(token: Value, send: Arc<dyn Fn(Value) + Send + Sync>) -> Progress {
        Progress {
            token,
            send,
            last: Arc::new(std::sync::Mutex::new((Instant::now(), -1.0))),
        }
    }
    /// Say how far along it is (`done` of `total`, in any unit): sent when a second has passed
    /// since the last one and `done` went up (a progress value never goes back).
    pub fn say(&self, done: f64, total: Option<f64>, message: &str) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.0.elapsed() < Duration::from_millis(950) || done <= last.1 {
            return;
        }
        *last = (Instant::now(), done);
        let mut params =
            serde_json::json!({"progressToken": self.token, "progress": done, "message": message});
        if let Some(t) = total {
            params["total"] = serde_json::json!(t);
        }
        (self.send)(
            serde_json::json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": params}),
        );
    }
}

/// Run `f` as request work on this thread: [`until`], [`cancelled`] and [`progress`] answer
/// for that request until `f` returns.
pub fn as_job<T>(cancel: &Cancel, progress: Option<Progress>, f: impl FnOnce() -> T) -> T {
    let was = JOB.with(|j| j.replace(Some((cancel.clone(), progress))));
    struct Back(Option<(Cancel, Option<Progress>)>);
    impl Drop for Back {
        fn drop(&mut self) {
            let was = self.0.take();
            JOB.with(|j| *j.borrow_mut() = was);
        }
    }
    let _back = Back(was);
    f()
}

/// The cancel of the request this thread runs (one never set when it runs none).
pub fn current_cancel() -> Option<Cancel> {
    JOB.with(|j| j.borrow().as_ref().map(|(c, _)| c.clone()))
}

/// Whether the request this thread runs was cancelled.
pub fn cancelled() -> bool {
    JOB.with(|j| j.borrow().as_ref().is_some_and(|(c, _)| c.is_set()))
}

/// Say how far the request this thread runs is (nothing when it asked for no progress).
pub fn progress(done: f64, total: Option<f64>, message: &str) {
    let p = JOB.with(|j| j.borrow().as_ref().and_then(|(_, p)| p.clone()));
    if let Some(p) = p {
        p.say(done, total, message);
    }
}

unsafe extern "system" fn on_event(
    _h: HWINEVENTHOOK,
    event: u32,
    _w: HWND,
    _obj: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // location changes fire constantly while anything moves: not worth a re-check
    if event != 0x800B {
        WOKEN.with(|w| w.set(true));
    }
}

/// Wait up to `timeout` for `check` to answer Some. `gap` bounds how often it runs after events;
/// `clock` adds a re-check that often even with no events (None = events only). Ends at once
/// (None) when the request this thread runs is cancelled ([`as_job`]), and says its progress
/// about once a second.
pub fn until<T>(
    timeout: Duration,
    gap: Duration,
    clock: Option<Duration>,
    mut check: impl FnMut() -> Option<T>,
) -> Option<T> {
    if cancelled() {
        return None;
    }
    if let Some(v) = check() {
        return Some(v);
    }
    let cancel = current_cancel();
    let events: Vec<HANDLE> = cancel
        .as_ref()
        .and_then(Cancel::event)
        .into_iter()
        .collect();
    let tick = Duration::from_secs(1);
    // SAFETY: two hooks on this thread, removed before returning; the callback only sets a flag.
    let hooks = unsafe {
        [
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
            SetWinEventHook(
                EVENT_OBJECT_CREATE,
                EVENT_OBJECT_VALUECHANGE,
                None,
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            ),
        ]
    };
    let start = Instant::now();
    let mut last_check = Instant::now();
    let mut out = None;
    loop {
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() || cancel.as_ref().is_some_and(Cancel::is_set) {
            break;
        }
        progress(
            start.elapsed().as_millis() as f64,
            Some(timeout.as_millis() as f64),
            "waiting",
        );
        let woken = WOKEN.with(|w| w.get());
        let since = last_check.elapsed();
        let clock_due = clock.is_some_and(|c| since >= c);
        if (woken && since >= gap) || clock_due {
            WOKEN.with(|w| w.set(false));
            last_check = Instant::now();
            if let Some(v) = check() {
                out = Some(v);
                break;
            }
            continue;
        }
        // sleep until a message (a WinEvent arrives as one), the gap, the clock or the deadline
        let mut wait = left;
        if woken {
            wait = wait.min(gap.saturating_sub(since));
        }
        if let Some(c) = clock {
            wait = wait.min(c.saturating_sub(since));
        }
        // a second at most: the progress is said that often
        wait = wait.min(tick);
        // SAFETY: waits on this thread's message queue and the request's cancel event only.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&events),
                wait.as_millis().max(1) as u32,
                QS_ALLINPUT,
                MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
            );
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    // SAFETY: the hooks set above.
    unsafe {
        for h in hooks {
            if !h.is_invalid() {
                let _ = UnhookWinEvent(h);
            }
        }
    }
    WOKEN.with(|w| w.set(false));
    out
}
