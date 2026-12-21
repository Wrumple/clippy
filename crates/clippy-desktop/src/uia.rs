//! UI Automation: a window's accessibility tree as compact text with refs, element search,
//! and actions through patterns (Invoke, Toggle, Value, ExpandCollapse, SelectionItem,
//! ScrollItem, Scroll, Text, Window) - none of them moves the pointer or presses a key, and
//! they work on covered and minimized windows.
//!
//! Rules: never a UIA call into a Qt
//! window (Qt's bridge answers inside the app and can crash it); a password field's value is
//! never read; an element whose process is private is left out with everything under it.
//! Every call is bounded by UIA's own connection and transaction timeouts, so a hung app gives
//! an error, not a hang.

use crate::private::Private;
use crate::util::{Rect, clip, q};
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, SAFEARRAY};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_I4, VariantClear};
use windows::Win32::UI::Accessibility::*;
use windows::core::{BSTR, Interface};

pub fn is_qt_class(cls: &str) -> bool {
    cls.starts_with("Qt") && (cls.contains("QWindow") || cls.contains("Window"))
}

const CONTROL_TYPES: [&str; 41] = [
    "Button",
    "Calendar",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "Image",
    "ListItem",
    "List",
    "Menu",
    "MenuBar",
    "MenuItem",
    "ProgressBar",
    "RadioButton",
    "ScrollBar",
    "Slider",
    "Spinner",
    "StatusBar",
    "Tab",
    "TabItem",
    "Text",
    "ToolBar",
    "ToolTip",
    "Tree",
    "TreeItem",
    "Custom",
    "Group",
    "Thumb",
    "DataGrid",
    "DataItem",
    "Document",
    "SplitButton",
    "Window",
    "Pane",
    "Header",
    "HeaderItem",
    "Table",
    "TitleBar",
    "Separator",
    "SemanticZoom",
    "AppBar",
];

pub fn type_name(id: i32) -> &'static str {
    usize::try_from(id - 50000)
        .ok()
        .and_then(|i| CONTROL_TYPES.get(i))
        .copied()
        .unwrap_or("Element")
}

/// An item of a list, a tree, a grid, a menu or a tab strip: what `click` selects rather than
/// opens, and what a ref checks by name (classic controls proxy these by position).
pub fn is_item(ctype: i32) -> bool {
    matches!(
        type_name(ctype),
        "ListItem" | "TreeItem" | "DataItem" | "TabItem" | "MenuItem" | "HeaderItem"
    )
}

pub fn type_id(name: &str) -> Option<i32> {
    let n = name.trim().to_ascii_lowercase();
    CONTROL_TYPES
        .iter()
        .position(|t| t.to_ascii_lowercase() == n)
        .map(|i| 50000 + i as i32)
}

const P_TYPE: UIA_PROPERTY_ID = UIA_ControlTypePropertyId;
const PROPS: &[UIA_PROPERTY_ID] = &[
    UIA_NamePropertyId,
    UIA_ControlTypePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_ProcessIdPropertyId,
    UIA_RuntimeIdPropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsTextPatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsItemContainerPatternAvailablePropertyId,
];

enum Prop {
    Str(String),
    Bool(bool),
    Int(i64),
    Ints(Vec<i32>),
    Other,
}

fn decode(mut v: VARIANT) -> Prop {
    // SAFETY: the union member read is the one `vt` names; arrays are read inside their bounds;
    // the variant is cleared after (freeing its BSTR or SAFEARRAY).
    let out = unsafe {
        let inner = &v.Anonymous.Anonymous;
        let vt = inner.vt;
        if vt == VT_BSTR {
            Prop::Str(inner.Anonymous.bstrVal.to_string())
        } else if vt == VT_BOOL {
            Prop::Bool(inner.Anonymous.boolVal.0 != 0)
        } else if vt == VT_I4 {
            Prop::Int(i64::from(inner.Anonymous.lVal))
        } else if vt.0 == VT_ARRAY.0 | VT_I4.0 {
            Prop::Ints(ints(inner.Anonymous.parray).unwrap_or_default())
        } else if vt.0 == VT_ARRAY.0 | 5 {
            // VT_R8 array: a bounding rectangle as [l, t, w, h]
            let sa = inner.Anonymous.parray;
            let mut f = Vec::new();
            if !sa.is_null()
                && let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1))
            {
                let mut data = std::ptr::null_mut();
                if SafeArrayAccessData(sa, &mut data).is_ok() {
                    let n = usize::try_from(hi - lo + 1).unwrap_or(0);
                    f = std::slice::from_raw_parts(data as *const f64, n)
                        .iter()
                        .map(|x| x.round() as i32)
                        .collect();
                    let _ = SafeArrayUnaccessData(sa);
                }
            }
            Prop::Ints(f)
        } else {
            Prop::Other
        }
    };
    // SAFETY: a variant UIA gave us.
    let _ = unsafe { VariantClear(&mut v) };
    out
}

/// # Safety
/// `sa` is null or a valid one-dimensional SAFEARRAY of i32.
unsafe fn ints(sa: *mut SAFEARRAY) -> Option<Vec<i32>> {
    if sa.is_null() {
        return None;
    }
    // SAFETY: per the contract; read inside the array's bounds while accessed.
    unsafe {
        let lo = SafeArrayGetLBound(sa, 1).ok()?;
        let hi = SafeArrayGetUBound(sa, 1).ok()?;
        let mut data = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut data).ok()?;
        let n = usize::try_from(hi - lo + 1).unwrap_or(0);
        let v = std::slice::from_raw_parts(data as *const i32, n).to_vec();
        let _ = SafeArrayUnaccessData(sa);
        Some(v)
    }
}

/// What UI Automation shows of an editable element of a page ([`Uia::editor_facts`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorFacts {
    /// Its control type's name ("Edit", "Group").
    pub kind: &'static str,
    /// Its value can be set.
    pub editable: bool,
    pub password: bool,
    /// It has a text pattern.
    pub text: bool,
    /// It has an element inside it. A browser shows a plain `<input>` / `<textarea>` as one
    /// element with nothing inside; a rich editor's text is paragraphs and runs inside it.
    pub children: bool,
    /// It says it holds several lines (`aria-multiline`, a `<textarea>`).
    pub multiline: bool,
    /// Its browser doesn't say that (Firefox: no ARIA properties in UI Automation, and an
    /// empty rich editor, an empty `<textarea>` and an empty `<input>` read the same).
    pub lines_unknown: bool,
    /// It holds no text now.
    pub empty: bool,
}

/// Whether text goes into this element of a page by typing (the page's script hears each
/// character) rather than by setting its value (heard by nothing on a rich editor: the post
/// button stays off, or the text is thrown away at the next key) (pure). A rich editor: an
/// editable element that is no text box by type, or a text box with an element inside, or an
/// empty one that holds several lines (an empty `<textarea>` is typed too: it hears that as
/// well), or any empty one where the browser doesn't say (Firefox: a plain box is typed too, as
/// a person types). Never a password box.
pub fn types_into(f: &EditorFacts) -> bool {
    if f.password || !(f.editable || f.text) {
        return false;
    }
    match f.kind {
        "Group" | "Custom" | "Pane" | "Text" => f.editable,
        "Edit" => f.children || (f.empty && (f.multiline || f.lines_unknown)),
        // the page itself is a Document too: only an editable one is an editor
        "Document" => f.editable && (f.children || f.empty),
        _ => false,
    }
}

/// The page Documents a browser window has, the shown ones only when there are any: Firefox
/// keeps every tab's Document in its window, those of the tabs not shown said to be off the
/// screen (as built the read took one of them for the page: `tab to=1` answered tab 2's).
/// All of them when none is shown (a minimized window says that of every one).
fn shown_first(docs: Vec<Node>) -> Vec<Node> {
    if docs.iter().any(|d| !d.offscreen) {
        docs.into_iter().filter(|d| !d.offscreen).collect()
    } else {
        docs
    }
}

/// An element and what was read about it in one go.
#[derive(Clone)]
pub struct Node {
    pub el: IUIAutomationElement,
    pub name: String,
    pub ctype: i32,
    pub aid: String,
    pub rect: Rect,
    pub enabled: bool,
    pub focused: bool,
    pub offscreen: bool,
    pub password: bool,
    pub pid: u32,
    pub rid: Vec<i32>,
    pub value: Option<String>,
    pub readonly: bool,
    pub toggle: Option<i64>,
    pub expand: Option<i64>,
    pub selected: Option<bool>,
    pub invoke: bool,
    pub can_value: bool,
    pub can_toggle: bool,
    pub can_expand: bool,
    pub can_select: bool,
    pub can_scroll: bool,
    pub has_text: bool,
    pub focusable: bool,
    /// A list, tree or grid that finds its items itself (ItemContainer pattern): one that may
    /// hold only the rows it shows (a virtualized list).
    pub item_container: bool,
}

impl Node {
    fn read(el: IUIAutomationElement, cached: bool) -> Node {
        let get = |id: UIA_PROPERTY_ID| -> Prop {
            // SAFETY: reading a property of a live element (cached or current).
            let v = unsafe {
                if cached {
                    el.GetCachedPropertyValue(id)
                } else {
                    el.GetCurrentPropertyValue(id)
                }
            };
            v.map(decode).unwrap_or(Prop::Other)
        };
        let s = |id| match get(id) {
            Prop::Str(s) => s,
            _ => String::new(),
        };
        let b = |id| matches!(get(id), Prop::Bool(true));
        let i = |id| match get(id) {
            Prop::Int(i) => Some(i),
            _ => None,
        };
        let rect = match get(UIA_BoundingRectanglePropertyId) {
            Prop::Ints(v) if v.len() == 4 => Rect::xywh(v[0], v[1], v[2], v[3]),
            _ => Rect::default(),
        };
        let rid = match get(UIA_RuntimeIdPropertyId) {
            Prop::Ints(v) => v,
            _ => Vec::new(),
        };
        let password = b(UIA_IsPasswordPropertyId);
        let can_value = b(UIA_IsValuePatternAvailablePropertyId);
        let value = if can_value && !password {
            match get(UIA_ValueValuePropertyId) {
                Prop::Str(s) => Some(s),
                _ => None,
            }
        } else {
            None
        };
        let can_toggle = b(UIA_IsTogglePatternAvailablePropertyId);
        let can_expand = b(UIA_IsExpandCollapsePatternAvailablePropertyId);
        let can_select = b(UIA_IsSelectionItemPatternAvailablePropertyId);
        let ctype = i(UIA_ControlTypePropertyId).unwrap_or(0) as i32;
        let mut name = s(UIA_NamePropertyId);
        // a console's title is its command line: masked as every window title clippy prints
        if ctype == UIA_WindowControlTypeId.0
            // SAFETY: a current property of a live element.
            && let Ok(h) = unsafe { el.CurrentNativeWindowHandle() }
            && !h.0.is_null()
        {
            name = crate::win::shown_title(&crate::win::class_of(h), &name);
        }
        Node {
            name,
            ctype,
            aid: s(UIA_AutomationIdPropertyId),
            rect,
            enabled: b(UIA_IsEnabledPropertyId),
            focused: b(UIA_HasKeyboardFocusPropertyId),
            offscreen: b(UIA_IsOffscreenPropertyId),
            password,
            pid: i(UIA_ProcessIdPropertyId).unwrap_or(0) as u32,
            rid,
            value,
            readonly: b(UIA_ValueIsReadOnlyPropertyId),
            toggle: if can_toggle {
                i(UIA_ToggleToggleStatePropertyId)
            } else {
                None
            },
            expand: if can_expand {
                i(UIA_ExpandCollapseExpandCollapseStatePropertyId)
            } else {
                None
            },
            selected: if can_select {
                Some(b(UIA_SelectionItemIsSelectedPropertyId))
            } else {
                None
            },
            invoke: b(UIA_IsInvokePatternAvailablePropertyId),
            can_value,
            can_toggle,
            can_expand,
            can_select,
            can_scroll: b(UIA_IsScrollPatternAvailablePropertyId),
            has_text: b(UIA_IsTextPatternAvailablePropertyId),
            focusable: b(UIA_IsKeyboardFocusablePropertyId),
            item_container: b(UIA_IsItemContainerPatternAvailablePropertyId),
            el,
        }
    }

    pub fn interactive(&self) -> bool {
        self.invoke
            || self.can_toggle
            || self.can_expand
            || self.can_select
            || (self.can_value && !self.readonly)
            || self.has_text && self.focusable
    }

    /// A wrapper with nothing to say: unnamed, no value, nothing to do, a generic container.
    fn noise(&self) -> bool {
        let t = type_name(self.ctype);
        self.name.trim().is_empty()
            && self.value.as_deref().unwrap_or("").is_empty()
            && !self.interactive()
            && !self.can_scroll
            && matches!(
                t,
                "Pane" | "Group" | "Custom" | "Element" | "Text" | "Image" | "Separator"
            )
    }

