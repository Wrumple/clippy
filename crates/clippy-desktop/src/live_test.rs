//! End to end on a real window of the test's own: a classic Win32 window with a text box, a
//! button and a check box, placed far off every monitor and never activated (nothing shows on
//! the owner's screen). Every tool that reads or acts through UI Automation is driven the way
//! an agent would, through `tools::call` and the MCP handler.

use crate::testkit::{CLICKED, TestWindow};
use crate::tools::{self, Ctx, Part};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

fn text_of(res: &tools::Res) -> String {
    res.parts
        .iter()
        .filter_map(|p| match p {
            Part::Text(t) => Some(t.clone()),
            Part::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const DESK: &str = "clippy-live";

/// One live test at a time: UI Automation clients of several tests at once on fresh desktops
/// answered `0x80004005` now and then.
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LIVE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a hidden desktop can be made and read here; when not, `test` says it is skipped.
pub(crate) fn live_desktop(test: &str) -> bool {
    // its first call makes a desktop and reads it: one live test at a time, as the rest
    let _one = serial();
    crate::testkit::has(crate::testkit::Need::Desktop, test)
}

/// Every keyboard and mouse event flagged INJECTED (made by SendInput / keybd_event, never by a
/// person's own keys or pointer) that a [`InjectWatch`] saw, in order: `key <msg> <vk>` or
/// `mouse <msg>`.
static INJECTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn injected_log() -> std::sync::MutexGuard<'static, Vec<String>> {
    INJECTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

unsafe extern "system" fn watch_keys(
    code: i32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, KBDLLHOOKSTRUCT};
    // SAFETY: a low-level keyboard hook's lParam is a KBDLLHOOKSTRUCT for code 0 (HC_ACTION).
    unsafe {
        if code == 0 {
            let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            // LLKHF_INJECTED 0x10, LLKHF_LOWER_IL_INJECTED 0x02
            if k.flags.0 & 0x12 != 0 {
                injected_log().push(format!("key 0x{:x} 0x{:x}", wp.0, k.vkCode));
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

unsafe extern "system" fn watch_mouse(
    code: i32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, MSLLHOOKSTRUCT};
    // SAFETY: a low-level mouse hook's lParam is an MSLLHOOKSTRUCT for code 0 (HC_ACTION).
    unsafe {
        if code == 0 {
            let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
            // LLMHF_INJECTED 0x01, LLMHF_LOWER_IL_INJECTED 0x02
            if m.flags & 0x03 != 0 {
                injected_log().push(format!("mouse 0x{:x}", wp.0));
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// A low-level keyboard and mouse hook for as long as it lives (tests only: the library itself
/// never installs one), on a thread of its own on the owner's desktop with a message loop, that
/// logs every injected event ([`INJECTED`]).
pub(crate) struct InjectWatch {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl InjectWatch {
    pub(crate) fn start() -> InjectWatch {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::spawn(move || {
            // SAFETY: hooks set and removed on this thread, which runs their message loop.
            unsafe {
                let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok();
                let k =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(watch_keys), inst.map(Into::into), 0);
                let m = SetWindowsHookExW(WH_MOUSE_LL, Some(watch_mouse), inst.map(Into::into), 0);
                // a message queue before the thread id goes out (PostThreadMessage needs one)
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let _ = tx.send((
                    windows::Win32::System::Threading::GetCurrentThreadId(),
                    k.is_ok() && m.is_ok(),
                ));
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Ok(k) = k {
                    let _ = UnhookWindowsHookEx(k);
                }
                if let Ok(m) = m {
                    let _ = UnhookWindowsHookEx(m);
                }
            }
        });
        let (thread, ok) = rx.recv().expect("the hook thread");
        assert!(ok, "the low-level hooks were not set");
        InjectWatch {
            thread,
            join: Some(join),
        }
    }
}

impl Drop for InjectWatch {
    fn drop(&mut self) {
        // SAFETY: a WM_QUIT to this watch's own thread.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(
                self.thread,
                windows::Win32::UI::WindowsAndMessaging::WM_QUIT,
                Default::default(),
                Default::default(),
            );
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// The owner's pointer and window in front, and their last real input; and every injected key
/// or mouse event while it lives. The pointer and the window in front are compared only while
/// no real input has arrived since: a person using the PC during the run moves both themselves.
/// An injected event fails it either way (a person's own keys are never flagged injected).
pub(crate) struct Owner {
    pointer: (i32, i32),
    front: isize,
    input: u32,
    /// Where [`INJECTED`] stood when this began.
    seen: usize,
    _watch: InjectWatch,
}

impl Owner {
    pub(crate) fn now() -> Owner {
        let watch = InjectWatch::start();
        Owner {
            pointer: crate::win::cursor(),
            front: crate::win::foreground(),
            input: crate::win::last_input(),
            seen: injected_log().len(),
            _watch: watch,
        }
    }

    /// The injected events seen since this began.
    pub(crate) fn injected(&self) -> Vec<String> {
        injected_log()[self.seen..].to_vec()
    }

    /// Nothing of the owner's moved and no input was injected (the pointer and the window in
    /// front asked only while nobody else could have moved them).
    pub(crate) fn untouched(&self, what: &str) {
        let inj = self.injected();
        assert!(inj.is_empty(), "input was injected: {what}: {inj:?}");
        if crate::win::last_input() != self.input {
            return;
        }
        assert_eq!(
            crate::win::cursor(),
            self.pointer,
            "the pointer moved: {what}"
        );
        assert_eq!(
            crate::win::foreground(),
            self.front,
            "the window in front changed: {what}"
        );
    }
}

fn on(ctx: &mut Ctx, tool: &str, mut args: Value) -> tools::Res {
    args["desktop"] = json!(DESK);
    tools::call(ctx, tool, args)
}

fn ok(ctx: &mut Ctx, tool: &str, args: Value) -> String {
    let r = on(ctx, tool, args.clone());
    let t = text_of(&r);
    assert!(!r.error, "{tool} {args}: {t}");
    t
}

fn ref_on(text: &str, needle: &str) -> String {
    let line = text
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line with {needle:?} in:\n{text}"));
    line.split_whitespace()
        .find(|w| w.starts_with('e') && w[1..].chars().all(|c| c.is_ascii_digit()))
        .unwrap()
        .to_string()
}

#[test]
fn an_agent_reads_and_drives_a_window_without_touching_the_pointer() {
    if !live_desktop("an_agent_reads_and_drives_a_window")
        || !crate::testkit::has(
            crate::testkit::Need::Ocr,
            "an_agent_reads_and_drives_a_window",
        )
    {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    let tw = TestWindow::open("clippy test window", Some(DESK), -30000);
    let win = crate::util::hwnd_hex(tw.main);
    let mut ctx = Ctx::new(false);

    let owner = Owner::now();

    // the tree lists all three controls (the window sits off every monitor: offscreen=true)
    let tree = ok(
        &mut ctx,
        "ui_tree",
        json!({"window": win, "offscreen": true}),
    );
    assert!(tree.contains("Button \"Press me\""), "{tree}");
    assert!(tree.contains("CheckBox \"Check this\""), "{tree}");
    assert!(tree.contains("value=\"hello\""), "{tree}");

    // find + set_value + read on the text box
    let found = ok(
        &mut ctx,
        "find_elements",
        json!({"window": win, "type": "Edit"}),
    );
    let edit = ref_on(&found, "Edit");
    let said = ok(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "set_value", "value": "clippy wrote this"}),
    );
    assert!(said.contains("value set"), "{said}");
    assert_eq!(
        ok(&mut ctx, "act", json!({"ref": edit, "action": "read"})),
        "clippy wrote this"
    );

    // click by name (Invoke) and toggle the check box by name
    ok(
        &mut ctx,
        "act",
        json!({"window": win, "name": "Press me", "action": "click"}),
    );
    let t0 = std::time::Instant::now();
    while !CLICKED.load(Ordering::SeqCst) && t0.elapsed().as_secs() < 3 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        CLICKED.load(Ordering::SeqCst),
        "the button's click never arrived"
    );
    let toggled = ok(
        &mut ctx,
        "act",
        json!({"window": win, "name": "Check this", "action": "toggle"}),
    );
    assert!(toggled.contains("toggle:on"), "{toggled}");

    // a picture of the covered, off-screen window, with marks on its controls
    let r = on(
        &mut ctx,
        "screenshot",
        json!({"window": win, "marks": true}),
    );
    assert!(!r.error, "{}", text_of(&r));
    let png = r
        .parts
        .iter()
        .find_map(|p| {
            if let Part::Image { data, .. } = p {
                Some(data.clone())
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(&png[..4], b"\x89PNG");
    let t = text_of(&r);
    assert!(t.contains("Marks") && t.contains("Press me"), "{t}");

    // Windows OCR reads the button's caption off that picture
    let o = ok(&mut ctx, "ocr", json!({"window": win, "find": "Press"}));
    assert!(o.contains("centre"), "{o}");

    // the window is found by its title too, and waiting for it answers at once
    let w = ok(
        &mut ctx,
        "wait_for",
        json!({"window": "clippy test window", "timeout_ms": 2000}),
    );
    assert!(w.contains(&win), "{w}");

    // none of that moved the owner's pointer
    owner.untouched("reading and acting");

    // the same through MCP: a screenshot answers with an image block
    let mut out = Vec::new();
    crate::mcp::handle(
        &mut ctx,
        &json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "screenshot", "arguments": {"window": win, "desktop": DESK}}}),
        &mut out,
    );
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["result"]["isError"], false, "{v}");
    assert_eq!(v["result"]["content"][0]["type"], "image");
    assert_eq!(v["result"]["content"][0]["mimeType"], "image/png");

    // a private window is never resolved, whatever names it (looked up from the desktop's own thread)
    let (w2, main) = (win.clone(), tw.main);
    std::thread::spawn(move || {
        crate::desktop::Desk::open(DESK).unwrap().enter().unwrap();
        let mut p = crate::private::Private::default();
        p.pids.insert(std::process::id());
        let refused = crate::win::resolve(&json!(w2), &p).err().unwrap();
        assert!(refused.contains("private"), "{refused} {main}");
        assert!(crate::win::resolve(&json!("clippy test window"), &p).is_err());
    })
    .join()
    .unwrap();

    // refused by handle as the owner's own browser: the refusal names the ask only in an MCP
    // server's call on the owner's desktop (a thread of the process's own desktop), never for
    // another kind of private window (nothing is shown: the window stays on the test's desktop)
    let w3 = win.clone();
    std::thread::spawn(move || {
        let me = std::process::id();
        let mut p = crate::private::Private::default();
        p.pids.insert(me);
        p.grantable.insert(me, me);
        let refused = |p: &crate::private::Private, mcp: bool| {
            crate::grant::offering(mcp, || crate::win::resolve(&json!(w3), p))
                .err()
                .unwrap()
        };
        let r = refused(&p, true);
        assert!(
            r.starts_with("that window is private (")
                && r.contains(&format!("window action=ask_owner window={w3} asks them")),
            "{r}"
        );
        assert!(!refused(&p, false).contains("ask_owner"));
        p.grantable.clear();
        assert!(!refused(&p, true).contains("ask_owner"));
    })
    .join()
    .unwrap();
}

/// `process` lists the windows of the desktop the call works on; a window elsewhere is counted
/// with where it is, its title never shown (as built it was a desktop-free tool and listed the
/// owner's desktop's windows, titles and all, from a headless call).
#[test]
fn process_titles_only_the_windows_of_the_callers_desktop() {
    if !live_desktop("process_titles_only_the_windows_of_the_callers_desktop") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const A: &str = "clippy-proc-a";
    const B: &str = "clippy-proc-b";
    let tw = TestWindow::open("clippy proc secret title", Some(A), 100);
    let _b = crate::desktop::Desk::create(B).unwrap();
    let mut ctx = Ctx::new(false);
    let pid = std::process::id();
    let r = tools::call(&mut ctx, "process", json!({"pid": pid, "desktop": B}));
    let t = text_of(&r);
    assert!(!r.error, "{t}");
    assert!(!t.contains("clippy proc secret title"), "{t}");
    assert!(
        t.contains(&format!("on desktop {A}: desktop={A} shows")),
        "{t}"
    );
    // on its own desktop it is listed with its title
    let r = tools::call(&mut ctx, "process", json!({"pid": pid, "desktop": A}));
    let t = text_of(&r);
    assert!(t.contains("clippy proc secret title"), "{t}");
    assert!(t.contains(&crate::util::hwnd_hex(tw.main)), "{t}");
    // another program's window, on a desktop none of this process's threads is on (as an
    // agent's CLI call sees another agent's app): counted all the same
    const C: &str = "clippy-proc-c";
    let c = crate::desktop::Desk::create(C).unwrap();
    let app = c.launch("charmap.exe", None).unwrap();
    struct End((u32, u64));
    impl Drop for End {
        fn drop(&mut self) {
            crate::tools::run::terminate(self.0);
        }
    }
    let _end = End(app);
    // a busy CI runner has taken over 10 s to show Character Map's window
    let until = std::time::Instant::now() + std::time::Duration::from_secs(40);
    let line = format!("1 window on desktop {C}: desktop={C} shows it");
    let mut t = String::new();
    while std::time::Instant::now() < until && !t.contains(&line) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let r = tools::call(&mut ctx, "process", json!({"pid": app.0, "desktop": B}));
        t = text_of(&r);
    }
    assert!(t.contains(&line), "{t}");
    assert!(!t.contains("Character Map"), "{t}");
}

#[test]
fn window_targeted_input_clicks_and_types_without_the_owners_devices() {
    if !live_desktop("window_targeted_input_clicks_and_types") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-input";
    let tw = TestWindow::open("clippy input window", Some(D), 100);
    let win = crate::util::hwnd_hex(tw.main);
    let mut ctx = Ctx::new(false);
    let owner = Owner::now();
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a.clone());
        (text_of(&r), r.error)
    };
    let (found, _) = go(&mut ctx, "find_elements", json!({"window": win}));
    let check = ref_on(&found, "CheckBox");
    let edit = ref_on(&found, "Edit");
    let (t, e) = go(&mut ctx, "input", json!({"action": "click", "ref": check}));
    assert!(!e, "{t}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let (tree, _) = go(&mut ctx, "ui_tree", json!({"window": win}));
    assert!(
        tree.contains("toggle:on"),
        "the posted click toggled it: {tree}"
    );
    // click the text box (it takes the focus), then type into it
    go(&mut ctx, "input", json!({"action": "click", "ref": edit}));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (t, e) = go(
        &mut ctx,
        "input",
        json!({"action": "type", "text": "XYZ", "window": win}),
    );
    assert!(!e, "{t}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let (read, _) = go(&mut ctx, "act", json!({"ref": edit, "action": "read"}));
    assert!(read.contains("XYZ"), "typed into the text box: {read}");
    // the real clipboard is never reachable from a hidden desktop
    let (t, e) = go(&mut ctx, "clipboard", json!({"action": "read"}));
    assert!(e && t.contains("headless"), "{t}");
    // bringing a window forward THERE leaves the owner's window in front where it was
    let (t, _) = go(
        &mut ctx,
        "window",
        json!({"window": win, "action": "focus"}),
    );
    owner.untouched(&format!("window focus: {t}"));
    // a key combo goes to the window as messages too (Backspace takes the last character)
    let (t, e) = go(
        &mut ctx,
        "input",
        json!({"action": "keys", "keys": "backspace", "window": win}),
    );
    assert!(!e, "{t}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let (read, _) = go(&mut ctx, "act", json!({"ref": edit, "action": "read"}));
    assert!(read.contains("XY") && !read.contains("XYZ"), "{read}");
    // with no window named the keys go to this desktop's front window (as built: the system's
    // foreground, which is 0 from a hidden desktop, so it always failed)
    let (t, e) = go(&mut ctx, "input", json!({"action": "type", "text": "Q"}));
    assert!(!e, "{t}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    let (read, _) = go(&mut ctx, "act", json!({"ref": edit, "action": "read"}));
    assert!(read.contains("XYQ"), "{read}");
    // nothing of the owner's moved
    owner.untouched("window-targeted input");
}

/// A window whose "Ask" button opens a question (a message box it owns): Yes and No, and the
/// question as a text beside them. On a desktop of the test's own.
struct AskWindow {
    main: isize,
    /// A list box of two items, Alpha and Beta.
    list: isize,
    /// A drop-down list (a combo box): Red, Green.
    combo: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Set when an [`AskWindow`]'s list box reports a double-click (what `open` on an item is).
static LIST_OPENED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

unsafe extern "system" fn ask_proc(
    h: windows::Win32::Foundation::HWND,
    m: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: this window's own procedure, on its own thread.
    unsafe {
        if m == WM_COMMAND && (wp.0 & 0xFFFF) == 201 {
            MessageBoxW(
                Some(h),
                windows::core::w!("Save changes?"),
                windows::core::w!("Question"),
                MB_YESNO,
            );
            return windows::Win32::Foundation::LRESULT(0);
        }
        // LBN_DBLCLK from the list box
        if m == WM_COMMAND && (wp.0 & 0xFFFF) == 301 && ((wp.0 >> 16) & 0xFFFF) == 2 {
            LIST_OPENED.store(true, Ordering::SeqCst);
        }
        if m == WM_DESTROY {
            PostQuitMessage(0);
        }
        DefWindowProcW(h, m, wp, lp)
    }
}

impl AskWindow {
    fn open(desk: &'static str) -> AskWindow {
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let d = crate::desktop::Desk::create(desk).unwrap();
            d.enter().unwrap();
            // SAFETY: a window, its button and a message loop owned by this thread.
            unsafe {
                let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(ask_proc),
                    hInstance: inst.into(),
                    lpszClassName: w!("ClippyAsk2"),
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let main = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("ClippyAsk2"),
                    w!("Ask window"),
                    WS_OVERLAPPED | WS_CAPTION,
                    50,
                    50,
                    420,
                    200,
                    None,
                    None,
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Button"),
                    w!("Ask"),
                    WS_CHILD | WS_VISIBLE,
                    10,
                    10,
                    120,
                    36,
                    Some(main),
                    Some(HMENU(201 as *mut _)),
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
                let list = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("ListBox"),
                    w!(""),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(1), // LBS_NOTIFY
                    150,
                    10,
                    200,
                    100,
                    Some(main),
                    Some(HMENU(301 as *mut _)),
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                for item in [w!("Alpha"), w!("Beta")] {
                    SendMessageW(
                        list,
                        0x0180, // LB_ADDSTRING
                        None,
                        Some(windows::Win32::Foundation::LPARAM(item.as_ptr() as isize)),
                    );
                }
                let combo = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("ComboBox"),
                    w!(""),
                    WS_CHILD | WS_VISIBLE | WS_VSCROLL | WINDOW_STYLE(3), // CBS_DROPDOWNLIST
                    10,
                    60,
                    120,
                    120,
                    Some(main),
                    Some(HMENU(401 as *mut _)),
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                for item in [w!("Red"), w!("Green")] {
                    SendMessageW(
                        combo,
                        0x0143, // CB_ADDSTRING
                        None,
                        Some(windows::Win32::Foundation::LPARAM(item.as_ptr() as isize)),
                    );
                }
                let fixed = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("ListBox"),
                    w!(""),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(0x4001), // LBS_NOSEL | LBS_NOTIFY
                    10,
                    100,
                    120,
                    40,
                    Some(main),
                    Some(HMENU(501 as *mut _)),
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                SendMessageW(
                    fixed,
                    0x0180, // LB_ADDSTRING
                    None,
                    Some(windows::Win32::Foundation::LPARAM(
                        w!("Fixed").as_ptr() as isize
                    )),
                );
                tx.send((main.0 as isize, list.0 as isize, combo.0 as isize))
                    .unwrap();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            drop(d);
        });
        let (main, list, combo) = rx.recv().unwrap();
        AskWindow {
            main,
            list,
            combo,
            thread: Some(thread),
        }
    }
}

impl Drop for AskWindow {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        // SAFETY: a posted close to this test's own window.
        unsafe {
            let _ = PostMessageW(
                Some(windows::Win32::Foundation::HWND(self.main as *mut _)),
                WM_CLOSE,
                Default::default(),
                Default::default(),
            );
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What an agent meets on a hidden desktop: what opened and closed after a click, the window
/// in front there, a handle or ref from another desktop refused, waits that can't end failing
/// at once, and an act there as fast as a read.
#[test]
fn a_dialog_on_a_hidden_desktop_is_seen_and_answered() {
    if !live_desktop("a_dialog_on_a_hidden_desktop_is_seen_and_answered") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-core-ask";
    const OTHER: &str = "clippy-core-other";
    let ask = AskWindow::open(D);
    let other = TestWindow::open("clippy other window", Some(OTHER), 100);
    let mut ctx = Ctx::new(false);
    let owner = Owner::now();
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a);
        (text_of(&r), r.error)
    };
    let main = crate::util::hwnd_hex(ask.main);
    let (o, _) = go(&mut ctx, "overview", json!({}));
    assert!(o.starts_with(&format!("Desktop: {D}")), "{o}");
    assert!(o.contains("In front: ") && o.contains("Ask window"), "{o}");

    // a click that opens a dialog says so, with the dialog's controls (as built: `invoked`)
    let (found, _) = go(
        &mut ctx,
        "find_elements",
        json!({"window": main, "name": "Ask"}),
    );
    let button = ref_on(&found, "Button");
    let t0 = std::time::Instant::now();
    let (t, e) = go(&mut ctx, "act", json!({"ref": button, "action": "click"}));
    let took = t0.elapsed();
    assert!(!e, "{t}");
    assert!(
        t.contains("opened: ") && t.contains("\"Question\" (dialog of"),
        "{t}"
    );
    assert!(
        t.contains("Button \"Yes\"") && t.contains("Save changes?"),
        "{t}"
    );
    assert!(
        took < std::time::Duration::from_millis(1500),
        "{took:?}: {t}"
    );
    let yes = ref_on(&t, "Button \"Yes\"");
    // in front there: the dialog
    let (o, _) = go(&mut ctx, "overview", json!({}));
    assert!(
        o.lines()
            .any(|l| l.starts_with("In front: ") && l.contains("Question")),
        "{o}"
    );
    // the question stays beside its buttons in an interactive-only tree
    let (tree, _) = go(
        &mut ctx,
        "ui_tree",
        json!({"window": "Question", "interactive_only": true}),
    );
    assert!(
        tree.contains("Save changes?") && tree.contains("\"No\""),
        "{tree}"
    );
    // `foreground` there is that dialog, never the owner's window
    let (fg, e) = go(
        &mut ctx,
        "ui_tree",
        json!({"window": "foreground", "depth": 0}),
    );
    assert!(!e && fg.contains("Question"), "{fg}");

    // a handle of another desktop's window is refused, naming where it is
    let (t, e) = go(
        &mut ctx,
        "ui_tree",
        json!({"window": crate::util::hwnd_hex(other.main)}),
    );
    assert!(e && t.contains("is not on this desktop"), "{t}");
    // SAFETY: a lookup of the owner's taskbar by class (only its handle is used: refused below).
    let tray = unsafe {
        windows::Win32::UI::WindowsAndMessaging::FindWindowW(
            windows::core::w!("Shell_TrayWnd"),
            None,
        )
    };
    if let Ok(tray) = tray {
        let (t, e) = go(
            &mut ctx,
            "ui_tree",
            json!({"window": crate::util::hwnd_hex(tray.0 as isize)}),
        );
        assert!(
            e && t.contains("is on the owner's desktop: say desktop=real"),
            "{t}"
        );
    }

    // a ref names its desktop: another desktop named with it is refused, none named goes there
    let (t, e) = tools::call(
        &mut ctx,
        "act",
        json!({"ref": yes, "action": "focus", "desktop": OTHER}),
    )
    .pipe(|r| (text_of(&r), r.error));
    assert!(e && t.contains(&format!("desktop {D}")), "{t}");

    // waits that can't end fail at once
    let t0 = std::time::Instant::now();
    let (t, e) = go(
        &mut ctx,
        "wait_for",
        json!({"text": "x", "timeout_ms": 5000}),
    );
    assert!(e && t.contains("no screen"), "{t}");
    let (t, e) = go(
        &mut ctx,
        "wait_for",
        json!({"foreground": "x", "timeout_ms": 5000}),
    );
    assert!(e && t.contains("no window in front"), "{t}");
    let (t, e) = go(
        &mut ctx,
        "wait_for",
        json!({"window": "No such window 4c2", "gone": true, "timeout_ms": 5000}),
    );
    assert!(e && t.contains("no window matched"), "{t}");
    assert!(t0.elapsed() < std::time::Duration::from_millis(1500));
    let (t, e) = go(
        &mut ctx,
        "wait_for",
        json!({"ref": yes, "prop": "enabled", "equals": true, "timeout_ms": 2000}),
    );
    assert!(!e, "{t}");

    // a window brought forward there answers at once and says what to use
    let (t, e) = go(
        &mut ctx,
        "window",
        json!({"window": main, "action": "focus"}),
    );
    assert!(!e && t.contains("no window in front"), "{t}");

    // the answer closes the dialog: said, and the ref is gone after
    let r = tools::call(&mut ctx, "act", json!({"ref": yes, "action": "click"}));
    let t = text_of(&r);
    assert!(
        !r.error && t.contains("closed: ") && t.contains("Question"),
        "{t}"
    );
    let (t, e) = go(
        &mut ctx,
        "wait_for",
        json!({"ref": yes, "gone": true, "timeout_ms": 2000}),
    );
    assert!(!e && t.contains("gone"), "{t}");
    // a click on a list's item selects it (as built it was the item's default action: a
    // double-click, which opens a file)
    let (items, _) = go(
        &mut ctx,
        "find_elements",
        json!({"window": main, "type": "ListItem"}),
    );
    let (alpha, beta) = (ref_on(&items, "\"Alpha\""), ref_on(&items, "\"Beta\""));
    let (t, e) = go(&mut ctx, "act", json!({"ref": beta, "action": "click"}));
    assert!(!e && t.contains("selected"), "{t}");
    // a list's item is a proxy by its place: once Alpha goes, Beta stands where Alpha was,
    // and Alpha's ref is refused instead of acting on Beta
    // SAFETY: a message to this test's own list box (its thread answers it).
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageW(
            windows::Win32::Foundation::HWND(ask.list as *mut _),
            0x0182, // LB_DELETESTRING
            Some(windows::Win32::Foundation::WPARAM(0)),
            None,
        );
    }
    let (t, e) = go(&mut ctx, "act", json!({"ref": alpha, "action": "select"}));
    assert!(e && t.contains("the element changed"), "{t}");

    // a number that is no window is taken for a pid (launch answers with pids): its window
    let (t, e) = go(
        &mut ctx,
        "ui_tree",
        json!({"window": std::process::id(), "depth": 0}),
    );
    assert!(!e && t.contains("Ask window"), "{t}");
    owner.untouched("a dialog on a hidden desktop");
}

/// A pattern call on a hidden desktop reaches nothing of the owner's: UI Automation's own "focus
/// the target first" step (a key it injects to win the foreground) never runs, and the call
/// answers in well under its old 2 s wait. As built the pattern ran on a helper thread on the
/// owner's desktop and every select / focus injected virtual key 0xB9 down and up there.
#[test]
fn acting_on_a_hidden_desktop_injects_nothing_and_answers_at_once() {
    if !live_desktop("acting_on_a_hidden_desktop_injects_nothing") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-core-inject";
    let ask = AskWindow::open(D);
    let tw = TestWindow::open("clippy inject window", Some(D), 300);
    let mut ctx = Ctx::new(false);
    let owner = Owner::now();
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a);
        (text_of(&r), r.error)
    };
    let main = crate::util::hwnd_hex(ask.main);
    let (items, _) = go(
        &mut ctx,
        "find_elements",
        json!({"window": main, "type": "ListItem"}),
    );
    let (alpha, beta) = (ref_on(&items, "\"Alpha\""), ref_on(&items, "\"Beta\""));
    let win = crate::util::hwnd_hex(tw.main);
    let (found, _) = go(&mut ctx, "find_elements", json!({"window": win}));
    let edit = ref_on(&found, "Edit");
    let check = ref_on(&found, "CheckBox");
    let mut slow = Vec::new();
    for (r, action) in [
        (&beta, "select"),
        (&alpha, "click"),
        (&beta, "focus"),
        (&edit, "focus"),
        (&check, "focus"),
    ] {
        let t0 = std::time::Instant::now();
        let (t, e) = go(&mut ctx, "act", json!({"ref": r, "action": action}));
        let took = t0.elapsed();
        assert!(!e, "act {action}: {t}");
        if took > std::time::Duration::from_millis(1500) {
            slow.push(format!("{action} {r} {took:?}: {t}"));
        }
        owner.untouched(&format!("act {action} on {r}: {t}"));
    }
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "type", "text": "ok"}),
    );
    assert!(!e, "{t}");
    owner.untouched(&format!("act type: {t}"));
    assert!(slow.is_empty(), "slow: {slow:?}");
}

/// A drop-down list's choice is picked by its name, a name it hasn't is refused, opening the
/// drop-down lists its items (as built its shadow counted as a second window and nothing was
/// listed), and `open` on a list's item is its double-click.
#[test]
fn a_drop_down_choice_is_picked_by_name_and_open_double_clicks_an_item() {
    if !live_desktop("a_drop_down_choice_is_picked_by_name") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-core-combo";
    let ask = AskWindow::open(D);
    let mut ctx = Ctx::new(false);
    let owner = Owner::now();
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a);
        (text_of(&r), r.error)
    };
    let main = crate::util::hwnd_hex(ask.main);
    let (found, _) = go(
        &mut ctx,
        "find_elements",
        json!({"window": main, "type": "ComboBox"}),
    );
    let combo = ref_on(&found, "ComboBox");
    let cur = || {
        // SAFETY: CB_GETCURSEL to this test's own combo box (its thread answers it).
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                windows::Win32::Foundation::HWND(ask.combo as *mut _),
                0x0147, // CB_GETCURSEL
                None,
                None,
            )
            .0
        }
    };
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": combo, "action": "select", "value": "Green"}),
    );
    assert!(!e && t.contains("selected \"Green\""), "{t}");
    assert_eq!(cur(), 1);
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": combo, "action": "set_value", "value": "Red"}),
    );
    assert!(!e, "{t}");
    assert_eq!(cur(), 0, "{t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": combo, "action": "select", "value": "Blue"}),
    );
    assert!(e && t.contains("\"Blue\" is not one of its choices"), "{t}");
    // its drop-down opens: one window, its items listed with refs
    let (t, e) = go(&mut ctx, "act", json!({"ref": combo, "action": "expand"}));
    assert!(!e, "{t}");
    assert!(!t.contains("SysShadow"), "{t}");
    assert!(
        t.contains("opened: ") && t.contains("ListItem \"Green\""),
        "{t}"
    );
    let (t, e) = go(&mut ctx, "act", json!({"ref": combo, "action": "collapse"}));
    assert!(!e && !t.contains("SysShadow"), "{t}");
    // `open` on a list's item double-clicks it (the list box tells its window)
    let (items, _) = go(
        &mut ctx,
        "find_elements",
        json!({"window": main, "type": "ListItem"}),
    );
    let alpha = ref_on(&items, "\"Alpha\"");
    LIST_OPENED.store(false, Ordering::SeqCst);
    let (t, e) = go(&mut ctx, "act", json!({"ref": alpha, "action": "open"}));
    assert!(!e && t.contains("opened"), "{t}");
    let t0 = std::time::Instant::now();
    while !LIST_OPENED.load(Ordering::SeqCst) && t0.elapsed().as_secs() < 2 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        LIST_OPENED.load(Ordering::SeqCst),
        "no double-click reached the list: {t}"
    );
    // an item of a list that selects nothing: a click is its default action, as it was before
    // a click on an item became a select (as built: the select's error)
    let fixed = ref_on(&items, "\"Fixed\"");
    let (t, e) = go(&mut ctx, "act", json!({"ref": fixed, "action": "click"}));
    assert!(!e && t.starts_with("invoked (it can't be selected)"), "{t}");
    owner.untouched("a drop-down and a list on a hidden desktop");
}

