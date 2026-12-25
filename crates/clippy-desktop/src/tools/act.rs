//! `act`, `window`, `input` and `clipboard`, and the spend check before a press that spends.

use super::look::{resolve, window_arg};
use super::*;
use crate::private;
use crate::uia;
use crate::win::{self, Win};
use std::time::Duration;
use windows::Win32::Foundation::HWND;

/// The element an act/input call names: by ref, or found in a window by name/type/id.
fn element(
    ctx: &mut Ctx,
    a: &Value,
) -> Result<
    (
        isize,
        windows::Win32::UI::Accessibility::IUIAutomationElement,
    ),
    String,
> {
    let p = private::scan();
    if let Some(r) = arg_str(a, "ref") {
        let e = ctx.refs.get(r).cloned().ok_or_else(|| {
            format!("unknown ref {r} (refs come from ui_tree, find_elements or screenshot marks)")
        })?;
        let pid = win::pid_of(HWND(e.hwnd as *mut _));
        if p.has(pid) {
            return Err(p.refusal(pid));
        }
        let u = ctx.uia()?;
        return Ok((e.hwnd, u.resolve_item(&e)?));
    }
    let w = win::resolve(
        window_arg(a).ok_or("give ref, or window with name/type/automation_id")?,
        &p,
    )?;
    let ctype = match arg_str(a, "type") {
        Some(t) => Some(uia::type_id(t).ok_or_else(|| format!("unknown control type {t:?}"))?),
        None => None,
    };
    let (name, aid) = (arg_str(a, "name"), arg_str(a, "automation_id"));
    if name.is_none() && aid.is_none() && ctype.is_none() {
        return Err("give name, type or automation_id to pick the element".into());
    }
    let u = ctx.uia()?;
    let root = u.window(w.h())?;
    let mut found = u.find(&root, &p, name, ctype, aid, None, false, 1)?;
    if found.is_empty() {
        // a row a virtualized list holds no element for (scrolled out of view)
        found = u.find_virtual(&root, &p, name, ctype, aid, false, false, 1)?;
    }
    let n = found
        .into_iter()
        .next()
        .ok_or("no such element in that window")?;
    Ok((w.hwnd, n.el))
}

/// The longest an act waits for the app to answer it before its new state is read.
const STIR_MAX: Duration = Duration::from_millis(120);

thread_local! {
    static STIRRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

unsafe extern "system" fn on_stir(
    _h: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    _w: HWND,
    _obj: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    // a location change fires while anything moves; it says nothing about the act
    if event != windows::Win32::UI::WindowsAndMessaging::EVENT_OBJECT_LOCATIONCHANGE {
        STIRRED.with(|s| s.set(true));
    }
}

/// The acted app's first answer: a WinEvent hook on its process, set before the act, so the
/// state is read as soon as the app has done something (a state, value, name, focus or
/// window event) instead of after a fixed time. An out-of-context hook: it never delays the
/// owner's input.
struct Stir(windows::Win32::UI::Accessibility::HWINEVENTHOOK);

impl Stir {
    fn watch(hwnd: isize) -> Stir {
        use windows::Win32::UI::Accessibility::SetWinEventHook;
        use windows::Win32::UI::WindowsAndMessaging::{
            EVENT_MIN, EVENT_OBJECT_END, WINEVENT_OUTOFCONTEXT,
        };
        STIRRED.with(|s| s.set(false));
        let pid = win::pid_of(HWND(hwnd as *mut _));
        // SAFETY: a hook on this thread for one process, removed on drop; the callback only
        // sets a flag. pid 0 (unknown) would watch every process: then no hook.
        let h = if pid == 0 {
            Default::default()
        } else {
            unsafe {
                SetWinEventHook(
                    EVENT_MIN,
                    EVENT_OBJECT_END,
                    None,
                    Some(on_stir),
                    pid,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            }
        };
        Stir(h)
    }

    /// Wait for the app's first event after the act, up to `max` (at once when there is no
    /// hook). How long it waited.
    fn wait(&self, max: Duration) -> Duration {
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, MSG, MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, TranslateMessage,
        };
        let t0 = std::time::Instant::now();
        if self.0.is_invalid() {
            return Duration::ZERO;
        }
        loop {
            // SAFETY: the messages of this thread's queue (a WinEvent arrives as one)
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let left = max.saturating_sub(t0.elapsed());
            if STIRRED.with(|s| s.get()) || left.is_zero() {
                return t0.elapsed();
            }
            // SAFETY: waits on this thread's message queue only.
            unsafe {
                MsgWaitForMultipleObjectsEx(
                    None,
                    left.as_millis().max(1) as u32,
                    QS_ALLINPUT,
                    MSG_WAIT_FOR_MULTIPLE_OBJECTS_EX_FLAGS(0),
                );
            }
        }
    }
}

impl Drop for Stir {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the hook set in `watch`.
            unsafe {
                let _ = windows::Win32::UI::Accessibility::UnhookWinEvent(self.0);
            }
        }
    }
}

/// The window in front of the desktop an act ran on. `GetForegroundWindow` answers for the
/// input desktop only (on a thread of any other desktop it is 0): on a hidden desktop the front
/// is the frontmost window an app shows there ([`win::front_here`]); for a ghost app, none (its
/// windows are never in front).
fn front_of(wins: &[Win]) -> Option<Win> {
    if crate::desktop::ghost() {
        return None;
    }
    if crate::desktop::on_hidden() {
        return win::front_here(wins);
    }
    let fg = win::root_of(HWND(win::foreground() as *mut _)).0 as isize;
    wins.iter().find(|w| fg != 0 && w.hwnd == fg).cloned()
}

fn after(
    ctx: &mut Ctx,
    hwnd: isize,
    el: &windows::Win32::UI::Accessibility::IUIAutomationElement,
    stir: &Stir,
) -> String {
    stir.wait(STIR_MAX);
    let p = private::scan();
    let mut s = String::new();
    if let Ok(u) = ctx.uia()
        && let Ok(n) = u.current(el)
    {
        s.push_str(&format!("\nnow: {}", n.line()));
    }
    if let Some(w) = front_of(&win::list(true, &p))
        && w.hwnd != hwnd
    {
        s.push_str(&format!("\nin front: {}", w.line()));
    }
    s
}

pub fn act(ctx: &mut Ctx, a: &Value) -> R {
    let action = arg_str(a, "action")
        .ok_or("give action")?
        .to_ascii_lowercase();
    let (hwnd, el) = element(ctx, a)?;
    if matches!(
        action.as_str(),
        "set_value" | "set" | "fill" | "type" | "keys"
    ) && is_address_bar(&el)
    {
        return Err(ADDRESS_BAR.into());
    }
    // a browser's file picker: a file goes up through web action=upload's question only
    if in_file_picker(HWND(hwnd as *mut _)) {
        let allowed = match action.as_str() {
            "keys" => {
                key_list(a).is_some_and(|l| l.iter().all(|k| crate::gate::picker_key_allows(k)))
            }
            "type" => false,
            _ => {
                let n = ctx.uia()?.current(&el)?;
                crate::gate::picker_allows(&action, &n.name, uia::type_name(n.ctype))
            }
        };
        if !allowed {
            return Err(crate::gate::PICKER.into());
        }
    }
    if let Some(why) = press_refusal(ctx, HWND(hwnd as *mut _), &el, &action)? {
        return Err(why.into());
    }
    if matches!(action.as_str(), "type" | "keys") {
        return act_keys(ctx, a, &action, hwnd, &el);
    }
    // a page's rich editor hears no value set: it is typed into, as a person would
    if matches!(action.as_str(), "set_value" | "set" | "fill") {
        let top = win::root_of(HWND(hwnd as *mut _));
        if typed_box(ctx, top, &el)? {
            let v = a
                .get("value")
                .and_then(Value::as_str)
                .ok_or("set_value: give value")?;
            let done = type_into(ctx, top, &el, v, true)?;
            let stir = Stir(Default::default());
            let tail = after(ctx, hwnd, &el, &stir);
            return Ok(Res::text(format!("{done}{tail}")));
        }
    }
    // a press that spends the owner's money takes their yes first (gate.rs), in any window
    if crate::gate::presses(&action) {
        let n = ctx.uia()?.current(&el)?;
        ask_if_spends(
            ctx,
            win::root_of(HWND(hwnd as *mut _)),
            Some(&el),
            &n.name,
            n.ctype,
        )?;
    }
    if matches!(action.as_str(), "right_click" | "double_click" | "hover") {
        let u = ctx.uia()?;
        let n = u.current(&el)?;
        if n.rect.empty() {
            return Err("it has no place on screen to point at".into());
        }
        let (x, y) = n.rect.center();
        let kind = match action.as_str() {
            "right_click" => "right_click",
            "double_click" => "double_click",
            _ => "move",
        };
        let mut args = a.clone();
        args["action"] = json!(kind);
        args["x"] = json!(x);
        args["y"] = json!(y);
        if let Some(o) = args.as_object_mut() {
            o.remove("ref");
            o.remove("window");
        }
        // the element was checked above: the click at its middle is not asked about again
        return input_checked(ctx, &args, true);
    }
    if action == "focus"
        && !crate::desktop::on_hidden()
        && !crate::desktop::ghost()
        && lent_window(HWND(hwnd as *mut _))
    {
        let top = win::root_of(HWND(hwnd as *mut _));
        focus_for_real_keys(top, None)?;
        let u = ctx.uia()?;
        let root = u.window(top)?;
        if !u.take_focus_quietly(&el, &root) {
            return Err(NO_FOCUS.into());
        }
        return Ok(Res::text("focused"));
    }
    let reads = matches!(action.as_str(), "read" | "get_text" | "text");
    let stir = if reads {
        Stir(Default::default())
    } else {
        Stir::watch(hwnd)
    };
    let u = ctx.uia()?;
    let done = u.act(&el, &action, a)?;
    if reads {
        return Ok(Res::text(done));
    }
    let tail = after(ctx, hwnd, &el, &stir);
    Ok(Res::text(format!("{done}{tail}")))
}

/// The keys `keys=` names: one, or a list.
fn key_list(a: &Value) -> Option<Vec<String>> {
    match a.get("keys")? {
        Value::String(s) => Some(vec![s.clone()]),
        Value::Array(v) => Some(
            v.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect(),
        ),
        _ => None,
    }
}

/// Whether window `top` is a browser's "open file" picker (gate.rs `browser_file_picker`): any
/// browser's, clippy's or the owner's, lent or not.
pub(crate) fn file_picker(top: HWND) -> bool {
    if win::class_of(top) != "#32770" {
        return false;
    }
    let exe_of = |pid: u32| {
        crate::private::image_path(pid)
            .and_then(|p| p.rsplit(['\\', '/']).next().map(str::to_string))
    };
    let exe = exe_of(win::pid_of(top));
    // a process that can't be read: the browser whose window owns the dialog says
    let owner_exe = if exe.is_none() {
        use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow};
        // SAFETY: a pure query.
        unsafe { GetWindow(top, GW_OWNER) }
            .ok()
            .and_then(|o| exe_of(win::pid_of(o)))
    } else {
        None
    };
    crate::gate::browser_file_picker(
        "#32770",
        exe.as_deref(),
        owner_exe.as_deref(),
        crate::hinput::dialog_box(top, 1001).is_some(),
    )
}