    /// One line: `Button "Save" [x,y wxh] invoke focused`.
    pub fn line(&self) -> String {
        let mut s = String::from(type_name(self.ctype));
        if !self.name.is_empty() {
            s.push(' ');
            s.push_str(&q(&clip(&self.name, 100)));
        }
        if self.password {
            s.push_str(" password");
        } else if let Some(v) = &self.value
            && !v.is_empty()
            && v != &self.name
        {
            s.push_str(&format!(" value={}", q(&clip(v, 120))));
        }
        if !self.aid.is_empty()
            && self.aid.len() <= 40
            && !self.aid.chars().all(|c| c.is_ascii_digit())
        {
            s.push_str(&format!(" #{}", self.aid));
        }
        if !self.rect.empty() {
            s.push_str(&format!(" [{}]", self.rect.short()));
        }
        let mut acts = Vec::new();
        if self.invoke {
            acts.push("invoke".to_string());
        }
        if let Some(t) = self.toggle {
            acts.push(format!(
                "toggle:{}",
                ["off", "on", "mixed"]
                    .get(t as usize)
                    .copied()
                    .unwrap_or("?")
            ));
        }
        if let Some(e) = self.expand {
            acts.push(
                ["collapsed", "expanded", "partly-expanded", "leaf"]
                    .get(e as usize)
                    .copied()
                    .unwrap_or("?")
                    .to_string(),
            );
        }
        if let Some(sel) = self.selected {
            acts.push(if sel {
                "selected".into()
            } else {
                "selectable".into()
            });
        }
        if self.can_value && !self.readonly {
            acts.push("editable".into());
        }
        if self.can_scroll {
            acts.push("scroll".into());
        }
        if self.has_text {
            acts.push("text".into());
        }
        if self.focused {
            acts.push("focused".into());
        }
        if !self.enabled {
            acts.push("disabled".into());
        }
        if self.offscreen {
            acts.push("offscreen".into());
        }
        if !acts.is_empty() {
            s.push(' ');
            s.push_str(&acts.join(" "));
        }
        s
    }
}

/// What a ref names, the same on every thread: the top-level window, the element's runtime
/// id, its control type and name when the ref was made, and the desktop it is on
/// ([`crate::desktop::here_key`]: a hidden desktop's name, `real` or `ghost`).
#[derive(Clone, Debug, PartialEq)]
pub struct RefData {
    pub hwnd: isize,
    pub rid: Vec<i32>,
    pub ctype: i32,
    pub name: String,
    pub desk: String,
}

/// Where a ref points, with the element itself when this thread has it (an element can't
/// cross threads: each thread keeps its own).
#[derive(Clone)]
pub struct RefEntry {
    pub hwnd: isize,
    pub rid: Vec<i32>,
    pub ctype: i32,
    pub name: String,
    pub desk: String,
    pub el: Option<IUIAutomationElement>,
}

impl RefEntry {
    fn of(d: RefData, el: Option<IUIAutomationElement>) -> RefEntry {
        RefEntry {
            hwnd: d.hwnd,
            rid: d.rid,
            ctype: d.ctype,
            name: d.name,
            desk: d.desk,
            el,
        }
    }
}

const REF_KEEP: usize = 6000;

/// The process's refs: ONE counter for every desktop and thread, so `e12` names one element
/// wherever it is used. The command line keeps them in a file of the agent's between its
/// processes, numbered under a lock ([`Table::alloc`]): two calls at once never hand out one
/// number twice, nor jump over each other's.
#[derive(Default)]
struct Table {
    next: u64,
    map: HashMap<u64, RefData>,
    /// The command line's file (None: an MCP server's, kept in memory only).
    file: Option<std::path::PathBuf>,
    /// Held from this process's first new ref to its save.
    lock: Option<std::fs::File>,
    dirty: bool,
}

static TABLE: std::sync::Mutex<Option<Table>> = std::sync::Mutex::new(None);

fn table<T>(f: impl FnOnce(&mut Table) -> T) -> T {
    let mut g = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Table::default))
}

impl Table {
    /// What the file holds now (nothing when it can't be read).
    fn read(path: &std::path::Path) -> (u64, HashMap<u64, RefData>) {
        let mut map = HashMap::new();
        let Ok(text) = std::fs::read_to_string(path) else {
            return (0, map);
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return (0, map);
        };
        if let Some(m) = v["refs"].as_object() {
            for (k, e) in m {
                let (Ok(id), Some(h)) = (k.parse::<u64>(), e["h"].as_i64()) else {
                    continue;
                };
                let rid = e["r"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_i64().map(|i| i as i32))
                            .collect()
                    })
                    .unwrap_or_default();
                map.insert(
                    id,
                    RefData {
                        hwnd: h as isize,
                        rid,
                        ctype: e["t"].as_i64().unwrap_or(0) as i32,
                        name: e["n"].as_str().unwrap_or("").to_string(),
                        desk: e["d"].as_str().unwrap_or("").to_string(),
                    },
                );
            }
        }
        (v["next"].as_u64().unwrap_or(0), map)
    }

    /// A new number for `d`. A file-backed table is locked first and read again under the lock
    /// (another process may have handed out numbers since this one loaded it).
    fn alloc(&mut self, d: RefData) -> u64 {
        if let Some(path) = self.file.clone()
            && self.lock.is_none()
        {
            if let Some(f) = open_lock(&path.with_extension("lock"))
                && f.lock().is_ok()
            {
                self.lock = Some(f);
            }
            let (next, map) = Self::read(&path);
            self.next = self.next.max(next);
            for (k, v) in map {
                self.map.entry(k).or_insert(v);
            }
        }
        self.next += 1;
        let id = self.next;
        self.map.insert(id, d);
        if self.map.len() > REF_KEEP {
            let cut = self.next.saturating_sub(REF_KEEP as u64);
            self.map.retain(|k, _| *k > cut);
        }
        self.dirty = true;
        id
    }

    /// Write the file (whole, then put in place, so a reader never sees half of it) and let
    /// the lock go.
    fn save(&mut self) {
        if let Some(path) = &self.file
            && self.dirty
        {
            let mut m = serde_json::Map::new();
            for (k, e) in &self.map {
                m.insert(
                    k.to_string(),
                    serde_json::json!({"h": e.hwnd, "r": e.rid, "t": e.ctype, "n": e.name, "d": e.desk}),
                );
            }
            let v = serde_json::json!({"next": self.next, "refs": m});
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&tmp, v.to_string()).is_ok() && std::fs::rename(&tmp, path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            self.dirty = false;
        }
        if let Some(f) = self.lock.take() {
            let _ = f.unlock();
        }
    }
}

/// The refs file's lock file, opened to be deleted as its last handle closes: no `.lock` file
/// stays in the temp folder once no caller holds it. Every opener shares delete, so a second
/// caller opens it while the first holds it and waits at its lock. Between the last close and
/// the deletion an open is refused (delete pending): tried again briefly.
fn open_lock(path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_DELETE_ON_CLOSE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    for _ in 0..50 {
        match std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0 | FILE_SHARE_DELETE.0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(path)
        {
            Ok(f) => return Some(f),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            Err(_) => return None,
        }
    }
    None
}

/// The ref named `r` ("e12" or "12"), wherever it was made.
pub fn ref_data(r: &str) -> Option<RefData> {
    let n = ref_number(r)?;
    table(|t| t.map.get(&n).cloned())
}

fn ref_number(r: &str) -> Option<u64> {
    r.trim().trim_start_matches(['e', 'E']).parse().ok()
}

/// The command line's refs file: one per agent, every desktop's refs in it.
fn refs_file() -> std::path::PathBuf {
    std::env::temp_dir()
        .join(crate::ext::brand().temp(&format!("refs-{}.json", crate::desktop::agent_id())))
}

/// This thread's refs: the process's ([`Table`]) as this thread has met them, with the
/// elements it holds.
#[derive(Default)]
pub struct Refs {
    pub map: HashMap<u64, RefEntry>,
}

impl Refs {
    pub fn add(&mut self, hwnd: isize, n: &Node) -> String {
        let d = RefData {
            hwnd,
            rid: n.rid.clone(),
            ctype: n.ctype,
            name: n.name.clone(),
            desk: crate::desktop::here_key(),
        };
        let id = table(|t| t.alloc(d.clone()));
        self.map.insert(id, RefEntry::of(d, Some(n.el.clone())));
        if self.map.len() > REF_KEEP {
            let cut = id.saturating_sub(REF_KEEP as u64);
            self.map.retain(|k, _| *k > cut);
        }
        format!("e{id}")
    }
    /// Let go of every element the refs hold (a ref is found again by its runtime id when it
    /// is next used). Before a close: an app whose elements a client still holds may wait for
    /// it to let go before it ends (Edge stayed up its whole 4 s, then was ended; let go, it
    /// ended in 0.3 s, measured).
    pub fn release(&mut self) {
        for e in self.map.values_mut() {
            e.el = None;
        }
    }

    pub fn get(&self, r: &str) -> Option<&RefEntry> {
        self.map.get(&ref_number(r)?)
    }
    /// Take ref `r` from the process's table into this thread's (a ref made on another of
    /// this desktop's threads, or by an earlier command line call).
    pub fn import(&mut self, r: &str) {
        let Some(n) = ref_number(r) else { return };
        if self.map.contains_key(&n) {
            return;
        }
        if let Some(d) = table(|t| t.map.get(&n).cloned()) {
            self.map.insert(n, RefEntry::of(d, None));
        }
    }
    /// The command line's refs from earlier runs (handles, runtime ids, names: nothing more).
    /// Loaded once per process; the counter is read again under the lock before a new ref.
    pub fn load() -> Refs {
        let path = refs_file();
        table(|t| {
            if t.file.is_none() {
                let (next, map) = Table::read(&path);
                t.next = t.next.max(next);
                for (k, v) in map {
                    t.map.entry(k).or_insert(v);
                }
                t.file = Some(path);
            }
        });
        Refs::default()
    }
    /// Write the command line's refs and let its lock go (an MCP server keeps them in memory).
    pub fn save(&self) {
        table(Table::save);
    }
}

/// Whether `kids` of `parent` are a window's message and its buttons: a window, dialog or pane
/// that holds a button.
fn says_beside_buttons(parent: &Node, kids: &[Node]) -> bool {
    matches!(
        type_name(parent.ctype),
        "Window" | "Pane" | "Group" | "Custom"
    ) && kids.iter().any(|k| type_name(k.ctype) == "Button")
}

/// What a web page says an element is, beyond its control type.
const PAGE_PROPS: &[UIA_PROPERTY_ID] = &[UIA_AriaRolePropertyId, UIA_HeadingLevelPropertyId];

/// Where an element of a browser window is ([`Uia::page_of_checked`]).
pub enum PageOf {
    /// In a page at this address ("" for a page with no address).
    Page(String),
    /// In the browser's own frame (its tab strip, title bar, menus), in no page.
    Frame,
    /// It can't be told.
    Unknown,
}

/// One element of a page walk ([`Uia::page`]): how deep it sits under the walk's root, its
/// ARIA role (Chromium fills it in for plain HTML too) and its heading level (1-9, 0 = none).
pub struct PageNode {
    pub depth: usize,
    pub node: Node,
    pub role: String,
    pub level: u8,
}

/// The most elements one page walk takes (a results page is 2,000 to 4,000).
pub const PAGE_MAX: usize = 25_000;