/// `.pipe` for a value (keeps the test's steps in reading order).
trait Pipe: Sized {
    fn pipe<T>(self, f: impl FnOnce(Self) -> T) -> T {
        f(self)
    }
}
impl<T> Pipe for T {}

/// A press that spends is asked about in any window, by every way an agent can press: `act`
/// (click, expand, any press), a posted click, a drag that starts or ends on it, Space while
/// it has the focus, and `act type|keys` on it. The test build's box is a no that shows
/// nothing; the button never hears the press.
#[test]
fn every_way_to_press_a_spending_button_asks_first_and_act_types_into_an_element() {
    use crate::testkit::EXTRA_CLICKED;
    if !live_desktop("every_way_to_press_a_spending_button_asks_first") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-spend";
    let tw = TestWindow::open_with("clippy shop window", Some(D), 140, Some("Place order"));
    let win = crate::util::hwnd_hex(tw.main);
    let mut ctx = Ctx::new(false);
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a.clone());
        (text_of(&r), r.error)
    };
    let asked = |t: &str, e: bool| e && t.contains("asked (test)") && t.contains("Place order");
    let (found, _) = go(&mut ctx, "find_elements", json!({"window": win}));
    let buy = ref_on(&found, "Place order");
    let edit = ref_on(&found, "Edit");
    let press = ref_on(&found, "Press me");
    for action in ["click", "invoke", "expand", "double_click", "toggle"] {
        let (t, e) = go(&mut ctx, "act", json!({"ref": buy, "action": action}));
        assert!(asked(&t, e), "act {action}: {t}");
    }
    let (t, e) = go(&mut ctx, "input", json!({"action": "click", "ref": buy}));
    assert!(asked(&t, e), "posted click: {t}");
    // a drag that starts on it (to the window's own title bar)
    let (t, e) = go(
        &mut ctx,
        "input",
        json!({"action": "drag", "ref": buy, "to_x": 160, "to_y": 150}),
    );
    assert!(asked(&t, e), "drag from it: {t}");
    // act type / keys on an element: into the text box, through its own window
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "set_value", "value": "x"}),
    );
    assert!(!e, "{t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "keys", "keys": ["end", "backspace"]}),
    );
    assert!(!e, "{t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "type", "text": "two words"}),
    );
    assert!(!e, "{t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": edit, "action": "keys", "keys": ["backspace"]}),
    );
    assert!(!e, "{t}");
    let t0 = std::time::Instant::now();
    let mut read = String::new();
    while t0.elapsed().as_secs() < 3 {
        read = go(&mut ctx, "act", json!({"ref": edit, "action": "read"})).0;
        if read == "two word" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(read, "two word");
    // Space or Enter on the button itself, through act type / keys and input
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": buy, "action": "keys", "keys": "space"}),
    );
    assert!(asked(&t, e), "keys space on it: {t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": buy, "action": "type", "text": "x y"}),
    );
    assert!(asked(&t, e), "a typed space on it: {t}");
    let (t, e) = go(
        &mut ctx,
        "act",
        json!({"ref": buy, "action": "keys", "keys": ["a", "enter"]}),
    );
    assert!(asked(&t, e), "enter after another key: {t}");
    // a button that spends nothing is pressed as asked
    let (t, e) = go(&mut ctx, "act", json!({"ref": press, "action": "click"}));
    assert!(!e, "{t}");
    assert!(
        !EXTRA_CLICKED.load(Ordering::SeqCst),
        "the spending button heard a press"
    );
    drop(tw);
}

