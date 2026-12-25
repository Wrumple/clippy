//! A web page as text an agent reads: what the page says, in the order it says it, with a ref
//! on everything that can be pressed or filled in.
//!
//! `ui_tree` gives one line per element with its type, place and what it can do: exact, and
//! about 10,000 tokens for the top of one shop's results page (150 lines held the site's menu
//! and ONE product). A page read here is the text a person would read:
//! a line per visual row, a bullet per list item, `[text](e12)` for a link, `[button: ...]`,
//! `[edit: ...]`, the site's menus folded into one line each. The same page's first product is
//! five short lines.
//!
//! Pure: it takes the page's elements as a flat list in document order (`uia::Uia::page` makes
//! it) and gives lines. Refs are placeholders until the caller knows which lines it shows, so
//! a long page costs refs only for the part that is read.

use crate::util::{Rect, clip};
use std::collections::HashMap;

/// What an element is to a reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A container with nothing of its own to say (a group, a list, a table, a frame).
    #[default]
    Block,
    Text,
    Heading,
    Link,
    Button,
    Edit,
    Select,
    Check,
    Radio,
    Tab,
    Image,
    ListItem,
    /// A table's row, or a cell in one.
    Row,
    Dialog,
    /// A part that is the same on every page of a site: its menu, its top bar, its footer.
    Nav,
}

/// What a page element is, from its UI Automation control type and its ARIA role (the role is
/// what the page itself says; Chromium fills it in for plain HTML too).
pub fn kind_of(ctype: &str, role: &str) -> Kind {
    match role.trim().to_ascii_lowercase().as_str() {
        "heading" => return Kind::Heading,
        "dialog" | "alertdialog" => return Kind::Dialog,
        "navigation" | "banner" | "contentinfo" => return Kind::Nav,
        "link" => return Kind::Link,
        "switch" => return Kind::Check,
        _ => {}
    }
    match ctype {
        "Hyperlink" => Kind::Link,
        "Button" | "SplitButton" | "MenuItem" => Kind::Button,
        "Edit" | "Spinner" => Kind::Edit,
        "ComboBox" => Kind::Select,
        "CheckBox" => Kind::Check,
        "RadioButton" => Kind::Radio,
        "TabItem" => Kind::Tab,
        "Image" => Kind::Image,
        "ListItem" | "TreeItem" => Kind::ListItem,
        "DataItem" | "HeaderItem" => Kind::Row,
        "Text" => Kind::Text,
        _ => Kind::Block,
    }
}

/// One element of the page, in document order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// How deep it sits under the page (the page itself is 0).
    pub depth: usize,
    pub kind: Kind,
    pub name: String,
    /// A link's address, a text box's contents, a drop-down's choice.
    pub value: String,
    /// A heading's level (1-6), 0 when unknown.
    pub level: u8,
    /// A check box's or radio button's state.
    pub on: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub password: bool,
    pub disabled: bool,
    /// Can be pressed, filled in or chosen: it gets a ref.
    pub acts: bool,
    /// On the page for screen readers only (a 1 px box, or parked far left of the page).
    pub hidden: bool,
    pub rect: Rect,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    /// Menus, top bars and footers in full instead of one line each.
    pub all: bool,
    /// Each link's address after it (tracking parts removed).
    pub urls: bool,
    /// Pictures by their description.
    pub images: bool,
    /// A list item's or a cell's name is its text, and its plain words are no elements of their
    /// own (Firefox: under one, only its bullet, links and controls are): the words are put back
    /// between those, in order.
    pub named_items: bool,
}

const REF_OPEN: char = '\u{E000}';
const REF_CLOSE: char = '\u{E001}';

fn mark(i: usize) -> String {
    format!("{REF_OPEN}{i}{REF_CLOSE}")
}

/// The items a line's refs stand for, in order.
#[cfg(test)]
pub fn refs_in(line: &str) -> Vec<usize> {
    line.split(REF_OPEN)
        .skip(1)
        .filter_map(|p| p.split(REF_CLOSE).next()?.parse().ok())
        .collect()
}