/// Ask for the focus (`focus`: whether the ask went through) and wait up to `wait` for it to be
/// there (`holds`); once more when it is not. A browser moves its focus a moment after the ask.
pub fn focus_taken(
    focus: &mut dyn FnMut() -> bool,
    holds: &mut dyn FnMut() -> bool,
    wait: std::time::Duration,
) -> bool {
    for _ in 0..2 {
        let asked = focus();
        let until = std::time::Instant::now() + wait;
        loop {
            if holds() {
                return true;
            }
            if !asked || std::time::Instant::now() >= until {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    false
}

pub struct Uia {
    pub a: IUIAutomation,
    req_tree: IUIAutomationCacheRequest,
    req_elem: IUIAutomationCacheRequest,
    /// A whole page in one cross-process call, and the same a level at a time.
    req_page: IUIAutomationCacheRequest,
    req_page_kids: IUIAutomationCacheRequest,
    control_view: IUIAutomationCondition,
    /// Chromium windows that showed no page through a whole wait.
    empty_pages: std::cell::RefCell<std::collections::HashSet<isize>>,
}

fn err(e: windows::core::Error) -> String {
    let code = e.code().0 as u32;
    match code {
        // UIA_E_ELEMENTNOTENABLED
        0x8004_0200 => "it is disabled".into(),
        // UIA_E_ELEMENTNOTAVAILABLE; RPC_E_DISCONNECTED, RPC_S_SERVER_UNAVAILABLE: its app went
        0x8004_0201 | 0x8001_0108 | 0x8007_06BA => {
            "the element is gone (the window changed or closed): read the tree again".into()
        }
        // UIA_E_NOCLICKABLEPOINT
        0x8004_0202 => "no clickable point (off-screen or covered): try scroll_into_view".into(),
        // UIA_E_NOTSUPPORTED
        0x8004_0204 => "it doesn't support that".into(),
        // UIA_E_INVALIDOPERATION
        0x8013_1509 => "it can't do that in the state it is in now".into(),
        // UIA_E_TIMEOUT
        0x8013_1505 => "the app didn't answer in time (busy or hung)".into(),
        0x8007_0005 => {
            format!(
                "access denied: the window runs as administrator ({} runs as you)",
                crate::ext::brand().program
            )
        }
        _ => format!("{} (0x{code:08X})", e.message()),
    }
}

/// Whether an error of [`Uia::resolve`] or of a read says the element has left (it is gone, its
/// window closed, another item stands in its place): not a timeout, an access denied or any
/// other failure to ask.
pub fn means_gone(e: &str) -> bool {
    e.starts_with("the element is gone")
        || e.starts_with("that element is gone")
        || e.starts_with("the window that element was in has closed")
        || e.starts_with("the element changed since")
}

/// The most items one walk of a list's items takes ([`Uia::walk_items`]).
const ITEM_WALK_MAX: usize = 20_000;

/// How well an element's name and AutomationId match a search (both asked for in lower case):
/// None when either asked for doesn't match. A name the same scores above one that starts
/// with the words, above one that holds them.
fn match_score(nq: Option<&str>, aq: Option<&str>, name: &str, aid: &str) -> Option<u32> {
    let mut score = 1u32;
    if let Some(nq) = nq {
        let nl = name.to_lowercase();
        if nl == nq {
            score += 100;
        } else if nl.starts_with(nq) {
            score += 60;
        } else if nl.contains(nq) {
            score += 30;
        } else {
            return None;
        }
    }
    if let Some(aq) = aq {
        let al = aid.to_lowercase();
        if al == aq {
            score += 50;
        } else if !al.contains(aq) {
            return None;
        }
    }
    Some(score)
}

impl Uia {
    pub fn new() -> Result<Uia, String> {
        // SAFETY: in-process COM objects on a thread in the MTA (util::process_setup).
        unsafe {
            let a: IUIAutomation =
                match CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) {
                    Ok(a) => a,
                    Err(_) => {
                        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).map_err(err)?
                    }
                };
            if let Ok(a2) = a.cast::<IUIAutomation2>() {
                let _ = a2.SetConnectionTimeout(2500);
                let _ = a2.SetTransactionTimeout(4000);
                // no pattern call focuses its element first: that step waits about 2 s for a
                // foreground change on a hidden desktop, and on the owner's desktop presses a
                // key (virtual key 0xB9) to win the foreground and brings the window to the
                // front. `act action=focus` still focuses when asked
                let _ = a2.SetAutoSetFocus(false);
            }
            let control_view = a.ControlViewCondition().map_err(err)?;
            let mk = |scope: TreeScope| -> Result<IUIAutomationCacheRequest, String> {
                let r = a.CreateCacheRequest().map_err(err)?;
                for p in PROPS {
                    r.AddProperty(*p).map_err(err)?;
                }
                r.SetTreeScope(scope).map_err(err)?;
                r.SetTreeFilter(&control_view).map_err(err)?;
                Ok(r)
            };
            let req_tree = mk(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
            let req_elem = mk(TreeScope_Element)?;
            let page = |scope: TreeScope| -> Result<IUIAutomationCacheRequest, String> {
                let r = mk(scope)?;
                for p in PAGE_PROPS {
                    r.AddProperty(*p).map_err(err)?;
                }
                Ok(r)
            };
            let req_page = page(TreeScope_Subtree)?;
            let req_page_kids = page(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
            Ok(Uia {
                a,
                req_tree,
                req_elem,
                req_page,
                req_page_kids,
                control_view,
                empty_pages: Default::default(),
            })
        }
    }

    /// The window's own element, refused for a Qt window.
    pub fn window(&self, h: HWND) -> Result<IUIAutomationElement, String> {
        let cls = crate::win::class_of(h);
        if is_qt_class(&cls) {
            return Err(format!(
                "{cls} is a Qt window: UI Automation can crash Qt apps, so it is never read. Use ocr or screenshot"
            ));
        }
        // SAFETY: a UIA call bounded by the timeouts set in `new`.
        let el = unsafe { self.a.ElementFromHandle(h) }.map_err(err)?;
        // A Chromium window (Chrome, Edge, Electron, CEF apps: Steam, Discord) builds its
        // controls for UI Automation only after the first ask (a new Edge's first act found
        // nothing, its second the box), and destroys its render window (where they live) while
        // it is covered or minimized - by other windows or a screen saver. One with no page
        // under it is brought forward without focus and asked again for up to 3 s (Steam's
        // Properties read as one bare Window). A window that stayed empty through
        // one wait (about:blank) isn't waited on again.
        if crate::win::is_chromium(h)
            && !self.empty_pages.borrow().contains(&(h.0 as isize))
            && !self.has_page(&el)
        {
            crate::win::uncover(h);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(200));
                // SAFETY: as above.
                let again = unsafe { self.a.ElementFromHandle(h) }.map_err(err)?;
                if self.has_page(&again) {
                    return Ok(again);
                }
            }
            self.empty_pages.borrow_mut().insert(h.0 as isize);
        }
        Ok(el)
    }

    fn node(&self, el: &IUIAutomationElement) -> Result<Node, String> {
        // SAFETY: one cross-process read of the element's properties.
        let c = unsafe { el.BuildUpdatedCache(&self.req_elem) }.map_err(err)?;
        Ok(Node::read(c, true))
    }

    /// A Document with something in it, at any depth: a Chromium window's page is built.
    /// (Its first answer is an empty Document; a browser's page sits deeper than its frame.)
    fn has_page(&self, el: &IUIAutomationElement) -> bool {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let Ok(c) = self
                .a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_DocumentControlTypeId.0))
            else {
                return true;
            };
            match el.FindFirst(TreeScope_Descendants, &c) {
                Ok(doc) => self.children(&doc).is_ok_and(|k| !k.is_empty()),
                Err(_) => false,
            }
        }
    }

    fn children(&self, el: &IUIAutomationElement) -> Result<Vec<Node>, String> {
        // SAFETY: one cross-process read of the element and its children's properties.
        unsafe {
            let c = el.BuildUpdatedCache(&self.req_tree).map_err(err)?;
            let Ok(arr) = c.GetCachedChildren() else {
                return Ok(Vec::new());
            };
            let n = arr.Length().unwrap_or(0);
            let mut out = Vec::with_capacity(n.max(0) as usize);
            for i in 0..n {
                if let Ok(ch) = arr.GetElement(i) {
                    out.push(Node::read(ch, true));
                }
            }
            Ok(out)
        }
    }

    /// Every element under `root` in document order, for a page read (`reader.rs`). One
    /// cross-process call for the whole page where the app answers it in time (a shop's results
    /// page, about 3,000 elements: 0.3 s against 4 s a level at a time), else a level at a
    /// time. Private processes' elements are left out with what is under them. The bool: the
    /// walk stopped at [`PAGE_MAX`].
    pub fn page(
        &self,
        root: &IUIAutomationElement,
        private: &Private,
    ) -> Result<(Vec<PageNode>, bool), String> {
        // SAFETY: UIA calls bounded by its timeouts (raised for the one big read, put back after).
        let whole = unsafe {
            let a2 = self.a.cast::<IUIAutomation2>().ok();
            if let Some(a2) = &a2 {
                let _ = a2.SetTransactionTimeout(20_000);
            }
            let got = root.BuildUpdatedCache(&self.req_page);
            if let Some(a2) = &a2 {
                let _ = a2.SetTransactionTimeout(4000);
            }
            got.ok()
        };
        let by_level = whole.is_none();
        let top = match whole {
            Some(t) => t,
            // SAFETY: as above.
            None => unsafe { root.BuildUpdatedCache(&self.req_page_kids) }.map_err(err)?,
        };
        let mut out = Vec::new();
        let mut stack: Vec<(IUIAutomationElement, usize, bool)> = vec![(top, 0, true)];
        while let Some((el, depth, has_kids_cached)) = stack.pop() {
            if out.len() >= PAGE_MAX {
                return Ok((out, true));
            }
            // SAFETY: cached reads of an element this walk was handed.
            let (role, level) = unsafe {
                let role = match el
                    .GetCachedPropertyValue(UIA_AriaRolePropertyId)
                    .map(decode)
                {
                    Ok(Prop::Str(s)) => s,
                    _ => String::new(),
                };
                let level = match el
                    .GetCachedPropertyValue(UIA_HeadingLevelPropertyId)
                    .map(decode)
                {
                    // HeadingLevel1 is 80051, HeadingLevel_None 80050
                    Ok(Prop::Int(i)) if (80051..=80059).contains(&i) => (i - 80050) as u8,
                    _ => 0,
                };
                (role, level)
            };
            let node = Node::read(el.clone(), true);
            if private.has(node.pid) {
                continue;
            }
            // SAFETY: the children cached with this element, or (a level at a time) read now.
            let kids = unsafe {
                let holder = if has_kids_cached {
                    Some(el.clone())
                } else {
                    el.BuildUpdatedCache(&self.req_page_kids).ok()
                };
                let mut v = Vec::new();
                if let Some(h) = holder
                    && let Ok(arr) = h.GetCachedChildren()
                {
                    for i in 0..arr.Length().unwrap_or(0) {
                        if let Ok(k) = arr.GetElement(i) {
                            v.push(k);
                        }
                    }
                }
                v
            };
            out.push(PageNode {
                depth,
                node,
                role,
                level,
            });
            for k in kids.into_iter().rev() {
                stack.push((k, depth + 1, !by_level));
            }
        }
        Ok((out, false))
    }

    /// The page a browser window shows: the Document that fills `place` (where the window
    /// draws its page, `win::page_rect`), or the largest one when that is not known. A frame
    /// inside a page is a Document too (an ad, a tracking picture: while a shop's page was
    /// still loading, its only Document was a 100 px GIF, read as the page): one
    /// that doesn't cover most of the page's place is not the page, and None says "not yet".
    pub fn page_doc(&self, win: &IUIAutomationElement, place: Option<Rect>) -> Option<Node> {
        let area = |r: Rect| i64::from(r.w().max(0)) * i64::from(r.h().max(0));
        let place = place.filter(|p| !p.empty());
        // the page comes before the frames inside it: the first Document is nearly always it,
        // and finding it doesn't walk the page (asking for every Document does: 1 s on a
        // shop's product page, at every look of a wait)
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        let first = unsafe {
            self.a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_DocumentControlTypeId.0))
                .and_then(|c| win.FindFirstBuildCache(TreeScope_Descendants, &c, &self.req_elem))
                .ok()
                .map(|el| Node::read(el, true))
        };
        // a docked pane of the browser's developer tools is a Document too: never the page; nor
        // is the browser's own window drawn as a document (Firefox's, Vivaldi's)
        let tools = |n: &Node| {
            n.value
                .as_deref()
                .is_some_and(|v| crate::gate::devtools_url(v) || crate::gate::browser_ui_doc(v))
        };
        if let (Some(n), Some(p)) = (&first, place)
            && !tools(n)
            && !n.offscreen
            && area(n.rect.intersect(&p)) * 10 >= area(p) * 6
        {
            return first;
        }
        let docs = self
            .find(
                win,
                &Private::default(),
                None,
                Some(UIA_DocumentControlTypeId.0),
                None,
                None,
                false,
                64,
            )
            .ok()?;
        let docs = shown_first(docs.into_iter().filter(|n| !tools(n)).collect()).into_iter();
        match place {
            Some(p) => docs
                .filter(|n| area(n.rect.intersect(&p)) * 10 >= area(p) * 6)
                .max_by_key(|n| area(n.rect.intersect(&p))),
            None => docs
                .filter(|n| !n.rect.empty())
                .max_by_key(|n| area(n.rect)),
        }
    }

    /// The address of the page browser window `top` shows (`win`: its element), as `web read`
    /// takes it: its page Document's value (Firefox: the largest Document that is not its own
    /// interface, `gate::shown_page`). None when no page is there yet.
    pub fn shown_page_address(&self, win: &IUIAutomationElement, top: HWND) -> Option<String> {
        if crate::win::class_of(top) != "MozillaWindowClass" {
            return self
                .page_doc(win, crate::win::page_rect(top))
                .and_then(|d| d.value);
        }
        // Firefox's own window is a Document too (chrome://browser/...)
        let docs = self
            .find(
                win,
                &Private::default(),
                None,
                Some(UIA_DocumentControlTypeId.0),
                None,
                None,
                false,
                64,
            )
            .unwrap_or_default();
        // a tab not shown keeps its Document, said to be off the screen
        let found: Vec<(String, i64)> = shown_first(docs)
            .into_iter()
            .filter_map(|d| {
                let area = i64::from(d.rect.w().max(0)) * i64::from(d.rect.h().max(0));
                d.value.map(|v| (v, area))
            })
            .collect();
        crate::gate::shown_page(&found)
    }

    /// The addresses browser window `top` (`win`: its element) shows: its page's, and its
    /// address bar's (a page on its way there). Empty ones are left out: none at all is a
    /// window that can't be told (`gate::lent_window_walls`).
    pub fn shown_addresses(&self, win: &IUIAutomationElement, top: HWND) -> Vec<String> {
        let bar = self
            .address_bar(win)
            .and_then(|b| self.current(&b).ok())
            .and_then(|n| n.value);
        [self.shown_page_address(win, top), bar]
            .into_iter()
            .flatten()
            .filter(|a| !a.trim().is_empty())
            .collect()
    }

    /// Whether a Firefox window is still loading its page: its Stop button shows in place of
    /// Reload until the page has loaded, pictures and all (Firefox's page says no `busy`;
    /// Chromium's says it till then: a page with an 8 s picture was taken at 2.3 s in Firefox,
    /// at 10 s in Edge). Looked for in its navigation bar, which comes before the page in the
    /// window: never a walk of the page.
    pub fn gecko_loading(&self, win: &IUIAutomationElement) -> bool {
        let by_id = |id: &str| {
            // SAFETY: a condition made from a string, owned for the call.
            unsafe {
                self.a
                    .CreatePropertyCondition(
                        UIA_AutomationIdPropertyId,
                        &VARIANT::from(BSTR::from(id)),
                    )
                    .ok()
            }
        };
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            by_id("nav-bar")
                .and_then(|c| win.FindFirst(TreeScope_Descendants, &c).ok())
                .zip(by_id("stop-button"))
                .is_some_and(|(nav, c)| nav.FindFirst(TreeScope_Descendants, &c).is_ok())
        }
    }

    /// Whether a page's Document says it is still loading (ARIA `busy`).
    pub fn busy(&self, doc: &IUIAutomationElement) -> bool {
        // SAFETY: one current property read.
        match unsafe { doc.GetCurrentPropertyValue(UIA_AriaPropertiesPropertyId) }.map(decode) {
            Ok(Prop::Str(s)) => s.to_ascii_lowercase().contains("busy=true"),
            _ => false,
        }
    }

    /// A browser's address bar, by what is the same in every language: Chromium's Edit of class
    /// `OmniboxViewViews`, Firefox's box with the automation id `urlbar-input` (`urlbar` in
    /// older ones): an Edit, a ComboBox since Firefox 13x (the Group around it shares the
    /// older id and is no bar).
    pub fn address_bar(&self, win: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let edit = self
                .a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_EditControlTypeId.0))
                .ok()?;
            let combo = self
                .a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_ComboBoxControlTypeId.0))
                .ok()?;
            let class = self
                .a
                .CreatePropertyCondition(
                    UIA_ClassNamePropertyId,
                    &VARIANT::from(BSTR::from("OmniboxViewViews")),
                )
                .ok()?;
            let omnibox = self.a.CreateAndCondition(&edit, &class).ok()?;
            let ids = ["urlbar-input", "urlbar"].map(|id| {
                self.a
                    .CreatePropertyCondition(
                        UIA_AutomationIdPropertyId,
                        &VARIANT::from(BSTR::from(id)),
                    )
                    .ok()
            });
            let mut id_any = None;
            for id in ids.into_iter().flatten() {
                id_any = Some(match id_any {
                    None => id,
                    Some(a) => self.a.CreateOrCondition(&a, &id).ok()?,
                });
            }
            let boxes = self.a.CreateOrCondition(&edit, &combo).ok()?;
            let urlbar = self.a.CreateAndCondition(&boxes, &id_any?).ok()?;
            let both = self.a.CreateOrCondition(&omnibox, &urlbar).ok()?;
            let bar = win.FindFirst(TreeScope_Descendants, &both).ok()?;
            // a page's own box with that id is no address bar: the bar is the frame's
            self.page_of(&bar).is_none().then_some(bar)
        }
    }

    /// A browser window's tabs: the TabItems above its page (a page's own tabs sit inside it).
    pub fn browser_tabs(&self, win: &IUIAutomationElement, page_top: i32) -> Vec<Node> {
        self.find(
            win,
            &Private::default(),
            None,
            Some(UIA_TabItemControlTypeId.0),
            None,
            None,
            false,
            200,
        )
        .unwrap_or_default()
        .into_iter()
        .filter(|n| !n.rect.empty() && n.rect.b <= page_top + 4)
        .collect()
    }

    /// The first button under an element (a browser tab's Close).
    pub fn first_button(&self, el: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let c = self
                .a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_ButtonControlTypeId.0))
                .ok()?;
            el.FindFirst(TreeScope_Descendants, &c).ok()
        }
    }

    /// Scroll a page to its end (what loads the next part of an endless list).
    pub fn scroll_to_end(&self, doc: &IUIAutomationElement) -> Result<(), String> {
        // SAFETY: a pattern call on a live element.
        unsafe {
            let p = doc
                .GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                .map_err(|_| "the page doesn't scroll".to_string())?;
            p.SetScrollPercent(UIA_ScrollPatternNoScroll, 100.0)
                .map_err(err)
        }
    }

    /// The element at a screen point and up to three of its parents, nearest first.
    pub fn at_point(&self, x: i32, y: i32) -> Vec<Node> {
        let mut out = Vec::new();
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let pt = windows::Win32::Foundation::POINT { x, y };
            let Ok(mut el) = self.a.ElementFromPointBuildCache(pt, &self.req_elem) else {
                return out;
            };
            let walker = self.a.ControlViewWalker().ok();
            for _ in 0..4 {
                out.push(Node::read(el.clone(), true));
                let Some(up) = walker
                    .as_ref()
                    .and_then(|w| w.GetParentElementBuildCache(&el, &self.req_elem).ok())
                else {
                    break;
                };
                el = up;
            }
        }
        out
    }

    /// The tree under `root` as indented lines with refs. Noise wrappers are folded (their
    /// children shown in their place), off-screen subtrees skipped unless asked.
    #[allow(clippy::too_many_arguments)]
    pub fn tree(
        &self,
        hwnd: isize,
        root: &IUIAutomationElement,
        private: &Private,
        refs: &mut Refs,
        max_depth: usize,
        max_nodes: usize,
        offscreen: bool,
        interactive_only: bool,
    ) -> Result<(Vec<String>, usize, usize), String> {
        let top = self.node(root)?;
        let mut lines = vec![format!("{} {}", refs.add(hwnd, &top), top.line())];
        let (mut shown, mut skipped) = (1usize, 0usize);
        let mut stack: Vec<(IUIAutomationElement, usize)> = vec![(root.clone(), 1)];
        // depth-first, children in order: a stack of pending child lists
        // (nodes, next index, depth, whether they speak: a dialog's message beside its buttons)
        let mut pending: Vec<(Vec<Node>, usize, usize, bool)> = Vec::new();
        if let Some((el, d)) = stack.pop() {
            let kids = self.children(&el)?;
            if top.item_container
                && let Some(note) = self.items_note(&top, &kids, offscreen)
            {
                lines[0].push(' ');
                lines[0].push_str(&note);
            }
            let speaks = says_beside_buttons(&top, &kids);
            pending.push((kids, 0, d, speaks));
        }
        while let Some((nodes, i, depth, speaks)) = pending.last_mut() {
            if *i >= nodes.len() {
                pending.pop();
                continue;
            }
            let n = nodes[*i].clone();
            *i += 1;
            let depth = *depth;
            let speaks = *speaks;
            if private.has(n.pid) {
                skipped += 1;
                continue;
            }
            if n.offscreen && !offscreen {
                skipped += 1;
                continue;
            }
            if shown >= max_nodes {
                skipped += 1;
                continue;
            }
            // with interactive_only, the text a window shows beside its buttons stays (a
            // dialog's question: as built "Save changes?" was dropped and only Yes/No shown)
            let message = speaks && type_name(n.ctype) == "Text" && !n.name.trim().is_empty();
            let fold = (n.noise() && !message)
                || (interactive_only
                    && !n.interactive()
                    && !message
                    && !matches!(type_name(n.ctype), "Window" | "Document"));
            let child_depth = if fold { depth } else { depth + 1 };
            if !fold {
                let pad = "  ".repeat(depth.min(40));
                lines.push(format!("{pad}{} {}", refs.add(hwnd, &n), n.line()));
                shown += 1;
            }
            if depth < max_depth {
                let kids = self.children(&n.el).unwrap_or_default();
                if n.item_container
                    && let Some(note) = self.items_note(&n, &kids, offscreen)
                {
                    match lines.last_mut() {
                        // its own line, just written
                        Some(l) if !fold => {
                            l.push(' ');
                            l.push_str(&note);
                        }
                        _ => lines.push(format!("{}{note}", "  ".repeat(child_depth.min(40)))),
                    }
                }
                if !kids.is_empty() {
                    let speaks = says_beside_buttons(&n, &kids);
                    pending.push((kids, 0, child_depth, speaks))
                }
            }
        }
        Ok((lines, shown, skipped))
    }

    /// What a list that finds its items itself (`n`, its children `kids`) says when it holds
    /// more items than the tree lists: `(N of M shown: ...)`. None when every item is listed.
    fn items_note(&self, n: &Node, kids: &[Node], offscreen: bool) -> Option<String> {
        let shown = kids
            .iter()
            .filter(|k| is_item(k.ctype) && (offscreen || !k.offscreen))
            .count();
        let (total, all) = self.item_count(&n.el);
        (total > shown).then(|| {
            format!(
                "({shown} of {}{total} shown: find_elements name=... finds the rest)",
                if all { "" } else { "more than " }
            )
        })
    }

    /// Elements under `root` that match, front-loaded with the best matches.
    #[allow(clippy::too_many_arguments)]
    pub fn find(
        &self,
        root: &IUIAutomationElement,
        private: &Private,
        name: Option<&str>,
        ctype: Option<i32>,
        aid: Option<&str>,
        value: Option<&str>,
        interactive: bool,
        max: usize,
    ) -> Result<Vec<Node>, String> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        let arr = unsafe {
            let cond: IUIAutomationCondition = match ctype {
                Some(t) => {
                    let tc = self
                        .a
                        .CreatePropertyCondition(P_TYPE, &VARIANT::from(t))
                        .map_err(err)?;
                    self.a
                        .CreateAndCondition(&self.control_view, &tc)
                        .map_err(err)?
                }
                None => self.control_view.clone(),
            };
            root.FindAllBuildCache(TreeScope_Descendants, &cond, &self.req_elem)
                .map_err(err)?
        };
        let lower = |s: &str| s.to_lowercase();
        let (nq, aq, vq) = (name.map(lower), aid.map(lower), value.map(lower));
        let mut hits: Vec<(u32, Node)> = Vec::new();
        // SAFETY: reading the array UIA returned.
        let n = unsafe { arr.Length() }.unwrap_or(0);
        for i in 0..n {
            // SAFETY: an index inside the array.
            let Ok(el) = (unsafe { arr.GetElement(i) }) else {
                continue;
            };
            let node = Node::read(el, true);
            if private.has(node.pid) || (interactive && !node.interactive()) {
                continue;
            }
            let Some(mut score) = match_score(nq.as_deref(), aq.as_deref(), &node.name, &node.aid)
            else {
                continue;
            };
            if let Some(vq) = &vq
                && !node
                    .value
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(vq.as_str())
            {
                continue;
            }
            if !node.offscreen {
                score += 10;
            }
            if node.interactive() {
                score += 5;
            }
            hits.push((score, node));
        }
        hits.sort_by_key(|h| std::cmp::Reverse(h.0));
        Ok(hits.into_iter().take(max).map(|(_, n)| n).collect())
    }

    /// The lists, trees and grids under `root` that find their items themselves (ItemContainer
    /// pattern), less private processes'.
    fn item_containers(
        &self,
        root: &IUIAutomationElement,
        private: &Private,
    ) -> Vec<IUIAutomationElement> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let Ok(c) = self.a.CreatePropertyCondition(
                UIA_IsItemContainerPatternAvailablePropertyId,
                &VARIANT::from(true),
            ) else {
                return Vec::new();
            };
            let Ok(all) = root.FindAllBuildCache(TreeScope_Subtree, &c, &self.req_elem) else {
                return Vec::new();
            };
            (0..all.Length().unwrap_or(0))
                .filter_map(|i| all.GetElement(i).ok())
                .filter(|el| !private.has(Node::read(el.clone(), true).pid))
                .collect()
        }
    }

    /// Every item of a container with the ItemContainer pattern, the ones it holds now and the
    /// ones it builds only when shown, in order, until `each` says stop or the walk reaches
    /// [`ITEM_WALK_MAX`] items or `budget` (then false).
    fn walk_items(
        &self,
        container: &IUIAutomationElement,
        budget: std::time::Duration,
        mut each: impl FnMut(&IUIAutomationElement) -> bool,
    ) -> bool {
        let t0 = std::time::Instant::now();
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let Ok(ic) = container.GetCurrentPatternAs::<IUIAutomationItemContainerPattern>(
                UIA_ItemContainerPatternId,
            ) else {
                return true;
            };
            let mut after: Option<IUIAutomationElement> = None;
            for _ in 0..ITEM_WALK_MAX {
                if t0.elapsed() > budget {
                    return false;
                }
                // property 0 and an empty value: the next item, whatever it is
                let Ok(item) =
                    ic.FindItemByProperty(after.as_ref(), UIA_PROPERTY_ID(0), &VARIANT::default())
                else {
                    return true;
                };
                if !each(&item) {
                    return true;
                }
                after = Some(item);
            }
            false
        }
    }

    /// How many items a container with the ItemContainer pattern has, those it shows and those
    /// it would build when scrolled to; and whether that is all of them (false: the count is
    /// where a short walk stopped, there are more).
    pub fn item_count(&self, container: &IUIAutomationElement) -> (usize, bool) {
        let mut n = 0usize;
        let all = self.walk_items(container, std::time::Duration::from_millis(300), |_| {
            n += 1;
            true
        });
        (n, all)
    }

    /// Items of virtualized lists under `root` that a search of the tree can't see: WPF, WinUI
    /// and Explorer's items view (a file dialog, a folder's details) build only the rows they
    /// show, and a row scrolled out of view is in no tree. Each list that finds its items itself
    /// (ItemContainer pattern) is walked and its items matched by name and AutomationId as
    /// [`Uia::find`] matches them (`exact`: the name exactly, case and all); the best ones are
    /// realized (VirtualizedItem pattern: the list builds the row and scrolls to it) and read.
    /// At most `max`, at most 10: each one realized scrolls the list.
    #[allow(clippy::too_many_arguments)]
    pub fn find_virtual(
        &self,
        root: &IUIAutomationElement,
        private: &Private,
        name: Option<&str>,
        ctype: Option<i32>,
        aid: Option<&str>,
        interactive: bool,
        exact: bool,
        max: usize,
    ) -> Result<Vec<Node>, String> {
        if name.is_none() && aid.is_none() {
            return Ok(Vec::new());
        }
        let (nq, aq) = (name.map(str::to_lowercase), aid.map(str::to_lowercase));
        let mut hits: Vec<(u32, IUIAutomationElement)> = Vec::new();
        for c in self.item_containers(root, private) {
            self.walk_items(&c, std::time::Duration::from_secs(2), |item| {
                // SAFETY: property reads of an item (one the list holds or one it would build).
                let (n, id) = unsafe {
                    (
                        item.CurrentName()
                            .map(|b| b.to_string())
                            .unwrap_or_default(),
                        if aq.is_some() {
                            item.CurrentAutomationId()
                                .map(|b| b.to_string())
                                .unwrap_or_default()
                        } else {
                            String::new()
                        },
                    )
                };
                let score = if exact {
                    (name == Some(n.as_str())).then_some(200)
                } else {
                    match_score(nq.as_deref(), aq.as_deref(), &n, &id)
                };
                if let Some(s) = score {
                    hits.push((s, item.clone()));
                }
                true
            });
        }
        hits.sort_by_key(|h| std::cmp::Reverse(h.0));
        let mut out = Vec::new();
        for (_, el) in hits.into_iter().take(max.min(10)) {
            // SAFETY: a pattern call on the item, bounded by UIA's timeouts.
            unsafe {
                if let Ok(v) = el.GetCurrentPatternAs::<IUIAutomationVirtualizedItemPattern>(
                    UIA_VirtualizedItemPatternId,
                ) {
                    v.Realize().map_err(err)?;
                }
            }
            let n = self.node(&el)?;
            if private.has(n.pid)
                || (interactive && !n.interactive())
                || ctype.is_some_and(|t| t != n.ctype)
            {
                continue;
            }
            out.push(n);
        }
        Ok(out)
    }

    /// [`Uia::resolve`] for an action: an item of a virtualized list that went out of the list
    /// as it scrolled (its element is gone, a new one stands for it once shown again) is found
    /// again in its window by its exact name and type, and realized.
    pub fn resolve_item(&self, e: &RefEntry) -> Result<IUIAutomationElement, String> {
        let gone = match self.resolve(e) {
            Ok(el) => return Ok(el),
            Err(g) => g,
        };
        if !is_item(e.ctype) || e.name.is_empty() || !means_gone(&gone) {
            return Err(gone);
        }
        if !crate::win::is_window(HWND(e.hwnd as *mut _)) {
            return Err(gone);
        }
        let root = self.window(HWND(e.hwnd as *mut _))?;
        match self
            .find_virtual(
                &root,
                &Private::default(),
                Some(&e.name),
                Some(e.ctype),
                None,
                false,
                true,
                1,
            )?
            .into_iter()
            .next()
        {
            Some(n) => Ok(n.el),
            None => Err(gone),
        }
    }

    /// The live element a ref points to: the one kept from this session if it still answers,
    /// else found again under its window by runtime id.
    ///
    /// An element that still answers may be a DIFFERENT item: a classic list view's items are
    /// proxies by position, so after a re-sort a ref names another row (and opening a list item
    /// opens a file). Its name and runtime id are compared with the ones the ref was made with.
    pub fn resolve(&self, e: &RefEntry) -> Result<IUIAutomationElement, String> {
        // the name only of an item (a list's, a tree's, a grid's, a menu's, a tab's): those are
        // the proxies by position. A window's title, a document's, a button's caption change
        // with what they show and are still the same control
        let item = is_item(e.ctype);
        let same = |n: &Node| (!item || n.name == e.name) && (e.rid.is_empty() || n.rid == e.rid);
        const CHANGED: &str = "the element changed since that ref was made (another item is in its place, or it was renamed): read the tree again";
        if let Some(el) = &e.el
            && let Ok(n) = self.node(el)
            && n.pid != 0
        {
            return if same(&n) {
                Ok(el.clone())
            } else {
                Err(CHANGED.into())
            };
        }
        if !crate::win::is_window(HWND(e.hwnd as *mut _)) {
            return Err("the window that element was in has closed".into());
        }
        let root = self.window(HWND(e.hwnd as *mut _))?;
        if let Ok(n) = self.node(&root)
            && n.rid == e.rid
        {
            return if same(&n) {
                Ok(root)
            } else {
                Err(CHANGED.into())
            };
        }
        let cands = self.find(
            &root,
            &Private::default(),
            None,
            (e.ctype != 0).then_some(e.ctype),
            None,
            None,
            false,
            100_000,
        )?;
        match cands.into_iter().find(|n| n.rid == e.rid) {
            Some(n) if same(&n) => Ok(n.el),
            Some(_) => Err(CHANGED.into()),
            None => Err("that element is gone (the window changed): read the tree again".into()),
        }
    }

    pub fn current(&self, el: &IUIAutomationElement) -> Result<Node, String> {
        self.node(el)
    }

    /// The element with keyboard focus, if it is in a window that may be read.
    pub fn focused(&self) -> Option<Node> {
        // SAFETY: a UIA call bounded by the timeouts.
        let el = unsafe { self.a.GetFocusedElementBuildCache(&self.req_elem) }.ok()?;
        Some(Node::read(el, true))
    }

    /// The element of window `win` its keyboard focus is on. A browser's page keeps a focus of
    /// its own whether or not its window is in front (on a hidden desktop it never is, and
    /// [`Self::focused`] there is whatever the owner is typing into). A browser whose toolbar is
    /// a web view of its own (Chromium 156's WebUI toolbar: a Group in the frame, not a page)
    /// reports that view's root as focused whatever has the focus: it is passed over, so the
    /// page's own focus, after it in the tree, is the answer.
    pub fn focused_in(&self, win: &IUIAutomationElement) -> Option<Node> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let c = self
                .a
                .CreatePropertyCondition(UIA_HasKeyboardFocusPropertyId, &VARIANT::from(true))
                .ok()?;
            let first = Node::read(
                win.FindFirstBuildCache(TreeScope_Descendants, &c, &self.req_elem)
                    .ok()?,
                true,
            );
            if !self.toolbar_view(&first) {
                return Some(first);
            }
            // only then is every focused element asked for (a walk of the whole window)
            let all = win
                .FindAllBuildCache(TreeScope_Descendants, &c, &self.req_elem)
                .ok()?;
            let next = (0..all.Length().unwrap_or(0))
                .filter_map(|i| all.GetElement(i).ok())
                .map(|el| Node::read(el, true))
                .find(|f| !self.toolbar_view(f));
            Some(next.unwrap_or(first))
        }
    }

    /// Whether a focused element is the root of a web view of the browser's own toolbar
    /// (Chromium 156's WebUI toolbar): a Group with text, in no page ([`Self::focused_in`]).
    fn toolbar_view(&self, f: &Node) -> bool {
        f.ctype == UIA_GroupControlTypeId.0
            && f.has_text
            && matches!(self.page_of_checked(&f.el), PageOf::Frame)
    }

    /// Whether `inner` is `outer` or an element inside it (up the raw tree, 32 levels at most).
    pub fn within(&self, inner: &IUIAutomationElement, outer: &IUIAutomationElement) -> bool {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let Ok(walker) = self.a.RawViewWalker() else {
                return false;
            };
            let mut cur = inner.clone();
            for _ in 0..32 {
                if self
                    .a
                    .CompareElements(&cur, outer)
                    .is_ok_and(|same| same.as_bool())
                {
                    return true;
                }
                match walker.GetParentElement(&cur) {
                    Ok(p) => cur = p,
                    Err(_) => return false,
                }
            }
            false
        }
    }

    /// Give `el` the keyboard focus and see that window `root`'s focus is then on it (or inside
    /// it): keys posted afterwards go to whatever has the focus, so a focus that did not take
    /// must stop them. Asked twice ([`focus_taken`]).
    pub fn take_focus(&self, el: &IUIAutomationElement, root: &IUIAutomationElement) -> bool {
        focus_taken(
            &mut || self.act(el, "focus", &serde_json::json!({})).is_ok(),
            &mut || {
                self.focused_in(root)
                    .is_some_and(|f| self.within(&f.el, el))
            },
            std::time::Duration::from_millis(400),
        )
    }

    /// [`Self::take_focus`] through the element's accessible "take focus" only, never
    /// SetFocus: on the owner's desktop SetFocus wins the foreground with a key press. For a
    /// page's element in a window already in front.
    pub fn take_focus_quietly(
        &self,
        el: &IUIAutomationElement,
        root: &IUIAutomationElement,
    ) -> bool {
        focus_taken(
            &mut || {
                // SAFETY: a pattern call on a live element, bounded by UIA's timeouts.
                unsafe {
                    el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                        UIA_LegacyIAccessiblePatternId,
                    )
                    .is_ok_and(|p| p.Select(SELFLAG_TAKEFOCUS).is_ok())
                }
            },
            &mut || {
                self.focused_in(root)
                    .is_some_and(|f| self.within(&f.el, el))
            },
            std::time::Duration::from_millis(400),
        )
    }

    /// What tells a page's rich editor (a box a site's script runs: X's, Gmail's) from a plain
    /// `<input>` / `<textarea>`, as UI Automation shows it ([`types_into`]).
    pub fn editor_facts(&self, el: &IUIAutomationElement) -> Result<EditorFacts, String> {
        let n = self.current(el)?;
        // SAFETY: UIA calls on a live element, bounded by the timeouts set in `new`.
        let (children, aria, framework) = unsafe {
            let children = self
                .a
                .RawViewWalker()
                .ok()
                .and_then(|w| w.GetFirstChildElement(el).ok())
                .is_some();
            let aria = el
                .GetCurrentPropertyValue(UIA_AriaPropertiesPropertyId)
                .map(|v| v.to_string())
                .unwrap_or_default();
            let framework = el
                .GetCurrentPropertyValue(UIA_FrameworkIdPropertyId)
                .map(|v| v.to_string())
                .unwrap_or_default();
            (children, aria, framework)
        };
        Ok(EditorFacts {
            kind: type_name(n.ctype),
            editable: n.can_value && !n.readonly,
            password: n.password,
            text: n.has_text,
            children,
            multiline: aria
                .split(';')
                .any(|p| p.trim().eq_ignore_ascii_case("multiline=true")),
            lines_unknown: framework == "Gecko",
            empty: n.value.as_deref().is_none_or(|v| v.trim().is_empty()),
        })
    }

    /// Whether the keyboard focus is on `el` or inside it.
    pub fn holds_focus(&self, el: &IUIAutomationElement) -> bool {
        // SAFETY: UIA calls on live elements, bounded by the timeouts set in `new`.
        unsafe {
            let Ok(mut at) = self.a.GetFocusedElement() else {
                return false;
            };
            let Ok(walker) = self.a.RawViewWalker() else {
                return false;
            };
            for _ in 0..30 {
                if self
                    .a
                    .CompareElements(&at, el)
                    .is_ok_and(|same| same.as_bool())
                {
                    return true;
                }
                match walker.GetParentElement(&at) {
                    Ok(p) => at = p,
                    Err(_) => return false,
                }
            }
            false
        }
    }

    /// The address of the page (the nearest Document above it, its value) that holds `el`, and
    /// whether `el` is in a page at all: None for a browser's own frame (its tab strip, title
    /// bar, menus: in Firefox and Vivaldi a Document of the browser's own,
    /// `gate::browser_ui_doc`), Some("") for a page with no address.
    pub fn page_of(&self, el: &IUIAutomationElement) -> Option<String> {
        match self.page_of_checked(el) {
            PageOf::Page(v) => Some(v),
            PageOf::Frame | PageOf::Unknown => None,
        }
    }

    /// [`Self::page_of`], telling "in no page" from "can't be told" (a UI Automation call
    /// failed on the way up, or no Document or top came in 80 levels). Where it decides whether
    /// a press or typing may go on, "can't be told" is a no.
    pub fn page_of_checked(&self, el: &IUIAutomationElement) -> PageOf {
        // SAFETY: UIA calls on a live element, bounded by the timeouts set in `new`.
        unsafe {
            let (Ok(walker), Ok(top)) = (self.a.RawViewWalker(), self.a.GetRootElement()) else {
                return PageOf::Unknown;
            };
            let mut at = el.clone();
            for _ in 0..80 {
                let Ok(t) = at.CurrentControlType() else {
                    return PageOf::Unknown;
                };
                if t == UIA_DocumentControlTypeId {
                    let Ok(n) = self.current(&at) else {
                        return PageOf::Unknown;
                    };
                    let v = n.value.unwrap_or_default();
                    return if crate::gate::browser_ui_doc(&v) {
                        PageOf::Frame
                    } else {
                        PageOf::Page(v)
                    };
                }
                match walker.GetParentElement(&at) {
                    Ok(up) => at = up,
                    // no parent: the top (the desktop) was reached with no page on the way
                    Err(_) if self.a.CompareElements(&at, &top).is_ok_and(|s| s.as_bool()) => {
                        return PageOf::Frame;
                    }
                    Err(_) => return PageOf::Unknown,
                }
            }
            PageOf::Unknown
        }
    }

    /// Select the text of an editable element through its text pattern (no key is pressed):
    /// all of it (`all`), else none with the caret at its end.
    pub fn select_text(&self, el: &IUIAutomationElement, all: bool) -> Result<(), String> {
        // SAFETY: pattern calls on a live element, bounded by UIA's timeouts.
        unsafe {
            let tp: IUIAutomationTextPattern = el
                .GetCurrentPatternAs(UIA_TextPatternId)
                .map_err(|_| "it has no text to select (no text pattern)".to_string())?;
            let r = tp.DocumentRange().map_err(err)?;
            if !all {
                r.MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    &r,
                    TextPatternRangeEndpoint_End,
                )
                .map_err(err)?;
            }
            r.Select().map_err(err)
        }
    }

    /// Every named button, link and menu item under `win` with its access key as UI Automation
    /// gives it (`"Alt+b"`, "" for none), None where it could not be read: what an Alt+letter
    /// combo may press (gate.rs `access_key_spends`).
    pub fn access_keys(&self, win: &IUIAutomationElement) -> Vec<(String, Option<String>)> {
        let mut out = Vec::new();
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let cond =
                |t: UIA_CONTROLTYPE_ID| self.a.CreatePropertyCondition(P_TYPE, &VARIANT::from(t.0));
            let (Ok(b), Ok(l), Ok(m), Ok(s)) = (
                cond(UIA_ButtonControlTypeId),
                cond(UIA_HyperlinkControlTypeId),
                cond(UIA_MenuItemControlTypeId),
                cond(UIA_SplitButtonControlTypeId),
            ) else {
                return out;
            };
            let (Ok(bl), Ok(ms)) = (
                self.a.CreateOrCondition(&b, &l),
                self.a.CreateOrCondition(&m, &s),
            ) else {
                return out;
            };
            let Ok(any) = self.a.CreateOrCondition(&bl, &ms) else {
                return out;
            };
            let Ok(all) = win.FindAllBuildCache(TreeScope_Descendants, &any, &self.req_elem) else {
                return out;
            };
            for i in 0..all.Length().unwrap_or(0) {
                if let Ok(el) = all.GetElement(i) {
                    let key = el.CurrentAccessKey().ok().map(|k| k.to_string());
                    let n = Node::read(el, true);
                    if !n.name.is_empty() {
                        out.push((n.name, key));
                    }
                }
            }
        }
        out
    }

    /// The names of every button and link under `win` (what Enter in a form's box may press).
    pub fn press_names(&self, win: &IUIAutomationElement) -> Vec<String> {
        let mut out = Vec::new();
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let cond =
                |t: UIA_CONTROLTYPE_ID| self.a.CreatePropertyCondition(P_TYPE, &VARIANT::from(t.0));
            let (Ok(b), Ok(l)) = (
                cond(UIA_ButtonControlTypeId),
                cond(UIA_HyperlinkControlTypeId),
            ) else {
                return out;
            };
            let Ok(either) = self.a.CreateOrCondition(&b, &l) else {
                return out;
            };
            let Ok(all) = win.FindAllBuildCache(TreeScope_Descendants, &either, &self.req_elem)
            else {
                return out;
            };
            for i in 0..all.Length().unwrap_or(0) {
                if let Ok(el) = all.GetElement(i) {
                    let n = Node::read(el, true);
                    if !n.name.is_empty() {
                        out.push(n.name);
                    }
                }
            }
        }
        out
    }

    /// Do `action` on the element through its patterns. Returns what was done.
    ///
    /// No pattern call moves the focus first (UI Automation's auto-focus is off: [`Uia::new`]),
    /// on any desktop: with it on, each call waited about 2 s on a hidden desktop for a
    /// foreground change that never comes, and from a thread on the owner's desktop pressed a
    /// key (virtual key 0xB9) to win the foreground. Measured on Character Map, PowerShell ISE
    /// (WPF), Notepad (XAML) and a page in Edge: every call 0-180 ms with it off, none pressing
    /// a key. On a hidden desktop and for the ghost apps `focus` is given without UI
    /// Automation's SetFocus ([`Uia::focus_away`]), which still waits or presses that key. On
    /// the owner's desktop `focus` is SetFocus: asked for, it brings the window to the front.
    pub fn act(
        &self,
        el: &IUIAutomationElement,
        action: &str,
        a: &serde_json::Value,
    ) -> Result<String, String> {
        let n = self.node(el)?;
        let facts = Facts::of(&n);
        let away = crate::desktop::on_hidden() || crate::desktop::ghost();
        if action == "focus" && away {
            return self.focus_away(el, &facts);
        }
        if action == "open"
            && away
            && let Some(r) = self.open_classic_item(el, &n)
        {
            return r;
        }
        if let Some(v) = combo_choice(&n, action, a) {
            return self.choose(el, v);
        }
        patterns(el, &facts, action, a).map_err(|e| needs_focus(action, e))
    }

    /// `open` on an item of a classic list (a list box's, a list view's) away from the owner's
    /// desktop: a double-click posted to its list at the item. Its accessible default action
    /// is a double-click made with the real mouse, which can't reach a hidden desktop (it
    /// answered "opened" and the list heard nothing). None: not such an item.
    fn open_classic_item(
        &self,
        el: &IUIAutomationElement,
        n: &Node,
    ) -> Option<Result<String, String>> {
        // SAFETY: a property read of a live element.
        let own = unsafe { el.CurrentNativeWindowHandle() }
            .ok()
            .is_some_and(|h| !h.0.is_null());
        if own || n.rect.empty() || !is_item(n.ctype) {
            return None;
        }
        let host = host_window(&self.a, el)?;
        if !classic_holder(&crate::win::class_of(host)) {
            return None;
        }
        let (x, y) = n.rect.center();
        Some(
            crate::hinput::click(host, x, y, "left", 2)
                .map(|_| "opened (a double-click posted to its list)".into()),
        )
    }

    /// The names of the list items under `el`, in their order.
    fn item_names(&self, el: &IUIAutomationElement) -> Vec<String> {
        // SAFETY: UIA calls bounded by the timeouts set in `new`.
        unsafe {
            let Ok(c) = self
                .a
                .CreatePropertyCondition(P_TYPE, &VARIANT::from(UIA_ListItemControlTypeId.0))
            else {
                return Vec::new();
            };
            let Ok(all) = el.FindAllBuildCache(TreeScope_Descendants, &c, &self.req_elem) else {
                return Vec::new();
            };
            (0..all.Length().unwrap_or(0))
                .filter_map(|i| all.GetElement(i).ok())
                .map(|e| Node::read(e, true).name)
                .collect()
        }
    }

    /// Pick the choice named `v` of a combo box. A classic one is told with its own messages
    /// ([`combo_native`]: a list item's Select there changes the list, not the box). Any other:
    /// its list opened, its item of that name selected, the list closed again.
    fn choose(&self, el: &IUIAutomationElement, v: &str) -> Result<String, String> {
        if let Some(r) = combo_native(el, v, || self.item_names(el)) {
            return r;
        }
        let want = v.trim().to_lowercase();
        let pick = |list: Vec<Node>| {
            list.into_iter()
                .find(|n| n.name.trim().to_lowercase() == want)
        };
        let items = |u: &Uia| {
            u.find(
                el,
                &Private::default(),
                None,
                Some(UIA_ListItemControlTypeId.0),
                None,
                None,
                false,
                10_000,
            )
        };
        // SAFETY: pattern calls on a live element, bounded by UIA's timeouts.
        unsafe {
            let ec = el
                .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                    UIA_ExpandCollapsePatternId,
                )
                .ok();
            let opened = ec.as_ref().is_some_and(|p| p.Expand().is_ok());
            let item = pick(items(self)?);
            let done = match item {
                Some(it) => it
                    .el
                    .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                        UIA_SelectionItemPatternId,
                    )
                    .map_err(|_| format!("its choice {} can't be selected", q(v)))
                    .and_then(|p| p.Select().map_err(err))
                    .map(|_| format!("selected {}", q(v))),
                None => Err(format!("{} is not one of its choices", q(v))),
            };
            if opened && let Some(p) = &ec {
                let _ = p.Collapse();
            }
            done
        }
    }

    /// `focus` where UI Automation's SetFocus can't be used (a hidden desktop, the ghost apps):
    /// a control with a window of its own through its thread ([`focus_native`]); any other
    /// element through its accessible "take focus" (WPF, XAML and Chromium give it the focus at
    /// once). On a hidden desktop SetFocus is the last resort (about 2 s; a key it presses
    /// can't leave that desktop); for a ghost app it is never used (its key would reach the
    /// owner's window in front).
    fn focus_away(&self, el: &IUIAutomationElement, n: &Facts) -> Result<String, String> {
        // SAFETY: property reads and a pattern call on a live element, bounded by UIA's
        // timeouts.
        unsafe {
            if let Ok(h) = el.CurrentNativeWindowHandle()
                && !h.0.is_null()
            {
                return focus_native(h).map(|_| "focused".into());
            }
            // a classic control's item (a list box's): its accessible proxy waits on the
            // foreground too; its window takes the focus instead
            if let Some(h) = host_window(&self.a, el)
                && classic_holder(&crate::win::class_of(h))
            {
                return focus_native(h).map(|_| {
                    "focused (its list: an item of a classic list takes no focus of its own)".into()
                });
            }
            if let Ok(p) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                UIA_LegacyIAccessiblePatternId,
            ) && p.Select(SELFLAG_TAKEFOCUS).is_ok()
            {
                return Ok("focused".into());
            }
        }
        if crate::desktop::ghost() {
            return Err("it takes the focus only through the owner's window in front (not for a ghost app): act type / keys and input with window= post to it where it is".into());
        }
        patterns(el, n, "focus", &serde_json::Value::Null)
    }
}

