//! What an acting call did to its desktop's windows. A hidden desktop has no window in front,
//! so "in front: ..." says nothing there: clicking "No" in a dialog answered only `invoked`
//! while the dialog closed and the app's main window opened. Around every acting call the
//! desktop's top-level windows (untitled popups too: menus, drop-downs, owned popups) are read
//! before and after, and the answer says what opened and what closed. When exactly one window
//! of an app that was already there opens (its dialog, its menu), its controls come with refs,
//! so the next step needs no second read.

use super::*;
use crate::private;
use crate::win::{self, Win};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow};

/// The most controls listed for a window that opened.
const LIST_MAX: usize = 25;
/// How long a change may take to show after the call (a window opens on the app's own time).
const FIRST: Duration = Duration::from_millis(100);
/// Once something changed, how long the list must hold still...
const STILL: Duration = Duration::from_millis(80);
/// ... and the longest the whole settle takes.
const SETTLE_MAX: Duration = Duration::from_millis(300);

/// Whether a call acts (and its answer says what it changed).
pub fn acts(name: &str, a: &Value) -> bool {
    let action = a.get("action").and_then(Value::as_str).unwrap_or("");
    match name {
        "act" => !matches!(
            action,
            "read" | "get_text" | "text" | "scroll_into_view" | "show"
        ),
        "input" => true,
        // asking the owner changes no window (their yes un-hides one: not a change it made)
        "window" => action != "ask_owner",
        "apps" => matches!(action, "close" | "stop"),
        "web" => matches!(
            action,
            "click" | "fill" | "back" | "reload" | "close_tab" | "close"
        ),
        _ => false,
    }
}

/// Whether a call closes windows or ends apps: the refs let go of their elements first
/// ([`crate::uia::Refs::release`]).
pub fn closes(name: &str, a: &Value) -> bool {
    let action = a.get("action").and_then(Value::as_str).unwrap_or("");
    match name {
        "act" | "window" => action == "close",
        "apps" => matches!(action, "close" | "stop"),
        "web" => matches!(
            action,
            // (`owner` ends the hidden browser before it shows it: held, it took 4 s to go)
            "close" | "stop" | "close_tab" | "owner" | "show" | "sign_in"
        ),
        _ => false,
    }
}

/// The desktop's windows before a call.
pub struct Seen {
    wins: Vec<Win>,
}

impl Seen {
    pub fn now() -> Seen {
        Seen { wins: listed() }
    }
}

fn listed() -> Vec<Win> {
    win::list(true, &private::scan())
}

fn handles(w: &[Win]) -> Vec<isize> {
    let mut v: Vec<isize> = w.iter().map(|w| w.hwnd).collect();
    v.sort_unstable();
    v
}

/// The windows once the call's effect has settled: the first change within [`FIRST`], then
/// until the list holds still for [`STILL`] (at most [`SETTLE_MAX`]); woken by window events.
/// The loop reads only the windows' handles ([`win::shown_handles`]); the whole list, with its
/// private scan, is read once at the end.
fn settled(before: &[isize]) -> Option<Vec<Win>> {
    settle(before, sorted_handles, listed)
}

fn sorted_handles() -> Vec<isize> {
    let mut v = win::shown_handles();
    v.sort_unstable();
    v
}

/// [`settled`] with the reads given: `handles` the sorted handles now, `full` the whole list.
fn settle<T>(
    before: &[isize],
    mut handles: impl FnMut() -> Vec<isize>,
    full: impl FnOnce() -> T,
) -> Option<T> {
    let t0 = Instant::now();
    let mut now = crate::wait::until(
        FIRST,
        Duration::from_millis(20),
        Some(Duration::from_millis(40)),
        || {
            let h = handles();
            (h != before).then_some(h)
        },
    )?;
    while t0.elapsed() < SETTLE_MAX {
        let left = SETTLE_MAX.saturating_sub(t0.elapsed()).min(STILL);
        match crate::wait::until(
            left,
            Duration::from_millis(20),
            Some(Duration::from_millis(40)),
            || {
                let h = handles();
                (h != now).then_some(h)
            },
        ) {
            Some(h) => now = h,
            None => break,
        }
    }
    Some(full())
}

/// What a window is to the app that has it: `dialog of x.exe`, `menu of x.exe`.
fn kind(w: &Win) -> String {
    // SAFETY: a pure query on a window handle.
    let owned = unsafe { GetWindow(w.h(), GW_OWNER) }.is_ok_and(|o| !o.0.is_null());
    let what = match w.class.as_str() {
        "#32768" => "menu",
        "#32770" => "dialog",
        "ComboLBox" => "drop-down",
        _ if owned => "dialog",
        _ => "window",
    };
    format!("{what} of {}", w.process)
}

/// A window Windows makes beside an app's own, with nothing in it to read or use: a menu's or a
/// drop-down's shadow, an input method's window. Left out of what opened and closed (as built a
/// drop-down's shadow counted as a second window, and the drop-down's items were never listed).
fn system_helper(class: &str) -> bool {
    matches!(
        class,
        "SysShadow" | "IME" | "MSCTFIME UI" | "CicMarshalWndClass"
    ) || class.ends_with("Shadow")
}