/// The line with each placeholder replaced by `f(item index)`.
pub fn with_refs(line: &str, mut f: impl FnMut(usize) -> String) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(REF_OPEN) {
        out.push_str(&rest[..at]);
        let after = &rest[at + REF_OPEN.len_utf8()..];
        let Some(end) = after.find(REF_CLOSE) else {
            rest = after;
            continue;
        };
        if let Ok(i) = after[..end].parse::<usize>() {
            out.push_str(&f(i));
        }
        rest = &after[end + REF_CLOSE.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// A name as one clean run of text: no object-replacement or zero-width characters, no
/// placeholder characters of ours, every run of white space one space.
pub fn tidy(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    // a name a site wrote with its markup's escapes still in it
    let s = if s.contains('&') {
        std::borrow::Cow::Owned(
            s.replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&nbsp;", " ")
                .replace("&amp;", "&"),
        )
    } else {
        std::borrow::Cow::Borrowed(s)
    };
    for c in s.chars() {
        let c = match c {
            '\u{FFFC}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}' | '\u{AD}' => continue,
            REF_OPEN | REF_CLOSE => continue,
            '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{3000}' => ' ',
            c if c.is_control() || c.is_whitespace() => ' ',
            c => c,
        };
        if c == ' ' {
            space = !out.is_empty();
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    out
}

/// Whether an element's box says it is there for screen readers only: a 1 px box (the usual
/// "visually hidden" style), or parked off the page's left edge (skip links, shortcut lists).
/// An element with no box at all is NOT hidden by this: content a page has not laid out yet
/// (below the fold) has none.
pub fn visually_hidden(r: Rect, page: Rect) -> bool {
    if r.empty() {
        return false;
    }
    (r.w() <= 1 && r.h() <= 1) || (!page.empty() && r.r <= page.l - 200)
}

/// Whether a piece at `next` sits on the visual row the line's last piece (`last`) is on: their
/// heights overlap, and neither is several times the other's (a product's picture runs down
/// beside every row of its text and is on none of them).
fn same_row(last: Rect, next: Rect) -> bool {
    if last.empty() || next.empty() {
        return true;
    }
    let overlap = next.t < last.b - 2 && next.b > last.t + 2;
    let (a, b) = (last.h().max(1), next.h().max(1));
    overlap && a <= 3 * b && b <= 3 * a
}

fn count(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

struct Walk<'a> {
    items: &'a [Item],
    /// For each item, the index just past its subtree.
    end: Vec<usize>,
    o: Opts,
    lines: Vec<String>,
    cur: String,
    last: Rect,
    bullet: bool,
    list_depth: usize,
    /// Per list item or table row being written: each link address seen there and the label
    /// it was first shown with.
    scopes: Vec<HashMap<String, String>>,
}

/// The page as lines. Refs are placeholders: see [`refs_in`] and [`with_refs`].
pub fn render(items: &[Item], o: Opts) -> Vec<String> {
    let n = items.len();
    let mut end = vec![n; n];
    let mut open: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        while let Some(&top) = open.last() {
            if items[top].depth >= it.depth {
                end[top] = i;
                open.pop();
            } else {
                break;
            }
        }
        open.push(i);
    }
    let mut w = Walk {
        items,
        end,
        o,
        lines: Vec::new(),
        cur: String::new(),
        last: Rect::default(),
        bullet: false,
        list_depth: 0,
        scopes: Vec::new(),
    };
    // the first item is the page itself (or the part asked for): its contents are what is read,
    // and a part asked for by its ref is read in full even when it is a menu
    let root =
        n > 1 && w.end[0] == n && matches!(items[0].kind, Kind::Block | Kind::Nav | Kind::Dialog);
    w.walk(usize::from(root), n);
    w.brk();
    repeats_once(w.lines)
}

/// A line said several times running ("Loading..." for each card still to come) is said once,
/// with how many times.
fn repeats_once(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut times = 1;
    let close = |out: &mut Vec<String>, times: usize| {
        if times > 1
            && let Some(last) = out.last_mut()
        {
            last.push_str(&format!(" (x{times})"));
        }
    };
    for l in lines {
        if out.last() == Some(&l) {
            times += 1;
        } else {
            close(&mut out, times);
            times = 1;
            out.push(l);
        }
    }
    close(&mut out, times);
    out
}

impl Walk<'_> {
    fn brk(&mut self) {
        if !self.cur.trim().is_empty() {
            self.lines.push(std::mem::take(&mut self.cur));
        } else {
            self.cur.clear();
        }
        self.last = Rect::default();
    }

    /// A line of its own.
    fn line(&mut self, text: String) {
        self.brk();
        self.cur = self.prefix();
        self.cur.push_str(&text);
        self.brk();
    }

    fn prefix(&mut self) -> String {
        if self.bullet {
            self.bullet = false;
            format!("{}- ", "  ".repeat(self.list_depth.saturating_sub(1)))
        } else {
            "  ".repeat(self.list_depth)
        }
    }

    /// A piece of the running line. A piece on another visual row starts a new line.
    fn inline(&mut self, piece: &str, r: Rect) {
        if piece.is_empty() {
            return;
        }
        if !self.cur.is_empty() && !same_row(self.last, r) {
            self.brk();
        }
        if self.cur.is_empty() {
            self.cur = self.prefix();
        } else if !self.cur.ends_with(' ') {
            self.cur.push(' ');
        }
        self.cur.push_str(piece);
        if !r.empty() {
            self.last = r;
        }
    }

    /// The text under an element that has no name of its own.
    fn gather(&self, from: usize, to: usize) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for it in &self.items[from..to] {
            if it.hidden || it.name.is_empty() {
                continue;
            }
            if matches!(it.kind, Kind::Text | Kind::Image | Kind::Heading)
                && parts.last() != Some(&it.name.as_str())
            {
                parts.push(&it.name);
            }
        }
        parts.join(" ")
    }

    fn label(&self, i: usize) -> String {
        let it = &self.items[i];
        let own = if it.name.is_empty() {
            self.gather(i + 1, self.end[i])
        } else {
            it.name.clone()
        };
        clip(&own, 220)
    }

    fn state(it: &Item) -> String {
        let mut s = String::new();
        if it.expanded == Some(true) {
            s.push_str(" (open)");
        }
        if it.disabled {
            s.push_str(" (disabled)");
        }
        s
    }

    fn reffed(&self, i: usize, body: &str) -> String {
        let it = &self.items[i];
        if it.acts && !it.disabled {
            format!("[{body}]({})", mark(i))
        } else {
            format!("[{body}]")
        }
    }

    fn link(&mut self, i: usize) {
        let label = self.label(i);
        if label.is_empty() {
            return;
        }
        let it = &self.items[i];
        let target = if it.value.is_empty() {
            String::new()
        } else {
            clean_url(&it.value)
        };
        // the same address twice in one list item (a product's picture, title and price all
        // lead to it): the first is the link, the rest plain text - or nothing when they only
        // repeat its words
        if !target.is_empty()
            && let Some(scope) = self.scopes.last_mut()
        {
            if let Some(first) = scope.get(&target) {
                let (a, b) = (first.to_lowercase(), label.to_lowercase());
                if !(a.contains(&b) || b.contains(&a)) {
                    self.inline(&label, it.rect);
                }
                return;
            }
            scope.insert(target.clone(), label.clone());
        }
        let mut piece = self.reffed(i, &label);
        if self.o.urls && target.starts_with("http") {
            piece.push_str(&format!(" <{target}>"));
        }
        // a row of long links (a grid of listings) reads one to a line
        if (self.cur.ends_with(')') || self.cur.ends_with('>'))
            && self.cur.chars().count() + piece.chars().count() > 100
        {
            self.brk();
        }
        self.inline(&piece, it.rect);
    }

    fn control(&mut self, i: usize) {
        let it = &self.items[i];
        let label = self.label(i);
        let label = label.trim_end_matches(':').trim();
        let body = match it.kind {
            Kind::Button => {
                if label.is_empty() {
                    return;
                }
                format!("button: {label}{}", Self::state(it))
            }
            Kind::Tab => {
                if label.is_empty() {
                    return;
                }
                format!("tab{}: {label}", if it.selected { " (shown)" } else { "" })
            }
            Kind::Edit if it.password => format!("password: {label}"),
            Kind::Edit | Kind::Select => {
                let what = if it.kind == Kind::Edit {
                    "edit"
                } else {
                    "choice"
                };
                let v = clip(&it.value, 120);
                match (label.is_empty(), v.is_empty() || v == label) {
                    (true, true) => what.to_string(),
                    (true, false) => format!("{what} = {v:?}"),
                    (false, true) => format!("{what}: {label}"),
                    (false, false) => format!("{what}: {label} = {v:?}"),
                }
            }
            Kind::Check | Kind::Radio => {
                let what = if it.kind == Kind::Check {
                    "check"
                } else {
                    "radio"
                };
                let on = match it.on {
                    Some(true) => " on",
                    Some(false) => " off",
                    None if it.selected => " on",
                    None => "",
                };
                format!("{what}{on}: {label}")
            }
            _ => return,
        };
        let piece = self.reffed(i, &body);
        self.inline(&piece, it.rect);
    }

    /// A menu, top bar or footer as one line: what it is, how much is in it, its text boxes
    /// (a site's search box lives in its top bar), and the ref that reads all of it.
    fn nav(&mut self, i: usize) {
        let e = self.end[i];
        let (mut links, mut buttons) = (0, 0);
        let mut boxes = Vec::new();
        for (j, it) in self.items.iter().enumerate().take(e).skip(i + 1) {
            if it.hidden {
                continue;
            }
            match it.kind {
                Kind::Link => links += 1,
                Kind::Button | Kind::Tab => buttons += 1,
                Kind::Edit if !it.password => boxes.push(j),
                _ => {}
            }
        }
        if links + buttons + boxes.len() == 0 {
            return;
        }
        let it = &self.items[i];
        let mut s = String::from("(menu");
        if !it.name.is_empty() {
            s.push_str(&format!(" {:?}", clip(&it.name, 60)));
        }
        s.push_str(&format!(": {}", count(links, "link")));
        if buttons > 0 {
            s.push_str(&format!(", {}", count(buttons, "button")));
        }
        s.push_str(&format!("; all of it: root={})", mark(i)));
        self.line(s);
        for j in boxes {
            self.control(j);
        }
        self.brk();
    }

    fn walk(&mut self, from: usize, to: usize) {
        let mut i = from;
        while i < to {
            let e = self.end[i].min(to);
            let it = &self.items[i];
            let kids = e > i + 1;
            if it.hidden && !kids {
                i = e;
                continue;
            }
            match it.kind {
                Kind::Nav if !self.o.all => self.nav(i),
                Kind::Dialog => {
                    self.line(format!(
                        "--- dialog{} ---",
                        if it.name.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", clip(&it.name, 80))
                        }
                    ));
                    self.walk(i + 1, e);
                    self.line("--- end of dialog ---".into());
                }
                Kind::Heading => {
                    let label = self.label(i);
                    if !label.is_empty() {
                        let hashes = "#".repeat(usize::from(it.level.clamp(1, 4)));
                        let link = (i + 1..e)
                            .find(|j| self.items[*j].kind == Kind::Link && self.items[*j].acts);
                        let text = match link {
                            Some(j) => format!("{hashes} {}", self.reffed(j, &label)),
                            None => format!("{hashes} {label}"),
                        };
                        self.line(text);
                    }
                }
                Kind::Link => self.link(i),
                Kind::Button
                | Kind::Tab
                | Kind::Edit
                | Kind::Select
                | Kind::Check
                | Kind::Radio => {
                    self.control(i);
                }
                Kind::Image => {
                    if self.o.images && !it.name.is_empty() {
                        self.inline(&format!("(picture: {})", clip(&it.name, 120)), it.rect);
                    }
                }
                Kind::Text => {
                    if kids {
                        // a paragraph or a label: its words are its children, links among them
                        self.walk(i + 1, e);
                    } else {
                        self.inline(&it.name, it.rect);
                    }
                }
                Kind::ListItem => {
                    self.brk();
                    self.bullet = true;
                    self.list_depth += 1;
                    self.scopes.push(HashMap::new());
                    if kids && self.o.named_items {
                        self.walk_named(i, e);
                    } else if kids {
                        self.walk(i + 1, e);
                    } else {
                        self.inline(&it.name, it.rect);
                    }
                    self.brk();
                    self.scopes.pop();
                    self.list_depth -= 1;
                    self.bullet = false;
                }
                Kind::Row => {
                    let row = (i + 1..e).any(|j| self.items[j].kind == Kind::Row);
                    if row {
                        self.brk();
                        self.scopes.push(HashMap::new());
                        self.walk(i + 1, e);
                        self.brk();
                        self.scopes.pop();
                    } else {
                        if !self.cur.trim().is_empty() {
                            self.cur.push_str(" |");
                            self.last = Rect::default();
                        }
                        if kids && self.o.named_items {
                            self.walk_named(i, e);
                        } else if kids {
                            self.walk(i + 1, e);
                        } else {
                            self.inline(&it.name, Rect::default());
                        }
                    }
                }
                Kind::Nav | Kind::Block => {
                    self.brk();
                    if kids {
                        self.walk(i + 1, e);
                    } else if it.acts && !it.name.is_empty() {
                        // something a page made pressable with no button of its own
                        let piece = self.reffed(i, &format!("button: {}", clip(&it.name, 220)));
                        self.inline(&piece, it.rect);
                    } else {
                        self.inline(&it.name, it.rect);
                    }
                    self.brk();
                }
            }
            i = e;
        }
    }

    /// The words of item `i` (its name, as [`Opts::named_items`] says) put back between its
    /// children, in order: each child's own words are found in what is left of the name, what
    /// comes before them is said first, and what is left after the last child is said last. A
    /// bullet that is the item's first child says nothing ("1." is kept).
    fn walk_named(&mut self, i: usize, e: usize) {
        let name = self.items[i].name.clone();
        let mut rest = name.as_str();
        let mut j = i + 1;
        while j < e {
            let k = self.end[j].min(e);
            let said = self.said(j);
            if !said.is_empty()
                && let Some(at) = rest.find(&said)
            {
                let before = rest[..at].trim();
                if !before.is_empty() {
                    self.inline(before, Rect::default());
                }
                rest = &rest[at + said.len()..];
            }
            let bullet = j == i + 1
                && k == j + 1
                && self.items[j].kind == Kind::Text
                && !said.chars().any(char::is_alphanumeric);
            if !bullet {
                self.walk(j, k);
            }
            j = k;
        }
        let tail = rest.trim();
        if !tail.is_empty() {
            self.inline(tail, Rect::default());
        }
    }

    /// The words item `j` stands for in its parent's name: a leaf's name, a named list item's or
    /// cell's name, else its children's words in order.
    fn said(&self, j: usize) -> String {
        let it = &self.items[j];
        let k = self.end[j];
        if k == j + 1 || (matches!(it.kind, Kind::ListItem | Kind::Row) && !it.name.is_empty()) {
            return it.name.clone();
        }
        let mut parts = Vec::new();
        let mut x = j + 1;
        while x < k {
            let s = self.said(x);
            if !s.is_empty() {
                parts.push(s);
            }
            x = self.end[x].min(k);
        }
        parts.join(" ")
    }
}