/// Where choice `v` is in a classic combo box: `found` is its `CB_FINDSTRINGEXACT` answer
/// (-1: none). An owner-drawn combo without `CBS_HASSTRINGS` keeps no texts and that search
/// compared its items' data, so there the names UI Automation reads (`names`, in order) are
/// searched instead (as built such a combo answered that every choice was "not one of its
/// choices"). None: `v` is none of them.
fn combo_pick(
    style: u32,
    found: isize,
    v: &str,
    names: impl FnOnce() -> Vec<String>,
) -> Option<usize> {
    const CBS_OWNERDRAWFIXED: u32 = 0x0010;
    const CBS_OWNERDRAWVARIABLE: u32 = 0x0020;
    const CBS_HASSTRINGS: u32 = 0x0200;
    let no_texts =
        style & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE) != 0 && style & CBS_HASSTRINGS == 0;
    if no_texts {
        let want = v.trim().to_lowercase();
        return names().iter().position(|n| n.trim().to_lowercase() == want);
    }
    usize::try_from(found).ok()
}

/// A classic Win32 combo box's choice `v` picked with its own messages: `CB_SETCURSEL`, then
/// the `CBN_SELCHANGE` its window gets when a person picks one. `names`: its items' names as UI
/// Automation reads them ([`combo_pick`]). None: not a classic combo box.
fn combo_native(
    el: &IUIAutomationElement,
    v: &str,
    names: impl FnOnce() -> Vec<String>,
) -> Option<Result<String, String>> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetDlgCtrlID, GetParent, GetWindowLongW, PostMessageW, SMTO_ABORTIFHUNG,
        SendMessageTimeoutW, WM_COMMAND,
    };
    const CB_FINDSTRINGEXACT: u32 = 0x0158;
    const CB_SETCURSEL: u32 = 0x014E;
    const CBN_SELCHANGE: u32 = 1;
    // SAFETY: a property read of a live element.
    let h = unsafe { el.CurrentNativeWindowHandle() }.ok()?;
    if h.0.is_null() || !crate::win::class_of(h).eq_ignore_ascii_case("ComboBox") {
        return None;
    }
    // SAFETY: a plain read of a window's style.
    let style = unsafe { GetWindowLongW(h, GWL_STYLE) } as u32;
    let send = |msg: u32, w: usize, l: isize| -> Option<isize> {
        let mut out = 0usize;
        // SAFETY: a message to a window, bounded by its timeout; the system marshals the text
        // pointer of CB_FINDSTRINGEXACT.
        let ok = unsafe {
            SendMessageTimeoutW(
                h,
                msg,
                WPARAM(w),
                LPARAM(l),
                SMTO_ABORTIFHUNG,
                1500,
                Some(&mut out),
            )
        };
        (ok.0 != 0).then_some(out as isize)
    };
    let hung = || {
        Some(Err(
            "the app didn't answer in time (busy or hung)".to_string()
        ))
    };
    let w = crate::util::wide(v.trim());
    let Some(found) = send(CB_FINDSTRINGEXACT, usize::MAX, w.as_ptr() as isize) else {
        return hung();
    };
    let Some(i) = combo_pick(style, found, v, names) else {
        return Some(Err(format!("{} is not one of its choices", q(v))));
    };
    if send(CB_SETCURSEL, i, 0).is_none() {
        return hung();
    }
    // SAFETY: a WM_COMMAND to the combo box's parent, as the combo box itself sends it.
    unsafe {
        if let Ok(parent) = GetParent(h) {
            let id = GetDlgCtrlID(h) as u32 & 0xFFFF;
            let _ = PostMessageW(
                Some(parent),
                WM_COMMAND,
                WPARAM(((CBN_SELCHANGE << 16) | id) as usize),
                LPARAM(h.0 as isize),
            );
        }
    }
    Some(Ok(format!("selected {}", q(v))))
}