/// The top-level window that holds `h`: its own (a dialog's, not its owner's: the picker is
/// owned by the browser's window).
fn own_top(h: HWND) -> HWND {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
    // SAFETY: a pure query.
    let r = unsafe { GetAncestor(h, GA_ROOT) };
    if r.0.is_null() { h } else { r }
}

/// The window under screen point x,y.
fn window_from_point(x: i32, y: i32) -> HWND {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::WindowFromPoint;
    // SAFETY: a pure query.
    unsafe { WindowFromPoint(POINT { x, y }) }
}

/// Whether `h` is in a browser's file picker.
pub(crate) fn in_file_picker(h: HWND) -> bool {
    file_picker(own_top(h))
}

/// Whether the window at screen point x,y is in a browser's file picker.
fn file_picker_at(x: i32, y: i32) -> bool {
    in_file_picker(window_from_point(x, y))
}

/// Whether `h` is in a window of the owner's own browser, lent (grant.rs).
pub(crate) fn lent_window(h: HWND) -> bool {
    let pid = win::pid_of(own_top(h));
    pid != 0 && private::scan().granted.contains(&pid)
}

/// Whether `h` is in a browser's own developer tools window.
pub(crate) fn devtools_window(h: HWND) -> bool {
    let t = own_top(h);
    browser_window(t) && crate::gate::devtools_title(&win::text_of(t))
}

/// Whether `h` is in a browser's window.
fn in_browser(h: HWND) -> bool {
    browser_window(own_top(h))
}

/// The family of the browser whose window holds `h`: Firefox's by its window class, else
/// Chromium's.
pub(crate) fn family_of_window(h: HWND) -> private::Family {
    if win::class_of(own_top(h)) == "MozillaWindowClass" {
        private::Family::Gecko
    } else {
        private::Family::Chromium
    }
}

/// Whether keys meant for window `top` would land in a window `is` tells: `top` itself, the
/// window holding its keyboard focus, or (on the owner's screen, where real keys go to the
/// front window) the one in front.
fn keys_reach(top: HWND, is: &dyn Fn(HWND) -> bool) -> bool {
    is(top)
        || is(crate::hinput::key_target(top))
        || (!crate::desktop::on_hidden()
            && !crate::desktop::ghost()
            && is(HWND(win::foreground() as *mut _)))
}

/// Whether keys meant for window `top` would land in a browser's file picker.
fn keys_reach_picker(top: HWND) -> bool {
    keys_reach(top, &in_file_picker)
}

/// Why `list` may not be pressed toward window `top`, or None: a key that closes the owner's
/// lent browser or a tab of it; one that opens a browser's developer tools, or any key into
/// them; Paste into a browser while the clipboard holds a file or a picture; a name or Open
/// into a browser's file picker (gate.rs).
fn keys_refusal(ctx: &mut Ctx, top: HWND, list: &[String]) -> Option<&'static str> {
    if !list.iter().all(|k| crate::gate::picker_key_allows(k)) && keys_reach_picker(top) {
        return Some(crate::gate::PICKER);
    }
    // each browser family's own keys, by the window they would land in (the keys first: the
    // lent check takes a look at every process)
    let closes = |h: HWND| {
        list.iter()
            .any(|k| crate::gate::closes_browser_key(k, family_of_window(h)))
            && lent_window(h)
    };
    if keys_reach(top, &closes) {
        return Some(crate::grant::THEIRS);
    }
    let devtools = |h: HWND| {
        in_browser(h)
            && list
                .iter()
                .any(|k| crate::gate::opens_devtools_key(k, family_of_window(h)))
    };
    if keys_reach(top, &devtools) {
        return Some(crate::gate::DEVTOOLS);
    }
    if !list.is_empty() && typing_reaches_devtools(ctx, top) {
        return Some(crate::gate::DEVTOOLS);
    }
    let address_bar =
        |h: HWND| in_browser(h) && list.iter().any(|k| crate::gate::focuses_address_bar_key(k));
    if keys_reach(top, &address_bar) {
        return Some(ADDRESS_BAR);
    }
    if list.iter().any(|k| crate::gate::pastes_key(k))
        && keys_reach(top, &in_browser)
        && crate::clip::holds_file_or_picture()
    {
        return Some(crate::gate::PASTE);
    }
    None
}

/// Why an action on the element `el` of window `h` is refused, or None: anything in a
/// browser's developer tools, reading too; else (reading is never refused) a press of a menu
/// item that opens
/// them; in the owner's lent browser, closing a window and the Close controls of its frame (its
/// tabs, title bar, menu: not a page's own); a Paste menu item in a browser while the clipboard
/// holds a file or a picture.
fn press_refusal(
    ctx: &mut Ctx,
    h: HWND,
    el: &IUIAutomationElement,
    action: &str,
) -> Result<Option<&'static str>, String> {
    if !in_browser(h) {
        return Ok(None);
    }
    let lent = lent_window(h);
    let u = ctx.uia()?;
    // in the owner's browser a page that can't be told is not used (it may be their settings)
    let page = match u.page_of_checked(el) {
        uia::PageOf::Page(p) => Some(p),
        uia::PageOf::Frame => None,
        uia::PageOf::Unknown if lent => return Ok(Some(PAGE_UNKNOWN)),
        uia::PageOf::Unknown => None,
    };
    if devtools_window(h) || page.as_deref().is_some_and(crate::gate::devtools_url) {
        return Ok(Some(crate::gate::DEVTOOLS));
    }
    // the owner's browser's own pages (settings, saved passwords): not read, not used
    if lent && page.as_deref().is_some_and(crate::gate::browser_page) {
        return Ok(Some(crate::gate::BROWSER_PAGE));
    }
    if matches!(action, "read" | "get_text" | "text" | "get" | "value") {
        return Ok(None);
    }
    if lent && matches!(action, "close") {
        return Ok(Some(crate::grant::THEIRS));
    }
    // a right-click opens a menu; a middle-click on a tab (the frame, not the page) closes it
    match action {
        "right_click" => return Ok(None),
        "middle_click" if lent && page.is_none() => return Ok(Some(crate::grant::THEIRS)),
        "middle_click" => return Ok(None),
        _ => {}
    }
    if !crate::gate::presses(action) {
        return Ok(None);
    }
    let n = u.current(el)?;
    let kind = uia::type_name(n.ctype);
    if crate::gate::opens_devtools_item(&n.name, kind) {
        return Ok(Some(crate::gate::DEVTOOLS));
    }
    if lent && page.is_none() && crate::gate::closes_from_frame(&n.name, kind) {
        return Ok(Some(crate::grant::THEIRS));
    }
    // the frame's menu items that open the browser's own pages (its settings, passwords)
    if lent && page.is_none() && crate::gate::opens_browser_page_item(&n.name, kind) {
        return Ok(Some(crate::gate::BROWSER_PAGE));
    }
    if crate::gate::paste_item(&n.name, kind) && crate::clip::holds_file_or_picture() {
        return Ok(Some(crate::gate::PASTE));
    }
    Ok(None)
}

/// Whether keys or text for window `top` would land in a browser's developer tools: their own
/// window, or the focus inside a docked pane of them.
fn typing_reaches_devtools(ctx: &mut Ctx, top: HWND) -> bool {
    if keys_reach(top, &devtools_window) {
        return true;
    }
    if !keys_reach(top, &in_browser) {
        return false;
    }
    let Ok(u) = ctx.uia() else {
        return false;
    };
    // in the owner's browser a page that can't be told counts as the tools' (nothing is typed)
    match u.focused().map(|f| u.page_of_checked(&f.el)) {
        Some(uia::PageOf::Page(url)) => crate::gate::devtools_url(&url),
        Some(uia::PageOf::Unknown) => keys_reach(top, &lent_window),
        Some(uia::PageOf::Frame) | None => false,
    }
}

/// What a press or typing in the owner's browser answers when the page its element is in
/// can't be told.
pub(crate) const PAGE_UNKNOWN: &str = "the browser didn't say which page that element is in, so nothing was done there (it may be one of its own pages). Read the page again (web action=read) and try again";

/// What clippy says when text would have to be typed into a window that is not in front on the
/// owner's own screen (it never takes their foreground, keyboard or pointer for it).
pub(crate) const TYPING_IN_FRONT: &str = "typing into that box needs the window in front, and clippy never takes the owner's keyboard for it. Do this part in clippy's own browser instead, where no window has to be in front: web action=open url=<the page> (not signed in there yet: web action=owner url=<the page>, once). Or ask the owner to click the window";

/// Whether `value` goes into the page element `el` of window `top` by typing ([`type_into`])
/// rather than by setting its value: a rich editor of a browser's page (uia.rs `types_into`).
/// Never for a ghost app.
pub(crate) fn typed_box(
    ctx: &mut Ctx,
    top: HWND,
    el: &IUIAutomationElement,
) -> Result<bool, String> {
    if crate::desktop::ghost() || !browser_window(top) {
        return Ok(false);
    }
    Ok(uia::types_into(&ctx.uia()?.editor_facts(el)?))
}