/// `%XX` decoded once (bytes that make no UTF-8 are kept as they were).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (
                b.get(i + 1).and_then(|c| (*c as char).to_digit(16)),
                b.get(i + 2).and_then(|c| (*c as char).to_digit(16)),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Query keys that say where a click came from and nothing about where it goes.
const TRACKING: &[&str] = &[
    "fbclid",
    "gclid",
    "msclkid",
    "dclid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "ref",
    "ref_",
    "refid",
    "__tn__",
    "__xts__",
    "_trksid",
    "_trkparms",
    "_from",
    "hash",
    "qid",
    "sr",
    "sprefix",
    "crid",
    "dib",
    "dib_tag",
    "content-id",
    "spm",
    "scm",
    "tracking",
    "tracking_id",
    "referral_code",
    "referral_story_type",
    "browse_serp",
];

fn tracking(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k.starts_with("utm_")
        || k.starts_with("pf_rd_")
        || k.starts_with("pd_rd_")
        || k.starts_with("__cft__")
        || TRACKING.contains(&k.as_str())
}

/// Ten letters or digits after `marker` in `text` (a shop's item number).
fn id_after<'a>(text: &'a str, marker: &str, ok: impl Fn(&str) -> bool) -> Option<&'a str> {
    let mut from = 0;
    while let Some(at) = text[from..].find(marker) {
        let start = from + at + marker.len();
        let id: &str = text[start..]
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("");
        if ok(id) {
            return Some(id);
        }
        from = start;
    }
    None
}