/// The choice to pick when `action` names one on a combo box: `select` with `value`, or
/// `set_value` on one whose value can't be written (a drop-down list).
fn combo_choice<'a>(n: &Node, action: &str, a: &'a serde_json::Value) -> Option<&'a str> {
    let writable = n.can_value && !n.readonly;
    (type_name(n.ctype) == "ComboBox"
        && (action == "select" || matches!(action, "set_value" | "set" | "fill") && !writable))
        .then(|| a.get("value").and_then(|v| v.as_str()))
        .flatten()
}

/// MSAA's SELFLAG_TAKEFOCUS: `LegacyIAccessible.Select` gives the element the focus in its app.
const SELFLAG_TAKEFOCUS: i32 = 1;

/// The nearest window that holds `el` (an item drawn inside a list box: the list box).
fn host_window(a: &IUIAutomation, el: &IUIAutomationElement) -> Option<HWND> {
    // SAFETY: UIA tree walks bounded by its timeouts.
    unsafe {
        let walker = a.RawViewWalker().ok()?;
        let mut at = walker.GetParentElement(el).ok()?;
        for _ in 0..8 {
            if let Ok(h) = at.CurrentNativeWindowHandle()
                && !h.0.is_null()
            {
                return Some(h);
            }
            at = walker.GetParentElement(&at).ok()?;
        }
        None
    }
}