/// Put `value` in a page's rich editor `el` (window `top`) as a person types it: the element is
/// given the focus inside its window, what it holds is selected (`replace`) or the caret put at
/// its end, and each character is sent to the window in turn, a line break as Shift+Enter
/// (hinput.rs). An empty `value` with `replace` clears it. Then what the box holds is compared
/// with what was asked (spaces and line breaks aside). On the owner's own screen only when the
/// window is in front, and with no line break ([`TYPING_IN_FRONT`]).
pub(crate) fn type_into(
    ctx: &mut Ctx,
    top: HWND,
    el: &IUIAutomationElement,
    value: &str,
    replace: bool,
) -> Result<String, String> {
    use crate::hinput;
    let away = crate::desktop::on_hidden();
    if !away && win::foreground() != top.0 as isize {
        return Err(TYPING_IN_FRONT.into());
    }
    if !away && value.contains('\n') {
        return Err("a line break in a box of the owner's own browser would take their keyboard (Shift+Enter): write it on one line, or leave it for the owner".into());
    }
    let u = ctx.uia()?;
    let root = u.window(top)?;
    let before = u.current(el)?.value.unwrap_or_default();
    let focused = if away {
        u.take_focus(el, &root)
    } else {
        u.take_focus_quietly(el, &root)
    };
    if !focused {
        return Err(NO_FOCUS.into());
    }
    u.select_text(el, replace)?;
    let h = hinput::key_target(top);
    let t0 = std::time::Instant::now();
    let had = !before.trim().is_empty();
    if replace && value.is_empty() && had {
        // VK_DELETE: what is selected goes
        hinput::send_key(h, 0x2E)?;
    }
    if away {
        hinput::send_text(h, value)?;
    } else {
        // the owner's screen: they may take the keyboard back at any moment. Before each piece
        // the window is still in front and the focus still in the box, else typing stops there
        let chars: Vec<char> = value.chars().collect();
        let mut sent = 0;
        for piece in chars.chunks(32) {
            let still = win::foreground() == top.0 as isize && ctx.uia()?.holds_focus(el);
            if !still {
                return Err(format!(
                    "typed {sent} of {} characters, then stopped: the owner took the keyboard (that window is no longer in front, or its box lost the focus). What is in the box is theirs now: tell them",
                    chars.len()
                ));
            }
            hinput::send_text(h, &piece.iter().collect::<String>())?;
            sent += piece.len();
        }
    }
    let want = if replace {
        value.to_string()
    } else {
        format!("{before}{value}")
    };
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let wanted = norm(&want);
    // the page takes the characters in its own time: up to 1 s, and 2 ms more a character
    let until = t0 + Duration::from_millis(1000 + 2 * value.chars().count() as u64);
    let mut now = String::new();
    loop {
        if let Ok(n) = ctx.uia()?.current(el) {
            now = n.value.unwrap_or_default();
        }
        if norm(&now) == wanted || std::time::Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    // a box the page had only just made (or makes again as a form goes on) loses letters typed
    // meanwhile: once it is calm it is given the whole text again, twice at most. One that is
    // a plain box takes it whole; an editor is typed into again, a few letters at a time
    let mut tries = 0;
    while away && norm(&now) != wanted && tries < 2 {
        tries += 1;
        std::thread::sleep(Duration::from_millis(500));
        let u = ctx.uia()?;
        if let Ok(n) = u.current(el) {
            now = n.value.unwrap_or_default();
        }
        if norm(&now) == wanted {
            break;
        }
        let facts = u.editor_facts(el)?;
        if facts.kind == "Edit" && !facts.children {
            u.act(el, "set_value", &json!({"value": want}))?;
        } else {
            if !u.take_focus(el, &root) {
                break;
            }
            u.select_text(el, true)?;
            for piece in want.chars().collect::<Vec<_>>().chunks(12) {
                hinput::send_text(h, &piece.iter().collect::<String>())?;
                std::thread::sleep(Duration::from_millis(12));
            }
        }
        std::thread::sleep(Duration::from_millis(350));
        if let Ok(n) = ctx.uia()?.current(el) {
            now = n.value.unwrap_or_default();
        }
    }
    let n = value.chars().count();
    if norm(&now) == wanted {
        return Ok(if value.is_empty() && replace {
            "cleared it (typed, as a person does)".into()
        } else {
            format!("typed {n} characters")
        });
    }
    Ok(format!(
        "typed {n} characters, and the box holds {:?} instead (the page changed it, or it is still taking them: read it again)",
        crate::util::clip(&norm(&now), 200)
    ))
}

/// What `act type|keys` answers on a hidden desktop when the element would not take the focus.
const NO_FOCUS: &str = "it would not take the focus, so nothing was typed (the keys would have gone to whatever has it). Try act action=set_value on it, or input action=click on it and then input action=type";

/// `act action=type|keys ref=...`: the element is given the focus, then the text or keys go
/// to it. On a hidden desktop they are posted to its window (no pointer or keyboard is used);
/// on the owner's desktop the window comes to the front and real input types them. Checked as
/// `input` is: each Enter / Space / newline on its own.
fn act_keys(
    ctx: &mut Ctx,
    a: &Value,
    action: &str,
    hwnd: isize,
    el: &windows::Win32::UI::Accessibility::IUIAutomationElement,
) -> R {
    let top = win::root_of(HWND(hwnd as *mut _));
    let mut args = json!({ "action": action });
    let list: Vec<String> = match action {
        "type" => {
            let t = a.get("text").and_then(Value::as_str).ok_or("give text")?;
            args["text"] = json!(t);
            Vec::new()
        }
        _ => {
            let k = a.get("keys").cloned().ok_or("give keys")?;
            args["keys"] = k.clone();
            match k {
                Value::String(s) => vec![s],
                Value::Array(v) => v
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                _ => return Err("give keys".into()),
            }
        }
    };
    if crate::desktop::on_hidden() || crate::desktop::ghost() {
        use crate::hinput;
        // the focus where a page keeps its own (a browser's element); a classic control on a
        // desktop nobody looks at takes no focus, and its own window gets the keys anyway.
        // Keys posted to the window go wherever its focus is: only once it is seen on the
        // element (as built a refused focus was ignored, and the text went to what had it: the
        // address bar, a page's button)
        let own = native_window(el);
        if own.is_none() {
            let u = ctx.uia()?;
            let root = u.window(top)?;
            if !u.take_focus(el, &root) {
                return Err(NO_FOCUS.into());
            }
            // a page's box takes its focus with the caret at the start of its text: typed text
            // goes on at the end of what is there
            if action == "type" && browser_window(top) && u.current(el)?.has_text {
                let _ = u.select_text(el, false);
            }
        }
        let h = match own {
            Some(h) => h,
            None => hinput::key_target(top),
        };
        // keys posted to the element's own window press the element, wherever the focus is
        let fixed = match own {
            Some(_) => Some(ctx.uia()?.current(el)?),
            None => None,
        };
        let done = match action {
            "type" => {
                let t = a.get("text").and_then(Value::as_str).unwrap_or("");
                type_checked(ctx, top, t, fixed.as_ref(), &mut |piece| {
                    hinput::type_text(h, piece)
                })?;
                format!("typed {} characters", t.chars().count())
            }
            _ => {
                keys_checked(ctx, top, &list, fixed.as_ref(), false, &mut |k| {
                    hinput::press_combo(h, k)?;
                    std::thread::sleep(Duration::from_millis(30));
                    Ok(())
                })?;
                format!("pressed {}", list.join(", "))
            }
        };
        // the keys were posted: the app's first event after them says it has taken them
        let stir = Stir::watch(hwnd);
        let tail = after(ctx, hwnd, el, &stir);
        return Ok(Res::text(format!(
            "{done} (posted to {}){tail}",
            hwnd_hex(h.0 as isize)
        )));
    }
    let lent = focus_for_real_keys(top, None)?;
    if lent {
        let u = ctx.uia()?;
        let root = u.window(top)?;
        if !u.take_focus_quietly(el, &root) {
            return Err(NO_FOCUS.into());
        }
    } else {
        ctx.uia()?.act(el, "focus", a)?;
    }
    input(ctx, &args)
}

/// Decide whether real-desktop keyboard input on `top` may call `win::focus`: a lent browser is
/// never brought forward (`Err(THEIRS)` when not already in front, `Ok(false)` when already in
/// front); non-lent windows return `Ok(true)`.
fn real_keys_focus_plan(lent: bool, already_front: bool) -> Result<bool, &'static str> {
    if lent {
        if !already_front {
            return Err(crate::grant::THEIRS);
        }
        Ok(false)
    } else {
        Ok(true)
    }
}

/// Ensure `top` may take real-desktop keys without ever bringing a lent browser forward. Returns
/// `Ok(true)` when `top` is a lent browser (already in front, so callers must also avoid
/// `SetFocus`), `Ok(false)` otherwise.
fn focus_for_real_keys(top: HWND, label: Option<&str>) -> Result<bool, String> {
    let lent = lent_window(top);
    let front = win::root_of(HWND(win::foreground() as *mut _)) == top;
    let should_focus = real_keys_focus_plan(lent, front).map_err(str::to_string)?;
    if should_focus && !win::focus(top) {
        return Err(match label {
            Some(l) => format!("couldn't bring {l} to the front"),
            None => "couldn't bring its window to the front".into(),
        });
    }
    Ok(lent)
}

/// An element's own window (a classic control has one), None for one drawn inside another's.
fn native_window(el: &windows::Win32::UI::Accessibility::IUIAutomationElement) -> Option<HWND> {
    // SAFETY: one current property read of a live element.
    let h = unsafe { el.CurrentNativeWindowHandle() }.ok()?;
    (!h.0.is_null()).then_some(h)
}

pub fn window(ctx: &mut Ctx, a: &Value) -> R {
    // the owner's own browser, lent by their yes (grant.rs): the one action on a private window
    if arg_str(a, "action") == Some("ask_owner") {
        return crate::grant::ask_owner(ctx, a);
    }
    let (w, _) = resolve(a, "window")?;
    let action = arg_str(a, "action").ok_or("give action")?;
    // the owner's lent browser stays theirs: closed or moved never. Shown, with the keyboard
    // left where it is, it may be: a page in a minimized window draws nothing new (a form a
    // press opens never comes)
    if lent_window(w.h()) {
        if !matches!(action, "restore" | "focus" | "activate") {
            return Err(crate::grant::THEIRS.into());
        }
        return Ok(Res::text(format!(
            "{}: {}",
            w.line(),
            win::show_quietly(w.h())
        )));
    }
    let done = win::act(w.h(), action, a)?;
    Ok(Res::text(format!("{}: {done}", w.line())))
}

use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
    UIA_ComboBoxControlTypeId, UIA_CustomControlTypeId, UIA_DocumentControlTypeId,
    UIA_EditControlTypeId, UIA_GroupControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_ImageControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
    UIA_RadioButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_TextControlTypeId,
};

/// Whether a control of this type is pressed when clicked (what a page's no-name or
/// whole-paragraph "button" is): not a text box, a page, a list or a bar.
fn pressable(ctype: i32) -> bool {
    [
        UIA_ButtonControlTypeId,
        UIA_HyperlinkControlTypeId,
        UIA_MenuItemControlTypeId,
        UIA_SplitButtonControlTypeId,
        UIA_CheckBoxControlTypeId,
        UIA_RadioButtonControlTypeId,
        UIA_ListItemControlTypeId,
        UIA_ImageControlTypeId,
        UIA_CustomControlTypeId,
        UIA_GroupControlTypeId,
        UIA_TextControlTypeId,
    ]
    .iter()
    .any(|t| t.0 == ctype)
}

/// Whether a control of this type takes typed text (Enter there may send its form).
fn text_box(ctype: i32) -> bool {
    ctype == UIA_EditControlTypeId.0
        || ctype == UIA_ComboBoxControlTypeId.0
        || ctype == UIA_DocumentControlTypeId.0
}

/// Whether a window is a browser's (Chromium's, Firefox's): there a page has a focus of its own.
fn browser_window(top: HWND) -> bool {
    win::is_chromium(top) || win::class_of(top) == "MozillaWindowClass"
}

/// Whether a window shows web content or a store, where a press of "Continue" or "OK" may
/// spend at a checkout: a browser's page (an app built on one too) or a Store app's frame.
fn web_or_store(top: HWND) -> bool {
    browser_window(top)
        || matches!(
            win::class_of(top).as_str(),
            "ApplicationFrameWindow" | "Windows.UI.Core.CoreWindow"
        )
}