/// The program `launch` starts on the hidden desktop in the test below: this very test binary
/// run on one test, which opens a window there for up to 25 s (or until the flag file goes).
#[test]
fn headless_child_window() {
    let flag = std::env::temp_dir().join("clippy-child.flag");
    let Ok(want) = std::fs::read_to_string(&flag) else {
        return;
    };
    // only the process the parent started (not the parent's own run of this test)
    if want.trim() == std::process::id().to_string() || want.trim().is_empty() {
        return;
    }
    // ... and only on a hidden desktop. The flag file alone isn't proof: one left behind by a
    // run that failed made the NEXT run's own pass over this test open the window on the
    // owner's screen (seen in review). A process `launch` started is born on the hidden desktop.
    match crate::desktop::thread_desktop() {
        Some(d) if !d.eq_ignore_ascii_case("Default") => {}
        _ => return,
    }
    crate::util::process_setup();
    let _tw = TestWindow::open("clippy child", None, 100);
    let t0 = std::time::Instant::now();
    while flag.exists() && t0.elapsed().as_secs() < 25 {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn launch_starts_an_app_on_the_hidden_desktop_and_it_is_read_and_ended_there() {
    if !live_desktop("launch_starts_an_app_on_the_hidden_desktop") {
        return;
    }
    crate::util::process_setup();
    const D: &str = "clippy-launch";
    let flag = std::env::temp_dir().join("clippy-child.flag");
    std::fs::write(&flag, std::process::id().to_string()).unwrap();
    // gone again however this test ends
    struct Flag(std::path::PathBuf);
    impl Drop for Flag {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _flag = Flag(flag.clone());
    let _one = serial();
    let mut ctx = Ctx::new(false);
    let owner = Owner::now();
    let go = |ctx: &mut Ctx, t: &str, mut a: Value| {
        a["desktop"] = json!(D);
        let r = tools::call(ctx, t, a);
        (text_of(&r), r.error)
    };
    // refused apps are never started
    for bad in [
        "keepassxc.exe",
        "cmd /c start chrome.exe",
        "\"C:\\Program Files\\KeePassXC\\KeePassXC.exe\"",
    ] {
        let (t, e) = go(&mut ctx, "launch", json!({"command": bad}));
        assert!(e && t.contains("not started"), "{bad}: {t}");
    }
    let exe = std::env::current_exe().unwrap();
    let cmd = format!(
        "\"{}\" --exact live_test::headless_child_window --nocapture",
        exe.display()
    );
    let (t, e) = go(
        &mut ctx,
        "launch",
        json!({"command": cmd, "wait_ms": 20000}),
    );
    assert!(!e && t.contains("clippy child"), "{t}");
    assert!(
        !t.contains("BLACK"),
        "a plain window must draw on the hidden desktop: {t}"
    );
    let launched = t;
    let (apps, _) = go(&mut ctx, "apps", json!({}));
    assert!(apps.contains("clippy child"), "{apps}");
    // its picture comes from the window, not the owner's screen
    let r = {
        let mut a = json!({"window": "clippy child"});
        a["desktop"] = json!(D);
        tools::call(&mut ctx, "screenshot", a)
    };
    assert!(!r.error, "{}", text_of(&r));
    assert!(text_of(&r).contains("hidden desktop"), "{}", text_of(&r));
    // a screen picture there is refused
    let (t, e) = go(&mut ctx, "screenshot", json!({}));
    assert!(e && t.contains("no screen"), "{t}");
    let (tree, _) = go(&mut ctx, "ui_tree", json!({"window": "clippy child"}));
    assert!(tree.contains("Press me"), "{tree}");
    let pid_in = |t: &str| -> u32 {
        t.split("started pid ")
            .nth(1)
            .and_then(|r| r.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no pid in: {t}"))
    };
    let alive = |pid: u32| crate::private::snapshot().iter().any(|p| p.pid == pid);
    let gone_within = |pid: u32, ms: u64| {
        let t0 = std::time::Instant::now();
        while alive(pid) && t0.elapsed().as_millis() < u128::from(ms) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        !alive(pid)
    };
    let mine = pid_in(&launched);

    // a second agent (an MCP server of its own) starts its app on the same hidden desktop
    let mut other = Ctx::new(false);
    let (t2, e) = go(
        &mut other,
        "launch",
        json!({"command": cmd, "wait_ms": 20000}),
    );
    assert!(!e, "{t2}");
    let theirs = pid_in(&t2);
    assert_ne!(mine, theirs);

    // a name that matches nothing is an error and ends nothing (as built it answered "no apps
    // on this desktop", and this test passed because the child ended by its flag file)
    let (t, e) = go(
        &mut ctx,
        "apps",
        json!({"action": "stop", "app": "no-such-app"}),
    );
    assert!(e && t.contains("matches"), "{t}");
    assert!(alive(mine) && alive(theirs));

    // an MCP server's app is in the server's job: it goes with the server's process however
    // that ends (crashed or killed too)
    let in_job = |pid: u32| {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        // SAFETY: a handle opened to ask, closed at once.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).unwrap();
            let mut yes = windows::core::BOOL(0);
            let _ = windows::Win32::System::JobObjects::IsProcessInJob(
                h,
                crate::desktop::job(),
                &mut yes,
            );
            let _ = windows::Win32::Foundation::CloseHandle(h);
            yes.as_bool()
        }
    };
    assert!(in_job(mine) && in_job(theirs));

    // the command line can't tell its apps from another agent's: an unnamed stop ends
    // nothing, and a name two apps match is refused with both
    let mut cli = Ctx::new(true);
    let (t, e) = go(&mut cli, "apps", json!({"action": "stop"}));
    assert!(e && t.contains("app=all"), "{t}");
    let (t, e) = go(
        &mut cli,
        "apps",
        json!({"action": "stop", "app": "clippy child"}),
    );
    assert!(
        e && t.contains("matches 2 apps")
            && t.contains(&format!("pid {mine}"))
            && t.contains(&format!("pid {theirs}")),
        "{t}"
    );
    assert!(alive(mine) && alive(theirs));

    // an unnamed stop ends the apps THIS agent started, never the other agent's
    let (t, e) = go(&mut ctx, "apps", json!({"action": "stop"}));
    assert!(!e && t.contains(&format!("ended pid {mine}")), "{t}");
    assert!(!t.contains(&theirs.to_string()), "{t}");
    assert!(gone_within(mine, 3000), "stop ended the app");
    assert!(alive(theirs), "the other agent's app runs on");
    let (apps, _) = go(&mut ctx, "apps", json!({}));
    assert!(
        apps.contains(&format!("pid {theirs}")) && !apps.contains(&format!("pid {mine}")),
        "{apps}"
    );
    // with nothing of its own left, an unnamed stop says so instead of taking the other's
    let (t, e) = go(&mut ctx, "apps", json!({"action": "stop"}));
    assert!(e && t.contains("another agent"), "{t}");
    assert!(alive(theirs));

    // the other agent's server goes without stopping its app: the app goes with it (nobody
    // can see a window on a hidden desktop, so nothing is left running there unseen)
    drop(other);
    assert!(
        gone_within(theirs, 3000),
        "an app is ended with the server that started it"
    );
    let _ = std::fs::remove_file(&flag);
    let (apps, _) = go(&mut ctx, "apps", json!({}));
    assert!(!apps.contains("clippy child"), "{apps}");
    // and none of it reached the owner's desktop
    owner.untouched("launch and stop");
    let real = tools::call(&mut ctx, "overview", json!({"desktop": "real"}));
    assert!(!text_of(&real).contains("clippy child"));
}

/// The env var that makes [`job_holder`] the short-lived server of the test below.
const JOB_HOLDER: &str = "CLIPPY_TEST_JOB_HOLDER";

/// The test below's stand-in for an MCP server: this test binary run on this one test, which
/// starts a program on a hidden desktop into its job, says its pid, and waits to be killed.
#[test]
fn job_holder() {
    let Ok(desk_name) = std::env::var(JOB_HOLDER) else {
        return;
    };
    let desk = crate::desktop::Desk::create(&desk_name).unwrap();
    let (pid, _) = desk
        .launch_held("ping.exe -n 30 127.0.0.1", None, true)
        .unwrap();
    println!("held pid {pid}");
    std::thread::sleep(std::time::Duration::from_secs(20));
}

/// A server killed outright (no shutdown, no drop) still takes what it started with it: the
/// job's last handle closes with the process, and Windows ends every process in it.
#[test]
fn a_killed_servers_apps_end_with_it() {
    use std::io::BufRead;
    if !live_desktop("a_killed_servers_apps_end_with_it") {
        return;
    }
    let desk = format!("clippy-core-job-{}", std::process::id());
    let mut holder = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "live_test::job_holder",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(JOB_HOLDER, &desk)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let out = std::io::BufReader::new(holder.stdout.take().unwrap());
    let child: u32 = out
        .lines()
        .map_while(Result::ok)
        // the test runner's own "test ... " may stand before it on the line
        .find_map(|l| {
            l.split("held pid ")
                .nth(1)
                .and_then(|p| p.trim().parse().ok())
        })
        .expect("the holder said no pid");
    let alive = |pid: u32| crate::private::snapshot().iter().any(|p| p.pid == pid);
    assert!(alive(child), "the held program runs");
    let born = crate::private::created(child);
    holder.kill().unwrap();
    let _ = holder.wait();
    let t0 = std::time::Instant::now();
    while alive(child) && t0.elapsed() < std::time::Duration::from_secs(3) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let left = alive(child);
    if left {
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
        };
        // SAFETY: a handle to end the program this test started, if it is still that one
        unsafe {
            if let Ok(h) = OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                child,
            ) {
                if crate::private::created_of(h) == born {
                    let _ = TerminateProcess(h, 1);
                }
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
    assert!(!left, "pid {child} outlived the server that held it");
}

/// A list that builds only the rows it shows (Windows' Open dialog over a folder of 120 files:
/// Explorer's items view, about 25 rows built): ui_tree says how many it holds, find_elements
/// and act by name reach a row scrolled out of view (as built: "nothing matches"), and a ref
/// to a row that went out of the list again as it scrolled is found again by act (as built:
/// "that element is gone").
#[test]
fn a_row_scrolled_out_of_a_virtualized_list_is_found_and_acted_on() {
    if !live_desktop("a_row_scrolled_out_of_a_virtualized_list") {
        return;
    }
    let _one = serial();
    crate::util::process_setup();
    const D: &str = "clippy-virtual-list";
    let dir = std::env::temp_dir().join(format!("clippy-virtual-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..120 {
        std::fs::write(dir.join(format!("file-{i:04}.txt")), b"x").unwrap();
    }
    let owner = Owner::now();
    let dlg = crate::testkit::FileDialog::open(D, &dir, "clippy virtual list");
    let win = crate::util::hwnd_hex(dlg.main);
    let mut ctx = Ctx::new(false);
    let mut call = |tool: &str, mut args: Value| {
        args["desktop"] = json!(D);
        let r = tools::call(&mut ctx, tool, args.clone());
        let t = text_of(&r);
        assert!(!r.error, "{tool} {args}: {t}");
        t
    };
    // the folder is listed a moment after the dialog shows
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let tree = loop {
        let t = call("ui_tree", json!({"window": win, "max_nodes": 60}));
        if t.contains(" of 120 shown: find_elements name=... finds the rest)")
            || std::time::Instant::now() > until
        {
            break t;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(
        tree.contains(" of 120 shown: find_elements name=... finds the rest)"),
        "{tree}"
    );
    assert!(!tree.contains("file-0100"), "{tree}");

    let found = call("find_elements", json!({"window": win, "name": "file-0100"}));
    // (a PC that hides file extensions lists the row as "file-0100")
    let ext = if found.contains("file-0100.txt") {
        ".txt"
    } else {
        ""
    };
    let (row100, row3) = (format!("file-0100{ext}"), format!("file-0003{ext}"));
    assert!(found.contains(&format!("ListItem \"{row100}\"")), "{found}");
    assert!(found.contains("scrolled into view"), "{found}");
    let far = ref_on(&found, &row100);

    // act by name, the row out of view
    let said = call(
        "act",
        json!({"window": win, "name": row3, "action": "select"}),
    );
    assert!(said.contains("selected"), "{said}");
    // the list scrolled back to the top: the first row's element went with it, and its ref
    // still works
    let said = call("act", json!({"ref": far, "action": "scroll_into_view"}));
    assert!(said.contains("scrolled into view"), "{said}");
    drop(dlg);
    owner.untouched("a virtualized list read and driven on a desktop of its own");
    let _ = std::fs::remove_dir_all(&dir);
}