/// A classic Win32 control that draws its items itself (a list box, a list or tree view, a
/// tab strip, a toolbar): its items have no window of their own.
fn classic_holder(class: &str) -> bool {
    let c = class.to_ascii_lowercase();
    matches!(
        c.as_str(),
        "listbox"
            | "combolbox"
            | "combobox"
            | "syslistview32"
            | "systreeview32"
            | "systabcontrol32"
            | "toolbarwindow32"
            | "sysheader32"
            | "msctls_statusbar32"
    )
}

/// A pattern call that failed, with what to do when the control may act only once it has the
/// focus (no action moves the focus by itself).
fn needs_focus(action: &str, e: String) -> String {
    let maybe = e.starts_with("it can't do that in the state") || e.contains("(0x");
    if maybe && action != "focus" && !matches!(action, "read" | "get_text" | "text") {
        format!("{e}. If it acts only once it has the focus: act action=focus first, then again")
    } else {
        e
    }
}

/// What the pattern calls need to know of an element.
#[derive(Clone)]
struct Facts {
    ctype: i32,
    password: bool,
    value: Option<String>,
    name: String,
}

impl Facts {
    fn of(n: &Node) -> Facts {
        Facts {
            ctype: n.ctype,
            password: n.password,
            value: n.value.clone(),
            name: n.name.clone(),
        }
    }
}