/// What clippy says of a browser's address bar it is asked to type into.
pub(crate) const ADDRESS_BAR: &str = "that is the browser's address bar: clippy doesn't type into it (an address typed there - javascript: among them - runs in the page, signed in). Go to a page with web action=open url=<address>, which checks the address first";

/// Pure classifier for [`is_address_bar`]: Chromium's omnibox and its suggestion popup views
/// (`OmniboxViewViews`, `OmniboxResultView`, `OmniboxPopupViewViews`, etc.), or Firefox's URL bar
/// and its result rows.
pub(crate) fn is_address_bar_id(class: &str, aid: &str) -> bool {
    class == "LocationBarView"
        || class.starts_with("Omnibox")
        || matches!(aid, "urlbar-input" | "urlbar" | "urlbar-results")
        || aid.starts_with("urlbarView-")
}

/// Whether an element is a browser's address bar or omnibox popup item: Chromium's omnibox views
/// (their class names are language-independent) or Firefox's URL bar.
pub(crate) fn is_address_bar(el: &IUIAutomationElement) -> bool {
    // SAFETY: two current property reads of a live element.
    let (class, aid) = unsafe {
        (
            el.CurrentClassName()
                .map(|s| s.to_string())
                .unwrap_or_default(),
            el.CurrentAutomationId()
                .map(|s| s.to_string())
                .unwrap_or_default(),
        )
    };
    is_address_bar_id(&class, &aid)
}

/// The page's address in a browser window: the value of its page's Document, which the
/// browser writes as it loads the page (the address bar's text is only what was typed there
/// last, and an agent can set it to any site's name without going there). "" when there is
/// none.
fn address_of(ctx: &mut Ctx, top: HWND) -> String {
    if !browser_window(top) {
        return String::new();
    }
    let Ok(u) = ctx.uia() else {
        return String::new();
    };
    let Ok(w) = u.window(top) else {
        return String::new();
    };
    // the page `web read` reads: Firefox's own interface is a Document too, and one of its own
    // pages (about:logins) is that page as much as a web page is
    u.shown_page_address(&w, top).unwrap_or_default()
}

fn firefox(top: HWND) -> bool {
    win::class_of(top) == "MozillaWindowClass"
}

/// The site line of the owner's question: the page's host, or the browser's name when the page's
/// address can't be read.
fn site(top: HWND, url: &str) -> Option<String> {
    crate::gate::site_line(url, firefox(top).then_some("Firefox"))
}

/// The form, search box or dialog an element is in (its nearest ancestor with that ARIA role:
/// `true`), else the page it is in (`false`).
fn form_of(u: &uia::Uia, el: &IUIAutomationElement) -> Option<(IUIAutomationElement, bool)> {
    use windows::Win32::UI::Accessibility::{UIA_AriaRolePropertyId, UIA_ControlTypePropertyId};
    // SAFETY: UIA calls on live elements, bounded by the timeouts the Uia set.
    unsafe {
        let walker = u.a.ControlViewWalker().ok()?;
        let mut at = el.clone();
        for _ in 0..40 {
            let up = walker.GetParentElement(&at).ok()?;
            let role = up
                .GetCurrentPropertyValue(UIA_AriaRolePropertyId)
                .ok()
                .map(|v| v.to_string().to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(role.as_str(), "form" | "search" | "dialog" | "alertdialog") {
                return Some((up, true));
            }
            let ctype = up
                .GetCurrentPropertyValue(UIA_ControlTypePropertyId)
                .ok()
                .and_then(|v| i32::try_from(&v).ok())
                .unwrap_or(0);
            if ctype == UIA_DocumentControlTypeId.0 {
                return Some((up, false));
            }
            at = up;
        }
        None
    }
}

/// The words under an element (names and values), as far as 2000 elements go: where an
/// amount of money would show.
fn text_under(u: &uia::Uia, el: &IUIAutomationElement) -> String {
    use windows::Win32::UI::Accessibility::{TreeScope_Descendants, UIA_NamePropertyId};
    let mut out = String::new();
    // SAFETY: UIA calls on a live element, bounded by the timeouts the Uia set.
    unsafe {
        let Ok(c) = u.a.CreateTrueCondition() else {
            return out;
        };
        let Ok(all) = el.FindAll(TreeScope_Descendants, &c) else {
            return out;
        };
        for i in 0..all.Length().unwrap_or(0).min(2000) {
            if let Ok(e) = all.GetElement(i)
                && let Ok(v) = e.GetCurrentPropertyValue(UIA_NamePropertyId)
            {
                out.push_str(&v.to_string());
                out.push('\n');
            }
            if out.len() > 200_000 {
                break;
            }
        }
    }
    out
}

/// Ask the owner before a press of the control named `name` (of type `ctype`, element `el`
/// when known) in window `top`, when it spends: a name that spends anywhere, or an ambiguous
/// one / none / a paragraph on a checkout page with an amount in its form (gate.rs). Ok when
/// it doesn't spend or they said yes.
fn ask_if_spends(
    ctx: &mut Ctx,
    top: HWND,
    el: Option<&IUIAutomationElement>,
    name: &str,
    ctype: i32,
) -> Result<(), String> {
    let title = win::text_of(top);
    // the name a page gives a button (its aria-label) and the words it shows can differ: a
    // button labelled "Show details" that shows "Place your order" is checked by both
    let visible = match el {
        Some(e) if shows_text(ctype) => visible_text(ctx.uia()?, e),
        _ => String::new(),
    };
    let spending = if crate::gate::spends(name) {
        Some(name.to_string())
    } else if crate::gate::spends(&visible) {
        Some(visible.clone())
    } else {
        None
    };
    if let Some(shown) = spending {
        let url = address_of(ctx, top);
        let shown = crate::gate::as_shown(&shown);
        return crate::gate::owner_yes(&shown, &title, site(top, &url).as_deref());
    }
    // a press that publishes or sends as the owner (a post, a mail): their yes too
    if browser_window(top)
        && (crate::gate::publish_word(name) || crate::gate::publish_word(&visible))
    {
        let url = address_of(ctx, top);
        let host = crate::gate::host_of(&url);
        let kind = uia::type_name(ctype);
        let posting = [name, visible.as_str()]
            .into_iter()
            .find(|n| crate::gate::publishes(n, kind, host.as_deref(), true));
        if let Some(b) = posting {
            let (out, mail) = outgoing_near(ctx, top, el);
            return crate::gate::owner_posts(
                &crate::gate::as_shown(b),
                &title,
                host.as_deref(),
                &out,
                &mail,
            );
        }
    }
    // "Continue", "OK", no name: a spend only in a page or a store, at its checkout
    if !web_or_store(top) {
        return Ok(());
    }
    let words = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let unclear = crate::gate::ambiguous(name)
        || ((words.is_empty() || words.len() > 80) && pressable(ctype));
    if !unclear {
        return Ok(());
    }
    let url = address_of(ctx, top);
    if !crate::gate::checkout_context(&title, &url) {
        return Ok(());
    }
    let u = ctx.uia()?;
    let root = match el.and_then(|e| form_of(u, e)) {
        Some((f, _)) => f,
        None => u.window(top)?,
    };
    let text = text_under(u, &root);
    if crate::gate::spends_here(name, &title, &url, &text) {
        let shown = if words.is_empty() {
            "an unnamed button".to_string()
        } else {
            crate::util::clip(&words, 80)
        };
        return crate::gate::owner_yes(&shown, &title, site(top, &url).as_deref());
    }
    Ok(())
}

/// Ask the owner when one of `names` (a page's or a form's buttons and links, as Enter in a box
/// or with no focus may press them) publishes on the browser page of window `top`; `outgoing` is
/// what goes out (the box's own text). Ok(true) when asked and they said yes, Ok(false) when
/// none of them publishes.
fn ask_if_names_post(
    ctx: &mut Ctx,
    top: HWND,
    names: &[String],
    focus: Option<&IUIAutomationElement>,
) -> Result<bool, String> {
    if !browser_window(top) || !names.iter().any(|b| crate::gate::publish_word(b)) {
        return Ok(false);
    }
    let url = address_of(ctx, top);
    let host = crate::gate::host_of(&url);
    let Some(b) = names
        .iter()
        .find(|b| crate::gate::publishes(b, "Button", host.as_deref(), true))
    else {
        return Ok(false);
    };
    let (out, mail) = outgoing_near(ctx, top, focus);
    crate::gate::owner_posts(
        &crate::gate::as_shown(b),
        &win::text_of(top),
        host.as_deref(),
        &out,
        &mail,
    )?;
    Ok(true)
}

/// What a press of the control `el` would send, as the page holds it, and a mail's To and
/// Subject lines (gate.rs `post_question`). Read from the page: never words an agent passed.
/// With a pressed control: the filled box nearest it in its form or dialog (else its page),
/// a rich editor there before a one-line box (a mail's body before its To or Subject). With
/// none (an access key, Enter with no focus): the page's one filled rich editor, else its
/// filled box with the longest text. "" when none is filled.
fn outgoing_near(
    ctx: &mut Ctx,
    top: HWND,
    el: Option<&IUIAutomationElement>,
) -> (String, Vec<String>) {
    let Ok(u) = ctx.uia() else {
        return (String::new(), Vec::new());
    };
    let at = el.and_then(|e| u.current(e).ok()).map(|n| n.rect);
    let form = el.and_then(|e| form_of(u, e));
    let scope = match &form {
        Some((f, _)) => f.clone(),
        None => match u.window(top) {
            Ok(w) => w,
            Err(_) => return (String::new(), Vec::new()),
        },
    };
    let all = u
        .find(
            &scope,
            &private::Private::default(),
            None,
            None,
            None,
            None,
            false,
            600,
        )
        .unwrap_or_default();
    let editable =
        |b: &uia::Node| !b.password && !b.readonly && b.can_value && !is_address_bar(&b.el);
    let filled: Vec<(uia::Node, bool)> = all
        .iter()
        .filter(|b| editable(b) && b.value.as_deref().is_some_and(|v| !v.trim().is_empty()))
        .filter_map(|b| {
            let rich = u.editor_facts(&b.el).is_ok_and(|f| uia::types_into(&f))
                && b.ctype != UIA_EditControlTypeId.0
                || (b.ctype == UIA_EditControlTypeId.0
                    && u.editor_facts(&b.el).is_ok_and(|f| f.multiline));
            let plain =
                b.ctype == UIA_EditControlTypeId.0 || b.ctype == UIA_ComboBoxControlTypeId.0;
            (rich || plain).then(|| (b.clone(), rich))
        })
        .collect();
    let len = |b: &uia::Node| b.value.as_deref().map_or(0, |v| v.chars().count());
    let distance = |b: &uia::Node| match at {
        Some(r) if !r.empty() && !b.rect.empty() => {
            let (ax, ay) = r.center();
            let (bx, by) = b.rect.center();
            i64::from(ax - bx).pow(2) + i64::from(ay - by).pow(2)
        }
        _ => 0,
    };
    let rich: Vec<&uia::Node> = filled.iter().filter(|(_, r)| *r).map(|(b, _)| b).collect();
    let chosen = if el.is_some() {
        if rich.is_empty() {
            filled.iter().map(|(b, _)| b).min_by_key(|b| distance(b))
        } else {
            rich.iter().copied().min_by_key(|b| distance(b))
        }
    } else if rich.len() == 1 {
        rich.first().copied()
    } else {
        filled.iter().map(|(b, _)| b).max_by_key(|b| len(b))
    };
    let text = chosen.and_then(|b| b.value.clone()).unwrap_or_default();
    // a mail: its To and Subject, as its own form or dialog holds them
    let mut mail = Vec::new();
    if form.is_some() {
        for field in ["To", "Subject"] {
            if let Some(v) = all
                .iter()
                .filter(|b| editable(b) || b.ctype == UIA_ComboBoxControlTypeId.0)
                .find(|b| crate::gate::mail_field(&b.name) == Some(field))
                .and_then(|b| b.value.clone())
                .filter(|v| !v.trim().is_empty())
            {
                mail.push(format!("{field}: {}", crate::util::clip(v.trim(), 80)));
            }
        }
    }
    (text, mail)
}

/// Whether a control of this type shows words of its own inside it (a button's text).
fn shows_text(ctype: i32) -> bool {
    [
        UIA_ButtonControlTypeId,
        UIA_HyperlinkControlTypeId,
        UIA_MenuItemControlTypeId,
        UIA_SplitButtonControlTypeId,
        UIA_ListItemControlTypeId,
        UIA_CustomControlTypeId,
    ]
    .iter()
    .any(|t| t.0 == ctype)
}

/// The words a control shows: the names of the text inside it (a dozen at most), "" when
/// there are none or too many to be a button's.
fn visible_text(u: &uia::Uia, el: &IUIAutomationElement) -> String {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::{TreeScope_Descendants, UIA_ControlTypePropertyId};
    let mut out: Vec<String> = Vec::new();
    // SAFETY: UIA calls on a live element, bounded by the timeouts the Uia set.
    unsafe {
        let Ok(c) = u.a.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_TextControlTypeId.0),
        ) else {
            return String::new();
        };
        let Ok(all) = el.FindAll(TreeScope_Descendants, &c) else {
            return String::new();
        };
        let n = all.Length().unwrap_or(0);
        if n > 12 {
            return String::new();
        }
        for i in 0..n {
            if let Ok(e) = all.GetElement(i)
                && let Ok(name) = e.CurrentName()
            {
                let s = name.to_string();
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
            }
        }
    }
    if out.is_empty() {
        // a web page's button keeps its words to itself (Chromium shows none of a button's text
        // as elements): the page's own text where the button is
        out.extend(page_text_of(u, el));
    }
    let joined = out.join(" ");
    if joined.chars().count() > 200 {
        String::new()
    } else {
        joined
    }
}