/// A link's address as an owner would want it handed over: the item's own page where a shop's
/// link wraps it in a click counter, and no tracking parts. Anything not http(s) is returned
/// as it is.
pub fn clean_url(url: &str) -> String {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    if !matches!(scheme, "http" | "https") {
        return url.to_string();
    }
    let (rest, _fragment) = match rest.split_once('#') {
        Some((r, f)) => (r, Some(f)),
        None => (rest, None),
    };
    let (host_path, query) = match rest.split_once('?') {
        Some((h, q)) => (h, q),
        None => (rest, ""),
    };
    let (host, path) = match host_path.split_once('/') {
        Some((h, p)) => (h.to_ascii_lowercase(), format!("/{p}")),
        None => (host_path.to_ascii_lowercase(), "/".to_string()),
    };
    let site = host.trim_start_matches("www.").trim_start_matches("m.");
    let whole = percent_decode(&format!("{path}?{query}"));
    if site.starts_with("amazon.") || site.contains(".amazon.") {
        let asin = |id: &str| {
            id.len() == 10
                && id
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        };
        for marker in ["/dp/", "/gp/product/", "/gp/aw/d/"] {
            if let Some(id) = id_after(&whole, marker, asin) {
                let shop: &str = if site.starts_with("amazon.") {
                    &host
                } else {
                    "www.amazon.com"
                };
                return format!("https://{shop}/dp/{id}");
            }
        }
    }
    let digits = |id: &str| id.len() >= 6 && id.bytes().all(|b| b.is_ascii_digit());
    if site.ends_with("facebook.com")
        && let Some(id) = id_after(&whole, "/marketplace/item/", digits)
    {
        return format!("https://www.facebook.com/marketplace/item/{id}/");
    }
    if site.starts_with("ebay.") || site.contains(".ebay.") {
        // /itm/<number> or /itm/<words>/<number>
        if let Some(at) = path.find("/itm/") {
            let tail = &path[at + 5..];
            if let Some(id) = tail.split('/').rev().find(|p| digits(p)) {
                return format!("https://{host}/itm/{id}");
            }
        }
    }
    let kept: Vec<&str> = query
        .split('&')
        .filter(|kv| !kv.is_empty() && !tracking(kv.split('=').next().unwrap_or("")))
        .collect();
    let mut out = format!("{scheme}://{host}{path}");
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    out
}

/// Words on a page that say a person is being asked to prove they are one, or to sign in
/// before going on. What follows is the owner's to do, on their own screen.
pub fn human_check(text: &str) -> Option<&'static str> {
    let t = text.to_lowercase();
    const CHECK: &[&str] = &[
        "enter the characters you see",
        "type the characters you see",
        "click the button below to continue shopping",
        "verify you are human",
        "verify that you are human",
        "verifying you are human",
        "are you a robot",
        "i'm not a robot",
        "i am not a robot",
        "unusual traffic",
        "pardon our interruption",
        "press & hold",
        "press and hold to confirm",
        "complete the security check",
        "checking your browser",
        "solve this puzzle",
        "captcha",
    ];
    if CHECK.iter().any(|w| t.contains(w)) {
        return Some("a check that a person is there");
    }
    const WALL: &[&str] = &[
        "see more on facebook",
        "log in to continue",
        "log in or sign up to view",
        "sign in to continue",
        "you must log in",
        "please sign in",
    ];
    if WALL.iter().any(|w| t.contains(w)) {
        return Some("a sign-in wall");
    }
    None
}