/// One window as the change lines name it.
fn named(w: &Win) -> String {
    if w.private {
        return format!("{} [private: {}]", hwnd_hex(w.hwnd), w.private_why);
    }
    let title = if w.title.trim().is_empty() {
        format!("({})", w.class)
    } else {
        q(&clip(&w.title, 80))
    };
    format!("{} {title} ({})", hwnd_hex(w.hwnd), kind(w))
}

/// `r` with what the call changed appended (nothing when nothing changed).
pub fn tell(ctx: &mut Ctx, before: Seen, mut r: Res) -> Res {
    if r.error {
        return r;
    }
    let was = handles(&before.wins);
    let Some(now) = settled(&was) else {
        return r;
    };
    let is = handles(&now);
    let opened: Vec<&Win> = now
        .iter()
        .filter(|w| was.binary_search(&w.hwnd).is_err() && !system_helper(&w.class))
        .collect();
    let closed: Vec<&Win> = before
        .wins
        .iter()
        .filter(|w| is.binary_search(&w.hwnd).is_err() && !system_helper(&w.class))
        .collect();
    let mut lines: Vec<String> = Vec::new();
    lines.extend(opened.iter().map(|w| format!("opened: {}", named(w))));
    lines.extend(closed.iter().map(|w| format!("closed: {}", named(w))));
    // one window of an app that was already here: its controls, ready to use
    if let [w] = opened.as_slice()
        && !w.private
        && (crate::desktop::on_hidden() || crate::desktop::ghost())
        && before.wins.iter().any(|b| b.pid == w.pid)
        && !crate::uia::is_qt_class(&w.class)
    {
        lines.extend(controls(ctx, w));
    }
    if lines.is_empty() {
        return r;
    }
    let add = lines.join("\n");
    match r
        .parts
        .iter_mut()
        .rev()
        .find(|p| matches!(p, Part::Text(_)))
    {
        Some(Part::Text(t)) => {
            t.push('\n');
            t.push_str(&add);
        }
        _ => r.parts.push(Part::Text(add)),
    }
    r
}

/// The controls of a window that opened, each with its ref (at most [`LIST_MAX`]).
fn controls(ctx: &mut Ctx, w: &Win) -> Vec<String> {
    let p = private::scan();
    if ctx.uia().is_err() {
        return Vec::new();
    }
    let u = ctx.uia.as_ref().expect("made above");
    let Ok(root) = u.window(HWND(w.hwnd as *mut _)) else {
        return Vec::new();
    };
    // its controls and the text beside them (a dialog's question), as ui_tree
    // interactive_only=true lists them; the window's own line first is left out
    let Ok((lines, _, skipped)) = u.tree(
        w.hwnd,
        &root,
        &p,
        &mut ctx.refs,
        12,
        LIST_MAX + 1,
        false,
        true,
    ) else {
        return Vec::new();
    };
    let shown: Vec<&String> = lines.iter().skip(1).take(LIST_MAX).collect();
    let mut out = vec![format!("  in it ({}):", shown.len())];
    out.extend(shown.iter().map(|l| format!("  {}", l.trim_start())));
    if lines.len() > LIST_MAX + 1 || skipped > 0 {
        out.push(format!(
            "  (more: ui_tree window={} lists them all)",
            hwnd_hex(w.hwnd)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    /// The calls that close a window or end an app are the ones the refs let go before; a read
    /// or a press keeps them.
    #[test]
    fn a_closing_call_is_told_apart() {
        use serde_json::json;
        for (name, action) in [
            ("web", "close"),
            ("web", "close_tab"),
            ("window", "close"),
            ("apps", "stop"),
            ("apps", "close"),
            ("act", "close"),
        ] {
            assert!(
                super::closes(name, &json!({"action": action})),
                "{name} {action}"
            );
        }
        for (name, action) in [
            ("web", "read"),
            ("web", "click"),
            ("window", "focus"),
            ("act", "click"),
        ] {
            assert!(
                !super::closes(name, &json!({"action": action})),
                "{name} {action}"
            );
        }
        assert!(!super::closes("apps", &json!({})));
    }

    /// The settle reads the cheap handles while it waits and the whole list once, at the end;
    /// nothing changed is no answer and no whole read.
    #[test]
    fn the_settle_reads_the_whole_list_once() {
        let before = vec![1, 2];
        let mut reads = 0;
        let mut seq = vec![vec![1, 2], vec![1, 2, 3], vec![1, 2, 3]].into_iter();
        let mut wholes = 0;
        let got = super::settle(
            &before,
            || {
                reads += 1;
                seq.next().unwrap_or_else(|| vec![1, 2, 3])
            },
            || {
                wholes += 1;
                "whole"
            },
        );
        assert_eq!(got, Some("whole"));
        assert_eq!(wholes, 1);
        assert!(reads >= 3, "{reads}");
        let mut wholes = 0;
        let none = super::settle(&before, || vec![1, 2], || wholes += 1);
        assert_eq!(none, None);
        assert_eq!(wholes, 0);
    }

    /// A drop-down's shadow and an input method's window are not what an action opened.
    #[test]
    fn shadows_and_input_method_windows_are_not_counted() {
        for c in ["SysShadow", "IME", "MSCTFIME UI", "CicMarshalWndClass"] {
            assert!(super::system_helper(c), "{c}");
        }
        for c in [
            "ComboLBox",
            "#32768",
            "#32770",
            "Notepad",
            "Chrome_WidgetWin_1",
        ] {
            assert!(!super::system_helper(c), "{c}");
        }
    }
}