/// The text a web page shows inside element `el` (its text content as drawn, whatever its
/// accessible name says), read through the page document's text pattern. None off a page.
fn page_text_of(u: &uia::Uia, el: &IUIAutomationElement) -> Option<String> {
    use windows::Win32::UI::Accessibility::{
        IUIAutomationTextPattern, UIA_DocumentControlTypeId, UIA_TextPatternId,
    };
    // SAFETY: UIA calls on live elements, bounded by the timeouts the Uia set.
    unsafe {
        let walker = u.a.ControlViewWalker().ok()?;
        let mut at = walker.GetParentElement(el).ok()?;
        for _ in 0..40 {
            if at.CurrentControlType().ok()? == UIA_DocumentControlTypeId {
                let tp: IUIAutomationTextPattern =
                    at.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
                let text = tp.RangeFromChild(el).ok()?.GetText(201).ok()?.to_string();
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                return (!text.is_empty()).then_some(text);
            }
            at = walker.GetParentElement(&at).ok()?;
        }
    }
    None
}

/// The elements of window `top`'s own tree at a screen point, smallest first (three at most):
/// what a click there presses in a ghost app's window, which is click-through (the system's
/// look at the point answers with the OWNER's window under it).
fn hit_in_window(u: &uia::Uia, top: HWND, x: i32, y: i32) -> Vec<uia::Node> {
    let Ok(root) = u.window(top) else {
        return Vec::new();
    };
    let p = private::Private::default();
    let mut hits: Vec<uia::Node> = u
        .find(&root, &p, None, None, None, None, false, usize::MAX)
        .unwrap_or_default()
        .into_iter()
        .filter(|n| !n.rect.empty() && n.rect.contains(x, y))
        .collect();
    hits.sort_by_key(|n| i64::from(n.rect.w()) * i64::from(n.rect.h()));
    hits.truncate(3);
    hits
}

/// A click at a point that lands on something that spends the owner's money (the element
/// there, or the button it is the label of): their yes first (gate.rs).
/// A drag from window `from` to window `to`: one that ends in a browser's page and starts in
/// another window (a file or a picture from a folder, an app, the desktop) is refused: a file
/// reaches a page through web action=upload only. A drag inside one window stays (a slider).
fn drag_refusal(from: HWND, to: HWND) -> Result<(), String> {
    if in_browser(to) && own_top(from) != own_top(to) {
        return Err(crate::gate::PASTE.into());
    }
    Ok(())
}

/// [`press_refusal`] for `action` at screen point x,y of a browser's window.
fn point_refusal(ctx: &mut Ctx, x: i32, y: i32, action: &str) -> Result<(), String> {
    let under = window_from_point(x, y);
    if crate::desktop::ghost() || !in_browser(under) || in_file_picker(under) {
        return Ok(());
    }
    if devtools_window(under) {
        return Err(crate::gate::DEVTOOLS.into());
    }
    let hit = ctx.uia()?.at_point(x, y).into_iter().next();
    if let Some(n) = hit
        && let Some(why) = press_refusal(ctx, under, &n.el, action)?
    {
        return Err(why.into());
    }
    Ok(())
}

fn spend_check_at(ctx: &mut Ctx, top: HWND, x: i32, y: i32) -> Result<(), String> {
    // a browser's window: what a press at the point may not do there (press_refusal)
    point_refusal(ctx, x, y, "click")?;
    // a browser's file picker: only its Cancel or Close is pressed at a point
    if file_picker_at(x, y) {
        let near = ctx.uia()?.at_point(x, y);
        let leaves = near
            .first()
            .is_some_and(|n| crate::gate::picker_allows("click", &n.name, uia::type_name(n.ctype)));
        return if leaves {
            Ok(())
        } else {
            Err(crate::gate::PICKER.into())
        };
    }
    let ghost = crate::desktop::ghost();
    let mut near: Vec<_> = if ghost {
        hit_in_window(ctx.uia()?, top, x, y)
    } else {
        ctx.uia()?.at_point(x, y).into_iter().take(3).collect()
    };
    // a browser hit-tests in its page's own process and answers a look at a point with the
    // page itself until that answer is in (a drag's far end came back as the page right after
    // its near end was looked at): asked again a few times (up to 320 ms) while it says the page
    let page = |n: &Vec<uia::Node>| {
        n.first()
            .is_some_and(|f| f.ctype == UIA_DocumentControlTypeId.0)
    };
    if !ghost && page(&near) && browser_window(top) {
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(80));
            near = ctx.uia()?.at_point(x, y).into_iter().take(3).collect();
            if !page(&near) {
                break;
            }
        }
        if page(&near) {
            // still the page: a button that spends whose place holds the point (or that has
            // no place to tell by) is what the click may press
            let u = ctx.uia()?;
            let w = u.window(top)?;
            let spend = u
                .find(
                    &w,
                    &private::Private::default(),
                    None,
                    None,
                    None,
                    None,
                    false,
                    usize::MAX,
                )
                .unwrap_or_default()
                .into_iter()
                .find(|b| {
                    pressable(b.ctype)
                        && b.ctype != UIA_TextControlTypeId.0
                        && (crate::gate::spends(&b.name) || crate::gate::publish_word(&b.name))
                        && (b.rect.empty() || b.rect.contains(x, y))
                });
            if let Some(b) = spend {
                return ask_if_spends(ctx, top, Some(&b.el), &b.name.clone(), b.ctype);
            }
            return Ok(());
        }
    }
    if let Some(n) = near.iter().find(|n| crate::gate::spends(&n.name)) {
        return ask_if_spends(ctx, top, Some(&n.el), &n.name.clone(), n.ctype);
    }
    // a button that publishes: the button itself (its words are a Text inside it, nearer)
    if let Some(n) = near.iter().find(|n| {
        n.ctype != UIA_TextControlTypeId.0
            && pressable(n.ctype)
            && crate::gate::publish_word(&n.name)
    }) {
        return ask_if_spends(ctx, top, Some(&n.el), &n.name.clone(), n.ctype);
    }
    // the nearest control that is pressed, for the names that spend only at a checkout
    if let Some(n) = near
        .iter()
        .find(|n| pressable(n.ctype) && n.ctype != UIA_TextControlTypeId.0)
    {
        return ask_if_spends(ctx, top, Some(&n.el), &n.name.clone(), n.ctype);
    }
    Ok(())
}

/// What a key or typed character does to what has the focus.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Press {
    /// Enter: presses a button, sends a text box's form.
    Enter,
    /// Space: presses a button; in a text box it is only a space.
    Space,
    /// Shift+Enter: as Enter, but in a chat's box a line break, never a send.
    ShiftEnter,
}