/// Whether an address is a site's sign-in page.
pub fn sign_in_url(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    let rest = u.split_once("://").map_or(u.as_str(), |(_, r)| r);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let query = rest.split_once('?').map_or("", |(_, q)| q);
    let path = path.split(['?', '#']).next().unwrap_or("");
    // x.com's sign-in sends a signed-out visitor to /i/jf/onboarding/web?...&mode=login
    query.split(['&', '#']).any(|kv| kv == "mode=login")
        || [
            "accounts.google.com",
            "login.live.com",
            "login.microsoftonline.com",
            "signin.ebay.com",
        ]
        .contains(&host)
        || path.split('/').any(|seg| {
            matches!(
                seg,
                "signin"
                    | "sign-in"
                    | "sign_in"
                    | "login"
                    | "log-in"
                    | "login.php"
                    | "authwall"
                    | "signup"
                    | "sign-up"
            )
        })
}

/// Whether the top of a page is a sign-in form: a line that starts "Log in" / "Sign in" (or
/// "Log into ...", "Join ...", "Sign up") among its first twelve and a password box (pure).
pub fn sign_in_form(plain: &str) -> bool {
    let lines: Vec<String> = plain
        .lines()
        .take(40)
        .map(|l| l.trim_start_matches(['#', ' ', '-', '[']).to_lowercase())
        .collect();
    let heads = lines.iter().take(12).any(|l| {
        [
            "log in",
            "log into",
            "login",
            "sign in",
            "sign into",
            "sign up",
            "join ",
            "create your account",
            "create an account",
            "welcome back",
        ]
        .iter()
        .any(|w| l.starts_with(w) && !l.contains("]("))
    });
    heads
        && lines
            .iter()
            .any(|l| l.starts_with("password:") || l.starts_with("edit: password"))
}

/// Where a page stands on the way to being signed in to its site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The site's sign-in form, or its wall.
    SignIn,
    /// A code, an approval on a phone, a second step.
    Code,
    /// A check that a person is there.
    Check,
    /// A page of the site that still offers "Sign in": nobody is signed in there.
    SignedOut,
    /// A page of the site that asks for none of these.
    In,
}

impl Step {
    /// As the sign-in ticket keeps it.
    pub fn word(self) -> &'static str {
        match self {
            Step::SignIn => "sign-in",
            Step::Code => "code",
            Step::Check => "check",
            Step::SignedOut => "signed-out",
            Step::In => "in",
        }
    }

    pub fn of_word(w: &str) -> Option<Step> {
        [
            Step::SignIn,
            Step::Code,
            Step::Check,
            Step::SignedOut,
            Step::In,
        ]
        .into_iter()
        .find(|s| s.word() == w)
    }
}

/// Whether an address is a site's second step: a code, an approval, a "confirm it is you".
fn code_url(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    let path = u.split_once("://").map_or(u.as_str(), |(_, r)| r);
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.split('/').skip(1).any(|seg| {
        matches!(
            seg,
            "checkpoint" | "challenge" | "challenges" | "mfa" | "2fa" | "otp" | "two_factor"
        ) || [
            "two-step",
            "two_step",
            "two-factor",
            "verify-",
            "verification",
        ]
        .iter()
        .any(|w| seg.starts_with(w))
    })
}

/// The words in a page's `[...]` controls, their kind ("button: ") left out.
fn controls(line: &str) -> impl Iterator<Item = &str> {
    line.split('[').skip(1).filter_map(|p| {
        let name = p.split(']').next()?;
        Some(name.split_once(": ").map_or(name, |(_, n)| n).trim())
    })
}