/// Give a control that has a window of its own the keyboard focus as its own thread would: this
/// thread's input state is joined to the control's thread for the call. No key is pressed and
/// no window comes to the front. The thread must be on the control's desktop.
fn focus_native(h: HWND) -> Result<(), String> {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_NULL,
    };
    // SAFETY: plain window calls on a handle; the input states are joined only for the call.
    unsafe {
        let theirs = GetWindowThreadProcessId(h, None);
        if theirs == 0 {
            return Err(
                "the element is gone (the window changed or closed): read the tree again".into(),
            );
        }
        // SetFocus waits on the control's thread: a hung app is said, not waited on
        if SendMessageTimeoutW(
            h,
            WM_NULL,
            Default::default(),
            Default::default(),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        )
        .0 == 0
        {
            return Err("the app didn't answer in time (busy or hung)".into());
        }
        let mine = GetCurrentThreadId();
        let joined = theirs != mine && AttachThreadInput(mine, theirs, true).as_bool();
        let _ = SetFocus(Some(h));
        let now = GetFocus();
        if joined {
            let _ = AttachThreadInput(mine, theirs, false);
        }
        if now == h {
            Ok(())
        } else {
            Err("it didn't take the focus".into())
        }
    }
}

/// `text` cut at `max` characters, saying so (as built a read cut at max_chars said nothing,
/// and a long document read as if it ended there).
pub fn cut_marked(text: &str, max: usize) -> String {
    let all = text.chars().count();
    if all <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n[cut at {max} of {all} characters (max_chars={max})]")
}