/// The focus of window `top` now: in a browser the page's own focus (it keeps one whether or
/// not its window is in front), waited for up to `wait` (a browser builds its page's tree at
/// a process's first look); on the owner's desktop the system's focus too.
fn focus_now(ctx: &mut Ctx, top: HWND, wait: Duration) -> Result<Option<uia::Node>, String> {
    let u = ctx.uia()?;
    let win_el = u.window(top).ok();
    let until = std::time::Instant::now() + wait;
    let mut focus = None;
    while let Some(w) = &win_el {
        focus = u.focused_in(w);
        if focus.is_some() || std::time::Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if focus.is_none() && !crate::desktop::on_hidden() {
        focus = u.focused();
    }
    if focus.is_none() && !browser_window(top) {
        // a classic window's focus inside its thread (a desktop nobody looks at reports none
        // through UI Automation): the control the keys go to
        let k = crate::hinput::key_target(top);
        if k != top {
            // SAFETY: a UIA call bounded by its timeouts.
            focus = unsafe { u.a.ElementFromHandle(k) }
                .ok()
                .and_then(|e| u.current(&e).ok());
        }
    }
    Ok(focus)
}

/// Enter or Space while the focus of window `top` is on something that spends the owner's
/// money (gate.rs). Enter in a text box sends its form: asked about when the form (or, with no
/// form, the page) has a button that spends, a search box's form too. With no focus to be
/// read in a browser, the page's buttons are what a key could press: asked about when one
/// spends.
pub(crate) fn spend_check_focus(ctx: &mut Ctx, top: HWND, enter: bool) -> Result<(), String> {
    spend_check_key(
        ctx,
        top,
        if enter { Press::Enter } else { Press::Space },
        None,
    )
    .map(|_| ())
}

/// [`spend_check_focus`] for one key, with the focus `known` when the caller has read it.
/// Returns the focus it checked (the caller's next key may need to see it change).
fn spend_check_key(
    ctx: &mut Ctx,
    top: HWND,
    key: Press,
    known: Option<uia::Node>,
) -> Result<Option<uia::Node>, String> {
    let focus = match known {
        Some(n) => Some(n),
        None => focus_now(ctx, top, Duration::from_millis(2000))?,
    };
    let title = win::text_of(top);
    let Some(n) = focus else {
        if browser_window(top) {
            let u = ctx.uia()?;
            let w = u.window(top)?;
            let names = u.press_names(&w);
            if let Some(b) = names.iter().find(|b| crate::gate::spends(b)) {
                let url = address_of(ctx, top);
                crate::gate::owner_yes(b, &title, site(top, &url).as_deref())?;
            } else {
                ask_if_names_post(ctx, top, &names, None)?;
            }
        }
        return Ok(None);
    };
    // a page's rich editor (a Group, Custom or Document UI Automation shows as editable) is a
    // text box as an Edit is
    let rich = !text_box(n.ctype)
        && browser_window(top)
        && ctx
            .uia()?
            .editor_facts(&n.el)
            .is_ok_and(|f| uia::types_into(&f));
    if text_box(n.ctype) || rich {
        if is_address_bar(&n.el) {
            // what is typed there goes to the address it names (a javascript: one runs in the
            // page): never sent from here, and nothing on the page is what Enter presses
            return match key {
                Press::Enter | Press::ShiftEnter => Err(ADDRESS_BAR.into()),
                Press::Space => Ok(Some(n)),
            };
        }
        if key == Press::Space {
            return Ok(Some(n));
        }
        // a chat site sends what the box holds on a bare Enter, with no Send button to see
        if key == Press::Enter && browser_window(top) {
            let url = address_of(ctx, top);
            if crate::gate::enter_sends(&url) {
                let (out, _) = outgoing_near(ctx, top, Some(&n.el));
                crate::gate::owner_sends(&title, crate::gate::host_of(&url).as_deref(), &out)?;
                return Ok(Some(n));
            }
        }
        // Enter in a box sends its form: the form's buttons are what it presses
        let u = ctx.uia()?;
        let found = form_of(u, &n.el);
        let form = found
            .as_ref()
            .filter(|(_, real)| *real)
            .map(|(f, _)| f.clone());
        let search = !crate::gate::box_submits(&n.name);
        // a search box in no form of its own sends a search, whatever else the page shows
        if search && form.is_none() {
            return Ok(Some(n));
        }
        let scope = match (&form, &found) {
            (Some(f), _) => f.clone(),
            (None, Some((page, _))) => page.clone(),
            (None, None) => u.window(top)?,
        };
        let names = u.press_names(&scope);
        let in_form = form.is_some();
        // a search box in a form of its own sends a search
        if search
            && !names
                .iter()
                .any(|b| crate::gate::spends(b) || crate::gate::publish_word(b))
        {
            return Ok(Some(n));
        }
        if let Some(b) = names.iter().find(|b| crate::gate::spends(b)) {
            let url = address_of(ctx, top);
            crate::gate::owner_yes(b, &title, site(top, &url).as_deref())?;
            return Ok(Some(n));
        }
        // Enter (Ctrl+Enter) in the box of a page with a button that posts sends what the box
        // holds: the owner's yes, with the box's own text as what goes out
        if ask_if_names_post(ctx, top, &names, Some(&n.el))? {
            return Ok(Some(n));
        }
        // a form's ambiguous button ("Continue", "Submit") at a checkout with an amount
        if in_form && let Some(b) = names.iter().find(|b| crate::gate::ambiguous(b)) {
            let url = address_of(ctx, top);
            let u = ctx.uia()?;
            let text = form.as_ref().map(|f| text_under(u, f)).unwrap_or_default();
            if crate::gate::spends_here(b, &title, &url, &text) {
                crate::gate::owner_yes(b, &title, site(top, &url).as_deref())?;
            }
        }
        return Ok(Some(n));
    }
    ask_if_spends(ctx, top, Some(&n.el), &n.name.clone(), n.ctype)?;
    Ok(Some(n))
}

/// Keys that move the focus: after one, the next Enter / Space waits for the focus to move
/// (checks every key in the combo so e.g. `tab+capslock` is caught).
fn moves_focus(combo: &str) -> bool {
    combo
        .split('+')
        .map(|p| p.trim().to_ascii_lowercase())
        .any(|k| {
            matches!(
                k.as_str(),
                "tab"
                    | "up"
                    | "down"
                    | "left"
                    | "right"
                    | "home"
                    | "end"
                    | "pageup"
                    | "pagedown"
                    | "pgup"
                    | "pgdn"
                    | "f6"
                    | "escape"
                    | "esc"
            )
        })
}

/// The focus after a key that moves it: read until it is no longer on `before` (up to 400 ms:
/// a key that moved nothing leaves it where it was).
fn focus_after_move(
    ctx: &mut Ctx,
    top: HWND,
    before: Option<&uia::Node>,
) -> Result<Option<uia::Node>, String> {
    let until = std::time::Instant::now() + Duration::from_millis(400);
    loop {
        let now = focus_now(ctx, top, Duration::ZERO)?;
        let moved = match (&now, before) {
            (Some(n), Some(b)) => n.rid != b.rid,
            (Some(_), None) => true,
            _ => false,
        };
        if moved || std::time::Instant::now() >= until {
            return Ok(now);
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Press `list` one key at a time with `press`, each Enter / Space checked against the focus it
/// lands on as it is pressed (gate.rs): the keys before it have gone through by then. On the
/// owner's screen (`on_screen`) keys go to whatever is in front: a key that brings another window
/// forward may only end the list, and before each later key the window in front must still be
/// `top`, the one every check looks at.
fn keys_checked(
    ctx: &mut Ctx,
    top: HWND,
    list: &[String],
    fixed: Option<&uia::Node>,
    on_screen: bool,
    press: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    if on_screen && let Some(k) = crate::gate::switch_before_end(list) {
        return Err(format!(
            "{k} brings another window forward: send it last, and the keys for that window in a new call, which checks it"
        ));
    }
    if let Some(why) = keys_refusal(ctx, top, list) {
        return Err(why.into());
    }
    let mut last: Option<uia::Node> = None;
    let mut moved = true;
    for (i, k) in list.iter().enumerate() {
        if on_screen && i > 0 {
            std::thread::sleep(Duration::from_millis(60));
            if still_front(top).is_err() {
                return Err(format!(
                    "pressed {}; then the window in front changed, so {} and the keys after it were not pressed. A new call checks the window now in front",
                    list[..i].join(", "),
                    k
                ));
            }
        }
        let mut settled_focus: Option<uia::Node> = None;
        if i > 0 && fixed.is_none() && browser_window(top) {
            if moved {
                let now = focus_after_move(ctx, top, last.as_ref())?;
                if now.as_ref().is_some_and(|n| is_address_bar(&n.el)) {
                    return Err(ADDRESS_BAR.into());
                }
                settled_focus = now;
            } else {
                refuse_address_bar(ctx, top)?;
            }
        }
        // Alt+letter presses the control whose access key it is, wherever the focus is
        let access_letters = crate::gate::access_key_letters(k);
        if !access_letters.is_empty() && web_or_store(top) {
            let u = ctx.uia()?;
            let w = u.window(top)?;
            let controls = u.access_keys(&w);
            for letter in access_letters {
                if let Some(b) = crate::gate::access_key_spends(letter, &controls) {
                    let url = address_of(ctx, top);
                    crate::gate::owner_yes(&b, &win::text_of(top), site(top, &url).as_deref())?;
                } else if browser_window(top)
                    && controls.iter().any(|(n, _)| crate::gate::publish_word(n))
                {
                    let url = address_of(ctx, top);
                    let host = crate::gate::host_of(&url);
                    if let Some(b) =
                        crate::gate::access_key_publishes(letter, &controls, host.as_deref(), true)
                    {
                        let (out, mail) = outgoing_near(ctx, top, None);
                        crate::gate::owner_posts(
                            &crate::gate::as_shown(&b),
                            &win::text_of(top),
                            host.as_deref(),
                            &out,
                            &mail,
                        )?;
                    }
                }
            }
        }
        if crate::gate::key_presses(k) {
            let key = if crate::gate::key_enters(k) && crate::gate::with_shift(k) {
                Press::ShiftEnter
            } else if crate::gate::key_enters(k) {
                Press::Enter
            } else {
                Press::Space
            };
            let focus = if let Some(f) = fixed {
                Some(f.clone())
            } else if settled_focus.is_some() {
                settled_focus
            } else if i == 0 {
                None
            } else if moved {
                focus_after_move(ctx, top, last.as_ref())?
            } else {
                focus_now(ctx, top, Duration::ZERO)?
            };
            last = spend_check_key(ctx, top, key, focus)?;
        } else if moves_focus(k) && fixed.is_none() {
            // where the focus is before the key moves it: the next check waits for it to leave
            last = settled_focus.or(focus_now(ctx, top, Duration::ZERO)?);
        }
        press(k).map_err(|e| {
            if i > 0 {
                format!("pressed {}; then {e}", list[..i].join(", "))
            } else {
                e
            }
        })?;
        moved = moves_focus(k);
    }
    Ok(())
}

/// Whether the window in front is still `top` (keys and text sent to the owner's screen go to
/// whatever is in front: one that came forward meanwhile, by a key or the owner's click, gets
/// none of the rest).
fn still_front(top: HWND) -> Result<(), String> {
    let mut fg = win::foreground();
    if fg == 0 {
        // no window is in front for a moment while one is being activated
        std::thread::sleep(Duration::from_millis(50));
        fg = win::foreground();
    }
    if win::root_of(HWND(fg as *mut _)) == top {
        Ok(())
    } else {
        Err("the window in front changed: the rest was not sent. A new call checks the window now in front".into())
    }
}

/// The last look before a key (`Some`) or a typed piece (`None`) goes to the owner's screen,
/// made at the press itself: the window in front is still `top`'s, and a browser's file picker
/// that an earlier key opened (it is owned by the browser's window, so `top`'s too) takes only
/// the keys that leave it (gate.rs).
fn at_press(top: HWND, key: Option<&str>) -> Result<(), String> {
    still_front(top)?;
    if in_file_picker(HWND(win::foreground() as *mut _))
        && key.is_none_or(|k| !crate::gate::picker_key_allows(k))
    {
        return Err(crate::gate::PICKER.into());
    }
    Ok(())
}

/// The window under screen point x,y is still `before` once the checks on it are done (one of
/// them may have waited on the owner's answer): a window that came there meanwhile gets no click.
fn still_under(before: HWND, x: i32, y: i32) -> Result<(), String> {
    if own_top(window_from_point(x, y)) == before {
        Ok(())
    } else {
        Err(format!(
            "the window at {x},{y} changed while it was checked: nothing was pressed. A new call checks what is there now"
        ))
    }
}

/// Type `text` with `typ`, piece by piece: before each newline the focus is checked as an
/// Enter, before a space as a Space when the focus is no text box (a space presses a button),
/// and a tab moves the focus, so what follows it is checked anew (gate.rs).
fn type_checked(
    ctx: &mut Ctx,
    top: HWND,
    text: &str,
    fixed: Option<&uia::Node>,
    typ: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    if !text.is_empty() && keys_reach_picker(top) {
        return Err(crate::gate::PICKER.into());
    }
    if !text.is_empty() && typing_reaches_devtools(ctx, top) {
        return Err(crate::gate::DEVTOOLS.into());
    }
    if !text.contains(['\n', ' ', '\t']) {
        return typ(text);
    }
    // where the focus is: re-read after a tab or a newline (never, when the keys go to one
    // element's own window: it is what they press)
    let mut focus: Option<uia::Node> = fixed.cloned();
    let mut fresh = fixed.is_some();
    let mut after_tab = false;
    let mut piece = String::new();
    for c in text.chars() {
        // After a tab moved focus, re-read focus before typing any further character so a tab into
        // the browser's address bar / omnibox popup stops immediately.
        if after_tab && fixed.is_none() {
            let now = focus_after_move(ctx, top, focus.as_ref())?;
            if browser_window(top) && now.as_ref().is_some_and(|n| is_address_bar(&n.el)) {
                return Err(ADDRESS_BAR.into());
            }
            focus = now;
            fresh = true;
            after_tab = false;
        }
        let press = match c {
            '\n' => Some(Press::Enter),
            ' ' if !fresh || focus.as_ref().is_none_or(|n| !text_box(n.ctype)) => {
                Some(Press::Space)
            }
            _ => None,
        };
        if let Some(key) = press {
            if !piece.is_empty() {
                typ(&piece)?;
                piece.clear();
            }
            let now = if fresh {
                focus.clone()
            } else if after_tab {
                focus_after_move(ctx, top, focus.as_ref())?
            } else {
                None
            };
            focus = spend_check_key(ctx, top, key, now)?;
            fresh = true;
            after_tab = false;
        }
        if c == '\t' && !fresh && fixed.is_none() {
            // where the focus is before the tab moves it
            if !piece.is_empty() {
                typ(&piece)?;
                piece.clear();
            }
            focus = focus_now(ctx, top, Duration::ZERO)?;
        }
        piece.push(c);
        if matches!(c, '\t' | '\n') {
            typ(&piece)?;
            piece.clear();
            fresh = fixed.is_some();
            after_tab = c == '\t' && fixed.is_none();
        }
    }
    if !piece.is_empty() {
        typ(&piece)?;
    }
    Ok(())
}

fn point(ctx: &mut Ctx, a: &Value, kx: &str, ky: &str) -> Result<Option<(i32, i32)>, String> {
    let (Some(x), Some(y)) = (arg_f64(a, kx), arg_f64(a, ky)) else {
        return Ok(None);
    };
    if arg_bool(a, "from_image").unwrap_or(false) {
        let s = ctx.shot.ok_or("from_image: take a screenshot first")?;
        return Ok(Some((
            s.origin.0 + (x / s.k).round() as i32,
            s.origin.1 + (y / s.k).round() as i32,
        )));
    }
    Ok(Some((x.round() as i32, y.round() as i32)))
}

pub fn input(ctx: &mut Ctx, a: &Value) -> R {
    input_checked(ctx, a, false)
}

/// The text box that has the focus of window `top`, refused when it is a browser's address bar
/// (what is typed there goes to the address it names).
fn refuse_address_bar(ctx: &mut Ctx, top: HWND) -> Result<(), String> {
    if !browser_window(top) {
        return Ok(());
    }
    if let Some(f) = focus_now(ctx, top, Duration::ZERO)?
        && is_address_bar(&f.el)
    {
        return Err(ADDRESS_BAR.into());
    }
    Ok(())
}

/// [`input`]; `checked`: the element a click lands on was already spend-checked by the caller
/// (`act`), so the click is not asked about again.
fn input_checked(ctx: &mut Ctx, a: &Value, checked: bool) -> R {
    if crate::desktop::on_hidden() || crate::desktop::ghost() {
        return input_hidden(ctx, a, checked);
    }
    let action = arg_str(a, "action")
        .ok_or("give action")?
        .to_ascii_lowercase();
    {
        use crate::lockstate::{Mode, Need, check};
        check(Mode::Real, Need::RealInput, win::state())?;
    }
    if win::attention() == "fullscreen game" && !arg_bool(a, "force").unwrap_or(false) {
        return Err("a fullscreen game is in front (the owner may be playing): not sent. Pass force if they asked for it".into());
    }
    let p = private::scan();
    let check_at = |x: i32, y: i32| -> Result<(), String> {
        if !crate::input::on_screen(x, y) {
            return Err(format!("{x},{y} is off every monitor"));
        }
        let h = win::window_at(x, y);
        if p.has(win::pid_of(h)) {
            return Err(format!(
                "that point is on a private window ({}): never clicked",
                brand().private_kind()
            ));
        }
        if win::is_own_prompt(h) {
            return Err("that is clippy's question to the owner: theirs to answer".into());
        }
        Ok(())
    };
    let check_front = || -> Result<(), String> {
        let fg = win::root_of(HWND(win::foreground() as *mut _));
        if p.has(win::pid_of(fg)) {
            return Err(format!(
                "a private window ({}) is in front: nothing is typed into it",
                brand().private_kind()
            ));
        }
        if win::is_own_prompt(fg) {
            return Err("clippy's question to the owner is in front: theirs to answer".into());
        }
        Ok(())
    };
    if matches!(action.as_str(), "type" | "keys")
        && let Some(wv) = window_arg(a)
    {
        let w = win::resolve(wv, &p)?;
        focus_for_real_keys(w.h(), Some(&w.line()))?;
    }
    let restore = arg_bool(a, "restore_pointer").unwrap_or(true);
    let here = win::cursor();
    let target = if let Some(r) = arg_str(a, "ref") {
        let e = ctx
            .refs
            .get(r)
            .cloned()
            .ok_or_else(|| format!("unknown ref {r}"))?;
        let u = ctx.uia()?;
        let el = u.resolve(&e)?;
        let n = u.current(&el)?;
        if n.rect.empty() {
            return Err("that element has no place on screen".into());
        }
        Some(n.rect.center())
    } else {
        point(ctx, a, "x", "y")?
    };
    let done = match action.as_str() {
        "click" | "double_click" | "right_click" | "middle_click" => {
            let (x, y) = target.ok_or("give x and y (or ref)")?;
            let before = own_top(window_from_point(x, y));
            check_at(x, y)?;
            let (button, count) = match action.as_str() {
                "double_click" => ("left", 2),
                "right_click" => ("right", 1),
                "middle_click" => ("middle", 1),
                _ => ("left", 1),
            };
            if !checked && (button == "left" || file_picker_at(x, y)) {
                spend_check_at(ctx, win::window_at(x, y), x, y)?;
            } else if !checked {
                point_refusal(ctx, x, y, &action)?;
            }
            still_under(before, x, y)?;
            crate::input::click(x, y, button, count)?;
            // a right-click opens a menu where the pointer is: leave it there
            if restore && action != "right_click" {
                std::thread::sleep(Duration::from_millis(30));
                let _ = crate::input::move_to(here.0, here.1);
            }
            format!("{action} at {x},{y}")
        }
        "move" | "hover" => {
            let (x, y) = target.ok_or("give x and y (or ref)")?;
            check_at(x, y)?;
            crate::input::move_to(x, y)?;
            format!("pointer at {x},{y}")
        }
        "drag" => {
            let from = target.ok_or("give x and y (or ref) to start from")?;
            let to = point(ctx, a, "to_x", "to_y")?.ok_or("give to_x and to_y")?;
            let before = (
                own_top(window_from_point(from.0, from.1)),
                own_top(window_from_point(to.0, to.1)),
            );
            check_at(from.0, from.1)?;
            check_at(to.0, to.1)?;
            drag_refusal(
                window_from_point(from.0, from.1),
                window_from_point(to.0, to.1),
            )?;
            // a drag that starts or ends on a button is a click on it
            spend_check_at(ctx, win::window_at(from.0, from.1), from.0, from.1)?;
            spend_check_at(ctx, win::window_at(to.0, to.1), to.0, to.1)?;
            still_under(before.0, from.0, from.1)?;
            still_under(before.1, to.0, to.1)?;
            crate::input::drag(from, to, "left")?;
            format!("dragged {},{} to {},{}", from.0, from.1, to.0, to.1)
        }
        "scroll" => {
            let (x, y) = target.unwrap_or(here);
            check_at(x, y)?;
            let dy = arg_i64(a, "dy").unwrap_or(0) as i32;
            let dx = arg_i64(a, "dx").unwrap_or(0) as i32;
            if dy == 0 && dx == 0 {
                return Err("give dy (up +, down -) or dx".into());
            }
            crate::input::scroll(x, y, dy, dx)?;
            if restore {
                let _ = crate::input::move_to(here.0, here.1);
            }
            format!("scrolled {dy} notches at {x},{y}")
        }
        "type" => {
            check_front()?;
            let t = a.get("text").and_then(Value::as_str).ok_or("give text")?;
            let top = win::root_of(HWND(win::foreground() as *mut _));
            refuse_address_bar(ctx, top)?;
            type_checked(ctx, top, t, None, &mut |piece| {
                at_press(top, None)?;
                crate::input::type_text(piece)
            })?;
            format!("typed {} characters", t.chars().count())
        }
        "keys" => {
            check_front()?;
            let list: Vec<String> = match a.get("keys") {
                Some(Value::String(s)) => vec![s.clone()],
                Some(Value::Array(v)) => v
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                _ => return Err("give keys".into()),
            };
            let top = win::root_of(HWND(win::foreground() as *mut _));
            refuse_address_bar(ctx, top)?;
            keys_checked(ctx, top, &list, None, true, &mut |k| {
                at_press(top, Some(k))?;
                crate::input::press_combo(k)
            })?;
            format!("pressed {}", list.join(", "))
        }
        o => {
            return Err(format!(
                "input action {o:?}: click, double_click, right_click, middle_click, move, drag, scroll, type or keys"
            ));
        }
    };
    std::thread::sleep(Duration::from_millis(100));
    let fg = win::root_of(HWND(win::foreground() as *mut _)).0 as isize;
    let wins = win::list(true, &p);
    let front = wins
        .iter()
        .find(|w| w.hwnd == fg)
        .map(Win::line)
        .unwrap_or_else(|| "(desktop)".into());
    Ok(Res::text(format!("{done}\nin front: {front}")))
}

/// `input` on a hidden desktop: messages posted to the window under the point (hinput.rs).
fn input_hidden(ctx: &mut Ctx, a: &Value, checked: bool) -> R {
    use crate::hinput;
    let action = arg_str(a, "action")
        .ok_or("give action")?
        .to_ascii_lowercase();
    let p = private::scan();
    let target = if let Some(r) = arg_str(a, "ref") {
        let e = ctx
            .refs
            .get(r)
            .cloned()
            .ok_or_else(|| format!("unknown ref {r}"))?;
        let u = ctx.uia()?;
        let el = u.resolve(&e)?;
        let n = u.current(&el)?;
        if n.rect.empty() {
            return Err("that element has no place on screen".into());
        }
        Some(n.rect.center())
    } else {
        point(ctx, a, "x", "y")?
    };
    let ghost = crate::desktop::ghost();
    let at = |x: i32, y: i32| -> Result<HWND, String> {
        if ghost {
            // a ghost window is click-through: the window under a point is the OWNER's.
            // The window named, else the frontmost ghost window the point is in
            let top = match window_arg(a) {
                Some(wv) => win::resolve(wv, &p)?,
                None => win::list(true, &p)
                    .into_iter()
                    .find(|w| !w.minimized && !w.private && w.rect.contains(x, y))
                    .ok_or_else(|| format!("no ghost app's window at {x},{y}"))?,
            };
            let h = hinput::window_in(top.h(), x, y);
            if p.has(win::pid_of(h)) || p.has(win::pid_of(top.h())) {
                return Err(format!(
                    "that point is on a private window ({}): never clicked",
                    brand().private_kind()
                ));
            }
            return Ok(h);
        }
        let h = hinput::window_at(x, y)
            .ok_or_else(|| format!("no window at {x},{y} on this desktop"))?;
        if p.has(win::pid_of(h)) {
            return Err(format!(
                "that point is on a private window ({}): never clicked",
                brand().private_kind()
            ));
        }
        Ok(h)
    };
    // type / keys: the window named, else the one in front on this desktop
    let keys_to = |a: &Value| -> Result<HWND, String> {
        let top = if let Some(wv) = window_arg(a) {
            win::resolve(wv, &p)?.h()
        } else if ghost {
            // what is in front is the owner's own window: never typed into from here
            return Err(
                "give window (a ghost app is never in front: apps desktop=ghost lists its windows)"
                    .into(),
            );
        } else {
            // the system's foreground window belongs to the input desktop (the owner's), never
            // to this one: the front window is the one this desktop shows on top
            win::front_here(&win::list(true, &p))
                .ok_or("nothing is in front on this desktop: give window")?
                .h()
        };
        if p.has(win::pid_of(top)) {
            return Err(format!(
                "a private window ({}): nothing is typed into it",
                brand().private_kind()
            ));
        }
        Ok(hinput::key_target(top))
    };
    let done = match action.as_str() {
        "click" | "double_click" | "right_click" | "middle_click" => {
            let (x, y) = target.ok_or("give x and y (or ref)")?;
            let h = at(x, y)?;
            let (b, n) = match action.as_str() {
                "double_click" => ("left", 2),
                "right_click" => ("right", 1),
                "middle_click" => ("middle", 1),
                _ => ("left", 1),
            };
            if !checked && (b == "left" || in_file_picker(h)) {
                spend_check_at(ctx, win::root_of(h), x, y)?;
            } else if !checked {
                point_refusal(ctx, x, y, &action)?;
            }
            hinput::click(h, x, y, b, n)?;
            format!("{action} at {x},{y} (posted to {})", hwnd_hex(h.0 as isize))
        }
        "move" | "hover" => {
            let (x, y) = target.ok_or("give x and y (or ref)")?;
            hinput::hover(at(x, y)?, x, y)?;
            format!("pointer message at {x},{y}")
        }
        "drag" => {
            let from = target.ok_or("give x and y (or ref) to start from")?;
            let to = point(ctx, a, "to_x", "to_y")?.ok_or("give to_x and to_y")?;
            let h = at(from.0, from.1)?;
            let h2 = at(to.0, to.1)?;
            drag_refusal(h, h2)?;
            // a drag that starts or ends on a button is a click on it
            spend_check_at(ctx, win::root_of(h), from.0, from.1)?;
            spend_check_at(ctx, win::root_of(h2), to.0, to.1)?;
            hinput::drag(h, from, to)?;
            format!("dragged {},{} to {},{}", from.0, from.1, to.0, to.1)
        }
        "scroll" => {
            let (x, y) = target.ok_or("give x and y (or ref)")?;
            let dy = arg_i64(a, "dy").unwrap_or(0) as i32;
            let dx = arg_i64(a, "dx").unwrap_or(0) as i32;
            if dy == 0 && dx == 0 {
                return Err("give dy (up +, down -) or dx".into());
            }
            hinput::scroll(at(x, y)?, x, y, dy, dx)?;
            format!("scrolled {dy} notches at {x},{y}")
        }
        "type" => {
            let t = a.get("text").and_then(Value::as_str).ok_or("give text")?;
            let h = keys_to(a)?;
            refuse_address_bar(ctx, win::root_of(h))?;
            type_checked(ctx, win::root_of(h), t, None, &mut |piece| {
                hinput::type_text(h, piece)
            })?;
            format!("typed {} characters", t.chars().count())
        }
        "keys" => {
            let list: Vec<String> = match a.get("keys") {
                Some(Value::String(s)) => vec![s.clone()],
                Some(Value::Array(v)) => v
                    .iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                _ => return Err("give keys".into()),
            };
            let h = keys_to(a)?;
            refuse_address_bar(ctx, win::root_of(h))?;
            keys_checked(ctx, win::root_of(h), &list, None, false, &mut |k| {
                hinput::press_combo(h, k)?;
                std::thread::sleep(Duration::from_millis(30));
                Ok(())
            })?;
            format!("pressed {}", list.join(", "))
        }
        o => {
            return Err(format!(
                "input action {o:?}: click, double_click, right_click, middle_click, move, drag, scroll, type or keys"
            ));
        }
    };
    std::thread::sleep(Duration::from_millis(100));
    Ok(Res::text(format!(
        "{done}\n{}: messages only, the owner's pointer and keys untouched",
        if ghost { "ghost app" } else { "hidden desktop" }
    )))
}

pub fn clipboard(_ctx: &mut Ctx, a: &Value) -> R {
    match arg_str(a, "action").unwrap_or("read") {
        "read" => {
            let p = private::scan();
            let max = arg_i64(a, "max_chars").unwrap_or(20000).clamp(1, 1_000_000) as usize;
            Ok(Res::text(crate::clip::read(&p, max)?.to_string()))
        }
        "write" => {
            let t = a.get("text").and_then(Value::as_str).ok_or("give text")?;
            crate::clip::write(t)?;
            Ok(Res::text(format!(
                "clipboard now holds {} characters",
                t.chars().count()
            )))
        }
        o => Err(format!("clipboard action {o:?}: read or write")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TestWindow;

    /// After an act the new state is read at the app's first event, not after a fixed 120 ms:
    /// a window renamed while the act waits ends the wait at once; with nothing happening the
    /// wait ends at its ceiling.
    #[test]
    fn an_act_reads_the_new_state_at_the_apps_first_event() {
        if !crate::live_test::live_desktop("an_act_reads_the_new_state_at_the_apps_first_event") {
            return;
        }
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        const D: &str = "clippy-core-stir";
        let tw = TestWindow::open("clippy stir window", Some(D), 100);
        let main = tw.main;
        let (early, quiet) = std::thread::spawn(move || {
            let d = crate::desktop::Desk::open(D).expect("the test's desktop");
            d.enter().expect("on the test's desktop");
            let stir = Stir::watch(main);
            assert!(!stir.0.is_invalid(), "no hook");
            let poke = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                let t = crate::util::wide("clippy stir window, renamed");
                // SAFETY: a title set on the test's own window.
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(
                        HWND(main as *mut _),
                        windows::core::PCWSTR(t.as_ptr()),
                    );
                }
            });
            let early = stir.wait(Duration::from_secs(2));
            poke.join().unwrap();
            drop(stir);
            let stir = Stir::watch(main);
            let quiet = stir.wait(Duration::from_millis(60));
            (early, quiet)
        })
        .join()
        .unwrap();
        assert!(
            early < Duration::from_millis(500),
            "the event did not end the wait: {early:?}"
        );
        assert!(
            quiet <= Duration::from_millis(250),
            "the ceiling was not kept: {quiet:?}"
        );
        // through the tool: the check box's new state is read, and the owner's foreground
        // window is not named as what is in front of a hidden desktop
        let mut ctx = Ctx::new(false);
        let r = crate::tools::call(
            &mut ctx,
            "act",
            json!({"window": hwnd_hex(main), "name": "Check this", "action": "toggle", "desktop": D}),
        );
        let t = text_of(&r);
        assert!(
            !r.error && t.contains("now:") && t.contains("toggle:on"),
            "{t}"
        );
        assert!(!t.contains("in front:"), "{t}");
    }

    #[test]
    fn moves_focus_address_bar_ids_and_lent_focus_plan_hold() {
        // moves_focus catches focus-moving keys anywhere in a multi-key combo
        for k in [
            "tab",
            "shift+tab",
            "tab+capslock",
            "capslock+tab",
            "down+capslock",
            "f6+capslock",
            "esc+capslock",
        ] {
            assert!(moves_focus(k), "{k}");
        }
        for k in ["a", "ctrl+a", "enter", "capslock"] {
            assert!(!moves_focus(k), "{k}");
        }
        // Omnibox popup results and Firefox URL bar views count as address bar
        for (cls, aid) in [
            ("OmniboxViewViews", ""),
            ("OmniboxResultView", ""),
            ("OmniboxPopupViewViews", ""),
            ("LocationBarView", ""),
            ("", "urlbar-input"),
            ("", "urlbar"),
            ("", "urlbar-results"),
            ("", "urlbarView-row-0"),
        ] {
            assert!(is_address_bar_id(cls, aid), "{cls:?} {aid:?}");
        }
        assert!(!is_address_bar_id("Edit", "search"));
        assert!(!is_address_bar_id("", ""));
        // Lent browser must never be brought forward by win::focus
        assert_eq!(real_keys_focus_plan(true, false), Err(crate::grant::THEIRS));
        assert_eq!(real_keys_focus_plan(true, true), Ok(false));
        assert_eq!(real_keys_focus_plan(false, false), Ok(true));
        assert_eq!(real_keys_focus_plan(false, true), Ok(true));
    }
}