/// Where a page stands ([`Step`]; pure): `short` its lines as a read shows them, `whole` with
/// the site's menus in full (its Sign in button is up there).
pub fn step(url: &str, short: &[String], whole: &[String]) -> Step {
    let top = short
        .iter()
        .take(60)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if code_url(url) {
        return Step::Code;
    }
    if sign_in_url(url) || sign_in_form(&top) {
        return Step::SignIn;
    }
    // (words of a check in a long page are somebody's post about one)
    if short.len() < 40 {
        let code = whole.iter().any(|l| {
            let l = l.to_lowercase();
            l.contains("[edit:")
                && [
                    "verification code",
                    "security code",
                    "authentication code",
                    "one-time",
                    "6-digit",
                    "enter code",
                    "enter the code",
                ]
                .iter()
                .any(|w| l.contains(w))
        });
        if code {
            return Step::Code;
        }
        match human_check(&top) {
            Some(w) if w.contains("sign-in") => return Step::SignIn,
            Some(_) => return Step::Check,
            None => {}
        }
    }
    let out = whole.iter().flat_map(|l| controls(l)).any(|n| {
        [
            "sign in",
            "log in",
            "login",
            "signin",
            "join now",
            "sign in / register",
            "anmelden",
            "se connecter",
            "iniciar sesi\u{f3}n",
            "accedi",
            "entrar",
            "inloggen",
        ]
        .contains(&n.to_lowercase().as_str())
    });
    if out { Step::SignedOut } else { Step::In }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(depth: usize, kind: Kind, name: &str) -> Item {
        Item {
            depth,
            kind,
            name: name.into(),
            acts: matches!(
                kind,
                Kind::Link
                    | Kind::Button
                    | Kind::Edit
                    | Kind::Select
                    | Kind::Check
                    | Kind::Radio
                    | Kind::Tab
            ),
            ..Default::default()
        }
    }
    fn at(mut i: Item, t: i32, b: i32) -> Item {
        i.rect = Rect::new(100, t, 900, b);
        i
    }
    fn to(mut i: Item, url: &str) -> Item {
        i.value = url.into();
        i
    }
    fn shown(items: &[Item], o: Opts) -> String {
        render(items, o)
            .iter()
            .map(|l| with_refs(l, |i| format!("e{i}")))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_results_page_reads_as_a_person_reads_it() {
        let product = "https://www.amazon.com/sspa/click?ie=UTF8&url=%2FAcer-Hub%2Fdp%2FB0CXYZ1234%2Fref%3Dsr_1_1_sspa%3Fkeywords%3Dhub";
        let items = vec![
            it(0, Kind::Block, "Amazon.com : usb c hub"),
            // the site's top bar: one line, its search box kept
            it(1, Kind::Nav, "Primary"),
            to(
                it(2, Kind::Link, "Amazon"),
                "https://www.amazon.com/ref=nav_logo",
            ),
            {
                let mut e = it(2, Kind::Edit, "Search Amazon");
                e.value = "usb c hub".into();
                e
            },
            it(2, Kind::Button, "Go"),
            to(
                it(2, Kind::Link, "Holiday Deals"),
                "https://www.amazon.com/deals",
            ),
            // a heading whose words are its child
            {
                let mut h = it(1, Kind::Heading, "Results");
                h.level = 2;
                h
            },
            it(2, Kind::Text, "Results"),
            it(1, Kind::Block, ""),
            it(
                2,
                Kind::ListItem,
                "SponsoredAcer USB C Hub 4.5 out of 5 stars $12.99",
            ),
            // picture link, title link and price link all lead to the product
            at(
                to(it(3, Kind::Link, "Acer USB C Hub, 5-in-1"), product),
                100,
                400,
            ),
            at(
                to(
                    it(3, Kind::Link, "Sponsored Ad - Acer USB C Hub, 5-in-1"),
                    "https://www.amazon.com/Acer-Hub/dp/B0CXYZ1234/ref=sr_1_1",
                ),
                100,
                140,
            ),
            at(
                it(3, Kind::Button, "4.5 out of 5 stars, rating details"),
                150,
                180,
            ),
            at(
                to(
                    it(3, Kind::Link, "873 ratings"),
                    "https://www.amazon.com/Acer-Hub/dp/B0CXYZ1234#customerReviews",
                ),
                150,
                180,
            ),
            at(it(3, Kind::Text, "8K+ bought in past month"), 190, 220),
            at(
                to(
                    it(3, Kind::Link, "$12.99 List: $19.99"),
                    "https://www.amazon.com/dp/B0CXYZ1234?psc=1&qid=1797",
                ),
                230,
                280,
            ),
            at(it(3, Kind::Text, "Save 5%"), 290, 320),
            at(it(3, Kind::Text, "on 2 select item(s)"), 290, 320),
            // an icon link with no name of its own and nothing under it: not shown
            it(3, Kind::Link, ""),
            it(2, Kind::ListItem, ""),
            at(it(3, Kind::Text, "Second product"), 500, 530),
        ];
        let text = shown(&items, Opts::default());
        assert_eq!(
            text,
            "(menu \"Primary\": 2 links, 1 button; all of it: root=e1)\n\
             [edit: Search Amazon = \"usb c hub\"](e3)\n\
             ## Results\n\
             - [Acer USB C Hub, 5-in-1](e10)\n\
             \x20 [button: 4.5 out of 5 stars, rating details](e12) 873 ratings\n\
             \x20 8K+ bought in past month\n\
             \x20 $12.99 List: $19.99\n\
             \x20 Save 5% on 2 select item(s)\n\
             - Second product"
        );
        // one link per place a list item leads to: the title that repeats the picture's words is
        // gone, the ratings and the price (the same product page) are plain text
        assert_eq!(text.matches("](e").count(), 3, "{text}");
        // the menu in full, and addresses, when asked for
        let full = shown(
            &items,
            Opts {
                all: true,
                urls: true,
                ..Opts::default()
            },
        );
        assert!(
            full.contains("[Holiday Deals](e5) <https://www.amazon.com/deals>"),
            "{full}"
        );
        assert!(
            full.contains("[Acer USB C Hub, 5-in-1](e10) <https://www.amazon.com/dp/B0CXYZ1234>"),
            "{full}"
        );
    }

    /// Firefox's lists and cells: an item's words are its name only (under it are its bullet,
    /// links and controls), so they are put back between those in order; its bullet says
    /// nothing and a number is kept. A nested list's words are said once, in the nested item.
    #[test]
    fn a_firefox_list_item_says_its_words_around_its_links() {
        let items = vec![
            it(0, Kind::Block, "Page"),
            it(1, Kind::Block, "log"),
            it(2, Kind::ListItem, "• alpha one"),
            it(3, Kind::Text, "•"),
            it(2, Kind::ListItem, "• item item link after"),
            it(3, Kind::Text, "•"),
            it(3, Kind::Link, "item link"),
            it(2, Kind::ListItem, "• parent words • child words"),
            it(3, Kind::Text, "•"),
            it(3, Kind::Block, ""),
            it(4, Kind::ListItem, "• child words"),
            it(5, Kind::Text, "•"),
            it(1, Kind::Block, ""),
            it(2, Kind::ListItem, "1. first numbered"),
            it(3, Kind::Text, "1."),
            it(1, Kind::Block, ""),
            it(2, Kind::Row, ""),
            it(3, Kind::Row, "see cell link now"),
            it(4, Kind::Link, "cell link"),
            it(3, Kind::Row, "plain cell"),
        ];
        let firefox = Opts {
            named_items: true,
            ..Opts::default()
        };
        assert_eq!(
            shown(&items, firefox),
            "- alpha one\n\
             - item [item link](e6) after\n\
             - parent words\n\
             \x20 - child words\n\
             - 1. first numbered\n\
             see [cell link](e18) now | plain cell"
        );
        // elsewhere (Chromium says the words as elements of their own) the children are read
        assert!(shown(&items, Opts::default()).starts_with("- •\n"));
    }

    #[test]
    fn a_part_asked_for_by_its_ref_is_read_in_full() {
        let items = vec![
            it(4, Kind::Nav, "Primary"),
            it(5, Kind::Link, "Orders"),
            it(5, Kind::Link, "Cart"),
        ];
        assert_eq!(shown(&items, Opts::default()), "[Orders](e1) [Cart](e2)");
    }

    #[test]
    fn controls_say_what_they_are_and_what_they_hold() {
        let mut pw = it(1, Kind::Edit, "Password");
        pw.password = true;
        pw.value = "never shown".into();
        let mut on = it(1, Kind::Check, "Free Shipping");
        on.on = Some(true);
        let mut off = it(1, Kind::Check, "Anker");
        off.on = Some(false);
        let mut sort = it(1, Kind::Select, "Sort by:");
        sort.value = "Featured".into();
        let mut gone = it(1, Kind::Button, "Add to cart");
        gone.disabled = true;
        let mut open = it(1, Kind::Button, "Account");
        open.expanded = Some(true);
        let mut tab = it(1, Kind::Tab, "Reviews");
        tab.selected = true;
        let items = vec![
            it(0, Kind::Block, "page"),
            pw,
            it(1, Kind::Block, ""),
            on,
            off,
            it(1, Kind::Block, ""),
            sort,
            gone,
            open,
            tab,
        ];
        assert_eq!(
            shown(&items, Opts::default()),
            "[password: Password](e1)\n\
             [check on: Free Shipping](e3) [check off: Anker](e4)\n\
             [choice: Sort by = \"Featured\"](e6) [button: Add to cart (disabled)] [button: Account (open)](e8) [tab (shown): Reviews](e9)"
        );
    }

    #[test]
    fn a_dialog_is_fenced_and_a_heading_with_a_link_is_that_link() {
        let mut h = it(2, Kind::Heading, "Toro Snowblower");
        h.level = 3;
        let items = vec![
            it(0, Kind::Block, "page"),
            it(1, Kind::Dialog, "See more on Facebook"),
            it(2, Kind::Edit, "Email or phone number"),
            it(2, Kind::Button, "Log In"),
            it(1, Kind::Block, ""),
            h,
            it(3, Kind::Link, "Toro Snowblower"),
            it(4, Kind::Text, "Toro Snowblower"),
        ];
        assert_eq!(
            shown(&items, Opts::default()),
            "--- dialog: See more on Facebook ---\n\
             [edit: Email or phone number](e2) [button: Log In](e3)\n\
             --- end of dialog ---\n\
             ### [Toro Snowblower](e6)"
        );
    }

    #[test]
    fn rows_of_a_table_are_lines_and_hidden_things_are_left_out() {
        let mut skip = it(1, Kind::Link, "Skip to main content");
        skip.hidden = true;
        let items = vec![
            it(0, Kind::Block, "page"),
            skip,
            it(1, Kind::Block, ""),
            it(2, Kind::Row, ""),
            it(3, Kind::Row, "Brand"),
            it(3, Kind::Row, ""),
            it(4, Kind::Text, "Toro"),
            it(2, Kind::Row, ""),
            it(3, Kind::Row, "Engine"),
            it(3, Kind::Row, "252 cc"),
        ];
        assert_eq!(
            shown(&items, Opts::default()),
            "Brand | Toro\nEngine | 252 cc"
        );
    }

    #[test]
    fn names_are_tidied() {
        assert_eq!(
            tidy("\u{FFFC} Join\u{A0}Prime \n\t now\u{200B} "),
            "Join Prime now"
        );
        assert_eq!(tidy(&format!("a{REF_OPEN}7{REF_CLOSE}b")), "a7b");
        assert_eq!(
            refs_in(&format!("x {} y {}", mark(3), mark(41))),
            vec![3, 41]
        );
    }

    #[test]
    fn a_box_for_screen_readers_only_is_hidden_and_an_unplaced_one_is_not() {
        let page = Rect::new(40, 180, 2800, 1830);
        assert!(visually_hidden(Rect::xywh(50, 200, 1, 1), page));
        assert!(visually_hidden(Rect::xywh(-9000, 200, 300, 40), page));
        assert!(!visually_hidden(Rect::default(), page), "not laid out yet");
        assert!(
            !visually_hidden(Rect::xywh(600, 8568, 2162, 400), page),
            "below the fold"
        );
        assert!(
            !visually_hidden(Rect::xywh(3000, 300, 400, 400), page),
            "a carousel's next card"
        );
    }

    #[test]
    fn addresses_are_the_items_own() {
        for (given, want) in [
            (
                "https://www.amazon.com/sspa/click?ie=UTF8&spc=MTo&url=%2FAcer-Hub%2Fdp%2FB0CXYZ1234%2Fref%3Dsr_1_1_sspa%3Fcrid%3D1",
                "https://www.amazon.com/dp/B0CXYZ1234",
            ),
            (
                "https://www.amazon.com/Anker-Hub/dp/B07ZVKTP53/ref=sr_1_5?crid=2&keywords=usb",
                "https://www.amazon.com/dp/B07ZVKTP53",
            ),
            (
                "https://www.amazon.co.uk/gp/product/B07ZVKTP53?th=1",
                "https://www.amazon.co.uk/dp/B07ZVKTP53",
            ),
            (
                "https://www.facebook.com/marketplace/item/1234567890123456/?ref=search&referral_code=null&__tn__=!%3AD",
                "https://www.facebook.com/marketplace/item/1234567890123456/",
            ),
            (
                "https://www.ebay.com/itm/Toro-Snow-Blower/256712345678?hash=item3bc&_trksid=p2332490",
                "https://www.ebay.com/itm/256712345678",
            ),
            (
                "https://portland.craigslist.org/grd/d/portland-toro/7801234567.html",
                "https://portland.craigslist.org/grd/d/portland-toro/7801234567.html",
            ),
            (
                "https://Example.com/p?id=7&utm_source=x&fbclid=abc&page=2#reviews",
                "https://example.com/p?id=7&page=2",
            ),
            ("https://example.com", "https://example.com/"),
            ("javascript:void(0)", "javascript:void(0)"),
            ("", ""),
        ] {
            assert_eq!(clean_url(given), want, "{given}");
        }
        // a sponsored redirect with nothing readable in it stays what it is
        let opaque = "https://sponsored-ads.amazon.com/clk/?_encoding=UTF8&p=eAF1kM1q1FAU";
        assert_eq!(clean_url(opaque), opaque);
    }

    #[test]
    fn a_human_check_and_a_sign_in_wall_are_told_apart_from_a_page() {
        assert_eq!(
            human_check(
                "Enter the characters you see below. Sorry, we just need to make sure you're not a robot."
            ),
            Some("a check that a person is there")
        );
        assert_eq!(
            human_check("--- dialog: See more on Facebook ---"),
            Some("a sign-in wall")
        );
        assert_eq!(
            human_check("1-16 of over 10,000 results for \"usb c hub\""),
            None
        );
        for yes in [
            "https://www.amazon.com/ap/signin?openid.return_to=https%3A%2F%2Fwww.amazon.com%2Fcheckout",
            "https://www.facebook.com/login/?next=marketplace",
            "https://accounts.google.com/v3/signin/identifier",
            "https://signin.ebay.com/ws/eBayISAPI.dll",
        ] {
            assert!(sign_in_url(yes), "{yes}");
        }
        for no in [
            "https://www.amazon.com/s?k=login+form",
            "https://www.amazon.com/dp/B0CXYZ1234",
            "https://example.com/blog/how-to-login-faster",
        ] {
            assert!(!sign_in_url(no), "{no}");
        }
        assert!(sign_in_url(
            "https://x.com/i/jf/onboarding/web?redirect_after_login=%2Fcompose%2Fpost&mode=login"
        ));
        assert!(!sign_in_url("https://x.com/search?q=mode%3Dlogin"));
        // a sign-in form on a site's home page (Instagram's, signed out)
        assert!(sign_in_form(
            "## Log into Instagram\n[edit: Mobile number, username or email]\n[edit: Password]\n[button: Log in]"
        ));
        assert!(sign_in_form("Sign in\nEmail\n[edit: Password]"));
        assert!(sign_in_form(
            "Log into Instagram\n[edit: Mobile number, username or email] Mobile number, username or email\n[password: Password] Password\n[button: Log In (disabled)]"
        ));
        // a shop's Sign in link, a page about passwords: no
        assert!(!sign_in_form(
            "[Sign in](e3)\n## Today's deals\n[button: Add to Cart]"
        ));
        assert!(!sign_in_form(
            "## How to pick a password\nA long one is best"
        ));
    }

    #[test]
    fn a_page_says_where_a_sign_in_stands() {
        let at = |url: &str, page: &str| {
            let l: Vec<String> = page.lines().map(str::to_string).collect();
            step(url, &l, &l)
        };
        // LinkedIn's wall, its form, its second step, and the feed after them
        assert_eq!(
            at(
                "https://www.linkedin.com/authwall?trk=gf",
                "# Join LinkedIn\n[edit: Email] Email\n[password: Password (6+ characters)]"
            ),
            Step::SignIn
        );
        // the same wall at an address that says nothing
        assert_eq!(
            at(
                "https://www.linkedin.com/in/someone",
                "[Skip to main content]\n# Join LinkedIn\n[edit: Email]\n[password: Password (6+ characters)]"
            ),
            Step::SignIn
        );
        assert_eq!(
            at(
                "https://www.linkedin.com/checkpoint/challenge/AgF",
                "# Check your phone"
            ),
            Step::Code
        );
        assert_eq!(
            at(
                "https://shop.example/account",
                "# Enter the code\n[edit: Verification code]\n[button: Continue]"
            ),
            Step::Code
        );
        assert_eq!(
            at(
                "https://www.linkedin.com/feed/",
                "[Home]\n[button: Me]\n[button: Start a post]"
            ),
            Step::In
        );
        // signed out on a page anyone may read: YouTube's home
        assert_eq!(
            at(
                "https://www.youtube.com/",
                "[edit: Search]\n[Sign in]\n## Trending"
            ),
            Step::SignedOut
        );
        assert_eq!(
            at(
                "https://shop.example/",
                "Enter the characters you see below"
            ),
            Step::Check
        );
        // a post about signing in, on a page signed in to
        let feed = format!(
            "{}How I stopped every captcha\nSign in to win",
            "[Like]\n".repeat(50)
        );
        assert_eq!(at("https://www.linkedin.com/feed/", &feed), Step::In);
        for s in [
            Step::SignIn,
            Step::Code,
            Step::Check,
            Step::SignedOut,
            Step::In,
        ] {
            assert_eq!(Step::of_word(s.word()), Some(s));
        }
    }

    #[test]
    fn a_grid_of_listings_reads_one_to_a_line_and_a_repeated_line_once() {
        let long = |n: &str| format!("{n}, $100, reduced from $200, Portland, OR (runs great)");
        let items = vec![
            it(0, Kind::Block, "Marketplace"),
            // two listings side by side on one visual row
            at(it(1, Kind::Link, &long("Snow blower")), 100, 400),
            at(it(1, Kind::Link, &long("Yard machine")), 100, 400),
            // short links on a row stay together
            at(it(1, Kind::Link, "Log In"), 500, 520),
            at(it(1, Kind::Link, "Sign up"), 500, 520),
            at(it(1, Kind::Text, "Loading..."), 600, 620),
            at(it(1, Kind::Text, "Loading..."), 700, 720),
            at(it(1, Kind::Text, "Loading..."), 800, 820),
            at(it(1, Kind::Button, "Tom &amp; Jerry&#39;s"), 900, 920),
        ];
        assert_eq!(
            shown(&items, Opts::default()),
            format!(
                "[{}](e1)\n[{}](e2)\n[Log In](e3) [Sign up](e4)\nLoading... (x3)\n[button: Tom &amp; Jerry&#39;s](e8)",
                long("Snow blower"),
                long("Yard machine")
            )
        );
        // a site's escapes left in a name are undone where names are read
        assert_eq!(tidy("Tom &amp; Jerry&#39;s"), "Tom & Jerry's");
    }

    #[test]
    fn kinds_come_from_the_role_first() {
        assert_eq!(kind_of("Text", "heading"), Kind::Heading);
        assert_eq!(kind_of("Group", "navigation"), Kind::Nav);
        assert_eq!(kind_of("Group", "contentinfo"), Kind::Nav);
        assert_eq!(kind_of("Pane", "dialog"), Kind::Dialog);
        assert_eq!(kind_of("Hyperlink", ""), Kind::Link);
        assert_eq!(kind_of("Button", "switch"), Kind::Check);
        assert_eq!(kind_of("Group", "main"), Kind::Block);
        assert_eq!(kind_of("DataItem", "row"), Kind::Row);
        assert_eq!(kind_of("Text", ""), Kind::Text);
    }
}