/// The pattern calls behind `act`.
fn patterns(
    el: &IUIAutomationElement,
    n: &Facts,
    action: &str,
    a: &serde_json::Value,
) -> Result<String, String> {
    // SAFETY: pattern calls on a live element, each bounded by UIA's timeouts.
    unsafe {
        macro_rules! pat {
            ($t:ty, $id:expr) => {
                el.GetCurrentPatternAs::<$t>($id).ok()
            };
        }
        // a click on a list's, a tree's or a grid's item selects it, as a click does: Invoke
        // there is a double-click (it opens the file, runs the entry). `open` does that. An
        // item that can't be selected (a list with nothing to select) is invoked, as a click
        // on it always was
        let row = matches!(type_name(n.ctype), "ListItem" | "TreeItem" | "DataItem");
        match action {
            "click" | "invoke" | "press" | "activate"
                if row
                    && let Some(p) = pat!(
                        IUIAutomationSelectionItemPattern,
                        UIA_SelectionItemPatternId
                    ) =>
            {
                match p.Select() {
                    Ok(()) => Ok("selected (open opens it)".into()),
                    Err(e) => match pat!(IUIAutomationInvokePattern, UIA_InvokePatternId) {
                        Some(i) => {
                            i.Invoke().map_err(err)?;
                            Ok("invoked (it can't be selected)".into())
                        }
                        None => Err(err(e)),
                    },
                }
            }
            "open" => {
                if let Some(p) = pat!(IUIAutomationInvokePattern, UIA_InvokePatternId) {
                    p.Invoke().map_err(err)?;
                    return Ok("opened (invoked)".into());
                }
                if let Some(p) = pat!(
                    IUIAutomationLegacyIAccessiblePattern,
                    UIA_LegacyIAccessiblePatternId
                ) && p.DoDefaultAction().is_ok()
                {
                    return Ok("opened (its default action)".into());
                }
                if let Some(p) = pat!(
                    IUIAutomationExpandCollapsePattern,
                    UIA_ExpandCollapsePatternId
                ) {
                    p.Expand().map_err(err)?;
                    return Ok("expanded".into());
                }
                Err("it has nothing that opens it (no Invoke or default action). Use input double_click on its centre".into())
            }
            "click" | "invoke" | "press" | "activate" => {
                if let Some(p) = pat!(IUIAutomationInvokePattern, UIA_InvokePatternId) {
                    p.Invoke().map_err(err)?;
                    return Ok("invoked".into());
                }
                if let Some(p) = pat!(IUIAutomationTogglePattern, UIA_TogglePatternId) {
                    p.Toggle().map_err(err)?;
                    return Ok("toggled".into());
                }
                if let Some(p) = pat!(
                    IUIAutomationSelectionItemPattern,
                    UIA_SelectionItemPatternId
                ) {
                    p.Select().map_err(err)?;
                    return Ok("selected".into());
                }
                if let Some(p) = pat!(
                    IUIAutomationExpandCollapsePattern,
                    UIA_ExpandCollapsePatternId
                ) {
                    if p.CurrentExpandCollapseState()
                        .map(|s| s == ExpandCollapseState_Collapsed)
                        .unwrap_or(true)
                    {
                        p.Expand().map_err(err)?;
                        return Ok("expanded".into());
                    }
                    p.Collapse().map_err(err)?;
                    return Ok("collapsed".into());
                }
                if let Some(p) = pat!(
                    IUIAutomationLegacyIAccessiblePattern,
                    UIA_LegacyIAccessiblePatternId
                ) && p.DoDefaultAction().is_ok()
                {
                    return Ok("did its default action".into());
                }
                Err("it has no click-like pattern (Invoke, Toggle, Select, Expand, default action). Use input click on its centre".into())
            }
            "toggle" => {
                let p = pat!(IUIAutomationTogglePattern, UIA_TogglePatternId)
                    .ok_or("it can't be toggled")?;
                p.Toggle().map_err(err)?;
                Ok("toggled".into())
            }
            "expand" | "collapse" => {
                let p = pat!(
                    IUIAutomationExpandCollapsePattern,
                    UIA_ExpandCollapsePatternId
                )
                .ok_or("it doesn't expand or collapse")?;
                if action == "expand" {
                    p.Expand()
                } else {
                    p.Collapse()
                }
                .map_err(err)?;
                Ok(if action == "expand" {
                    "expanded"
                } else {
                    "collapsed"
                }
                .into())
            }
            "select" => {
                let p = pat!(
                    IUIAutomationSelectionItemPattern,
                    UIA_SelectionItemPatternId
                )
                .ok_or("it can't be selected")?;
                p.Select().map_err(err)?;
                Ok("selected".into())
            }
            "set_value" | "set" | "fill" => {
                let v = a
                    .get("value")
                    .and_then(|v| v.as_str())
                    .ok_or("set_value: give value")?;
                let p = pat!(IUIAutomationValuePattern, UIA_ValuePatternId)
                    .ok_or("it has no editable value. Focus it and use input type")?;
                if p.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(false) {
                    return Err("its value is read-only".into());
                }
                p.SetValue(&BSTR::from(v)).map_err(err)?;
                Ok(format!("value set ({} characters)", v.chars().count()))
            }
            "focus" => {
                el.SetFocus().map_err(err)?;
                Ok("focused".into())
            }
            "scroll_into_view" | "show" => {
                // an item a virtualized list holds no row for is realized first: the list
                // builds it and scrolls to it
                let realized = match pat!(
                    IUIAutomationVirtualizedItemPattern,
                    UIA_VirtualizedItemPatternId
                ) {
                    Some(v) => {
                        v.Realize().map_err(err)?;
                        true
                    }
                    None => false,
                };
                match pat!(IUIAutomationScrollItemPattern, UIA_ScrollItemPatternId) {
                    Some(p) => {
                        p.ScrollIntoView().map_err(err)?;
                        Ok("scrolled into view".into())
                    }
                    None if realized => Ok("realized: the list scrolled to it".into()),
                    None => Err("it can't scroll itself into view".into()),
                }
            }
            "scroll" => {
                let p = pat!(IUIAutomationScrollPattern, UIA_ScrollPatternId)
                    .ok_or("it doesn't scroll (try its parent, or input scroll)")?;
                let dir = a
                    .get("direction")
                    .and_then(|v| v.as_str())
                    .unwrap_or("down");
                let big = a.get("amount").and_then(|v| v.as_str()) == Some("page");
                let (inc, dec) = if big {
                    (ScrollAmount_LargeIncrement, ScrollAmount_LargeDecrement)
                } else {
                    (ScrollAmount_SmallIncrement, ScrollAmount_SmallDecrement)
                };
                let none = ScrollAmount_NoAmount;
                let times = crate::util::arg_i64(a, "times").unwrap_or(1).clamp(1, 50);
                for _ in 0..times {
                    match dir {
                        "up" => p.Scroll(none, dec),
                        "left" => p.Scroll(dec, none),
                        "right" => p.Scroll(inc, none),
                        _ => p.Scroll(none, inc),
                    }
                    .map_err(err)?;
                }
                let v = p.CurrentVerticalScrollPercent().unwrap_or(-1.0);
                Ok(if v >= 0.0 {
                    format!("scrolled {dir}; now {v:.0}% down")
                } else {
                    format!("scrolled {dir}")
                })
            }
            "read" | "get_text" | "text" => {
                if n.password {
                    return Err("a password field is never read".into());
                }
                let max = crate::util::arg_i64(a, "max_chars")
                    .unwrap_or(20000)
                    .clamp(100, 200_000) as i32;
                let whole = if let Some(p) = pat!(IUIAutomationTextPattern, UIA_TextPatternId) {
                    let r = p.DocumentRange().map_err(err)?;
                    let t = r.GetText(max + 1).map_err(err)?.to_string();
                    if t.encode_utf16().count() <= max as usize {
                        return Ok(t);
                    }
                    // cut: how much there is, read once more whole
                    r.GetText(-1).map_err(err)?.to_string()
                } else if let Some(v) = n.value.clone() {
                    v
                } else {
                    n.name.clone()
                };
                Ok(cut_marked(&whole, max as usize))
            }
            "close" => {
                let p = pat!(IUIAutomationWindowPattern, UIA_WindowPatternId)
                    .ok_or("it isn't a window")?;
                p.Close().map_err(err)?;
                Ok("asked to close".into())
            }
            other => Err(format!(
                "action {other:?}: use click, open, toggle, expand, collapse, select, set_value, focus, scroll_into_view, scroll, read or close"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page's rich editor is typed into (its script hears each character); a plain box gets
    /// its value set (it hears that); a password box and the page itself are neither.
    #[test]
    fn a_rich_editor_is_typed_into_and_a_plain_box_is_set() {
        let f = |kind: &'static str, children: bool, multiline: bool, empty: bool| EditorFacts {
            kind,
            editable: true,
            password: false,
            text: true,
            children,
            multiline,
            lines_unknown: false,
            empty,
        };
        // X's post box, Gmail's body: a text box with paragraphs inside
        assert!(types_into(&f("Edit", true, true, false)));
        assert!(types_into(&f("Edit", true, false, false)));
        // an empty one that holds several lines (an empty <textarea> hears typing too)
        assert!(types_into(&f("Edit", false, true, true)));
        // an editable element that is no text box by type: contenteditable with no role
        assert!(types_into(&f("Group", false, false, true)));
        // a plain <input>, a <textarea> with text: their value is set
        assert!(!types_into(&f("Edit", false, false, true)));
        assert!(!types_into(&f("Edit", false, false, false)));
        assert!(!types_into(&f("Edit", false, true, false)));
        // Firefox doesn't say which box holds lines: an empty one is typed, one with text in it
        // as in any browser (a rich editor's text is elements inside it)
        let ff = |children: bool, empty: bool| EditorFacts {
            lines_unknown: true,
            ..f("Edit", children, false, empty)
        };
        assert!(types_into(&ff(false, true)));
        assert!(types_into(&ff(true, false)));
        assert!(!types_into(&ff(false, false)));
        // a password box never
        let mut pw = f("Edit", true, true, false);
        pw.password = true;
        assert!(!types_into(&pw));
        // the page itself (a Document whose value is its address, read-only)
        let mut page = f("Document", true, false, false);
        page.editable = false;
        assert!(!types_into(&page));
        // a combo box, a slider: never
        assert!(!types_into(&f("ComboBox", false, false, true)));
        assert!(!types_into(&f("Slider", false, false, true)));
    }

    /// Keys go only where the focus is seen to be: a refused ask, or an ask that went through
    /// with the focus left elsewhere, is a "no" after a second try; a late focus is a "yes".
    #[test]
    fn the_focus_is_taken_only_when_it_is_seen_there() {
        let wait = std::time::Duration::from_millis(5);
        let mut asks = 0;
        assert!(!focus_taken(
            &mut || {
                asks += 1;
                false
            },
            &mut || false,
            wait
        ));
        assert_eq!(asks, 2, "asked once more");
        let mut asks = 0;
        assert!(!focus_taken(
            &mut || {
                asks += 1;
                true
            },
            &mut || false,
            wait
        ));
        assert_eq!(asks, 2);
        // it arrives after the second ask
        let asks = std::cell::Cell::new(0);
        let ok = focus_taken(
            &mut || {
                asks.set(asks.get() + 1);
                true
            },
            &mut || asks.get() >= 2,
            wait,
        );
        assert!(ok && asks.get() == 2);
        // a refused ask with the focus already there is a yes
        assert!(focus_taken(&mut || false, &mut || true, wait));
    }

    #[test]
    fn control_type_names_both_ways() {
        assert_eq!(type_name(50000), "Button");
        assert_eq!(type_name(50040), "AppBar");
        assert_eq!(type_name(1), "Element");
        assert_eq!(type_id("button"), Some(50000));
        assert_eq!(type_id("Edit"), Some(50004));
        assert_eq!(type_id("nope"), None);
    }

    /// A read cut at max_chars says where it was cut and how much there is.
    #[test]
    fn a_cut_read_says_so() {
        assert_eq!(cut_marked("abc", 5), "abc");
        assert_eq!(
            cut_marked("abcdef", 4),
            "abcd\n[cut at 4 of 6 characters (max_chars=4)]"
        );
    }

    /// Gone, closed and changed are the element leaving; a hung app or a refusal is not.
    #[test]
    fn only_gone_closed_or_changed_mean_gone() {
        let code = |c: u32| {
            err(windows::core::Error::from_hresult(windows::core::HRESULT(
                c as i32,
            )))
        };
        assert!(means_gone(&code(0x8004_0201)));
        assert!(means_gone(&code(0x8001_0108)));
        assert!(means_gone("the window that element was in has closed"));
        assert!(means_gone(
            "that element is gone (the window changed): read the tree again"
        ));
        assert!(means_gone(
            "the element changed since that ref was made (another item is in its place, or it was renamed): read the tree again"
        ));
        assert!(!means_gone(&code(0x8013_1505)), "a timeout");
        assert!(!means_gone(&code(0x8007_0005)), "access denied");
        assert!(!means_gone(&code(0x8000_4005)));
        assert!(!means_gone(
            "Qt5QWindowIcon is a Qt window: UI Automation can crash Qt apps"
        ));
    }

    /// A classic combo box's choice by name: its own search where it keeps texts, the names UI
    /// Automation reads where it keeps none (an owner-drawn one without CBS_HASSTRINGS).
    #[test]
    fn a_combo_without_texts_is_searched_by_the_names_it_shows() {
        let names = || vec!["Red".to_string(), "Green".to_string()];
        const LIST: u32 = 0x0003; // CBS_DROPDOWNLIST
        const OWNER_DRAWN: u32 = LIST | 0x0010;
        assert_eq!(combo_pick(LIST, 1, "Green", names), Some(1));
        assert_eq!(combo_pick(LIST, -1, "Blue", names), None);
        // its own search compared item data: -1 for a choice it has
        assert_eq!(combo_pick(OWNER_DRAWN, -1, "green", names), Some(1));
        assert_eq!(combo_pick(OWNER_DRAWN, 0, "Blue", names), None);
        // owner-drawn with its texts kept: its own search stands, the names aren't read
        assert_eq!(
            combo_pick(OWNER_DRAWN | 0x0200, -1, "Green", || panic!("read")),
            None
        );
    }

    #[test]
    fn qt_classes() {
        assert!(is_qt_class("Qt5152QWindowIcon"));
        assert!(is_qt_class("Qt6111QWindow"));
        assert!(!is_qt_class("Chrome_WidgetWin_1"));
        assert!(!is_qt_class("Notepad"));
    }

    #[test]
    fn refs_count_up_and_survive_a_save() {
        let mut r = Refs::default();
        let d = RefData {
            hwnd: 7,
            rid: vec![42, 1, 2],
            ctype: 50000,
            name: "OK".into(),
            desk: "real".into(),
        };
        r.map.insert(41, RefEntry::of(d, None));
        assert!(r.get("e41").is_some() && r.get("41").is_some() && r.get("e40").is_none());
    }

    /// Two command line calls at once (two processes, each with the file as it loaded it)
    /// never hand out one number twice, and neither loses the other's refs: the counter is
    /// read again under the file's lock.
    #[test]
    fn two_callers_of_one_refs_file_never_share_a_number() {
        let dir = std::env::temp_dir().join(format!("clippy-refs-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("refs.json");
        let _ = std::fs::remove_file(&path);
        let d = |n: &str| RefData {
            hwnd: 1,
            rid: vec![1],
            ctype: 50000,
            name: n.into(),
            desk: "x".into(),
        };
        let open = || Table {
            file: Some(path.clone()),
            ..Default::default()
        };
        let (mut a, mut b) = (open(), open());
        let ea = a.alloc(d("a"));
        a.save();
        let eb = b.alloc(d("b"));
        b.save();
        assert_ne!(ea, eb, "one number given twice");
        let (next, map) = Table::read(&path);
        assert_eq!(next, eb.max(ea));
        assert_eq!(map.get(&ea).map(|r| r.name.as_str()), Some("a"));
        assert_eq!(map.get(&eb).map(|r| r.name.as_str()), Some("b"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two callers AT ONCE: while one holds the refs file (a number given, not yet saved), the
    /// other gets no number; it gets the next one once the first has saved. Without the lock
    /// both read the file before either saved and gave out one number twice.
    #[test]
    fn a_second_caller_waits_for_the_refs_file_while_the_first_holds_it() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("clippy-refs-lock-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("refs.json");
        let _ = std::fs::remove_file(&path);
        let d = |n: &str| RefData {
            hwnd: 1,
            rid: vec![1],
            ctype: 50000,
            name: n.into(),
            desk: "x".into(),
        };
        let open = |p: &std::path::Path| Table {
            file: Some(p.to_path_buf()),
            ..Default::default()
        };
        let mut a = open(&path);
        let ea = a.alloc(d("a"));
        let (tx, rx) = channel();
        let p2 = path.clone();
        let b = std::thread::spawn(move || {
            let mut b = open(&p2);
            let eb = b.alloc(d("b"));
            let _ = tx.send(eb);
            b.save();
            eb
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(300)).is_err(),
            "the second caller got a number while the first held the file"
        );
        a.save();
        let eb = b.join().unwrap();
        assert_eq!(eb, ea + 1);
        let (next, map) = Table::read(&path);
        assert_eq!(next, eb);
        assert_eq!(map.get(&ea).map(|r| r.name.as_str()), Some("a"));
        assert_eq!(map.get(&eb).map(|r| r.name.as_str()), Some("b"));
        assert!(
            !path.with_extension("lock").exists(),
            "the lock file stayed after both saved"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The lock file is there only while a caller holds it: once the refs are saved, the temp
    /// folder holds the refs file and nothing else.
    #[test]
    fn no_lock_file_stays_after_the_refs_are_saved() {
        let dir = std::env::temp_dir().join(format!("clippy-refs-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("refs.json");
        let mut t = Table {
            file: Some(path.clone()),
            ..Default::default()
        };
        let d = RefData {
            hwnd: 1,
            rid: vec![1],
            ctype: 50000,
            name: "x".into(),
            desk: "x".into(),
        };
        t.alloc(d.clone());
        assert!(path.with_extension("lock").exists(), "held while unsaved");
        t.save();
        // a second round takes and lets go of the lock again
        t.alloc(d);
        t.save();
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, ["refs.json"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A search's name and AutomationId: the same name first, then one that starts with the
    /// words, then one that holds them; either asked for and not matched is no match.
    #[test]
    fn names_match_same_before_start_before_inside() {
        let s =
            |n: Option<&str>, a: Option<&str>, name: &str, aid: &str| match_score(n, a, name, aid);
        let same = s(Some("file-0100.txt"), None, "File-0100.txt", "").unwrap();
        let start = s(Some("file-0100"), None, "file-0100.txt", "").unwrap();
        let inside = s(Some("0100"), None, "file-0100.txt", "").unwrap();
        assert!(same > start && start > inside, "{same} {start} {inside}");
        assert_eq!(s(Some("0200"), None, "file-0100.txt", ""), None);
        assert_eq!(s(Some("file"), Some("row"), "file-1", "cell-1"), None);
        assert!(s(None, Some("row"), "x", "Row7").is_some());
    }

    #[test]
    fn the_desktop_root_answers() {
        crate::util::process_setup();
        let u = Uia::new().unwrap();
        // SAFETY: test-only UIA calls.
        let root = unsafe { u.a.GetRootElement() }.unwrap();
        let n = u.current(&root).unwrap();
        assert_eq!(type_name(n.ctype), "Pane");
    }
}
