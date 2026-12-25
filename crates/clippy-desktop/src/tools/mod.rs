//! The tools: their names, descriptions and argument schemas (what MCP lists), and the code
//! behind each. Answers are compact text for what a model reads line by line (window lists,
//! trees, OCR) and compact JSON for records.

#[cfg(windows)]
use crate::ext::brand;
use crate::util::*;
use serde_json::{Value, json};

pub enum Part {
    Text(String),
    Image { mime: &'static str, data: Vec<u8> },
}

pub struct Res {
    pub parts: Vec<Part>,
    pub error: bool,
}

impl Res {
    pub fn text(t: impl Into<String>) -> Res {
        Res {
            parts: vec![Part::Text(t.into())],
            error: false,
        }
    }
    pub fn err(t: impl Into<String>) -> Res {
        Res {
            parts: vec![Part::Text(t.into())],
            error: true,
        }
    }
    /// `line` before the answer's first text.
    pub fn prefix(&mut self, line: &str) {
        match self.parts.iter_mut().find(|p| matches!(p, Part::Text(_))) {
            Some(Part::Text(t)) => *t = format!("{line}\n{t}"),
            _ => self.parts.insert(0, Part::Text(line.to_string())),
        }
    }
}

pub type R = Result<Res, String>;

/// An answer's text parts, joined.
#[cfg(windows)]
pub fn text_of(r: &Res) -> String {
    r.parts
        .iter()
        .filter_map(|p| match p {
            Part::Text(t) => Some(t.as_str()),
            Part::Image { .. } => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One tool: what MCP lists for it, what `help` prints, and the function that runs it.
pub struct Tool {
    /// The MCP tool name and the CLI subcommand (`<program> <name> key=value ...`).
    pub name: &'static str,
    /// Its name as a person reads it (MCP `title`).
    pub title: &'static str,
    /// One line for the usage text and `tools`.
    pub summary: &'static str,
    /// What MCP lists: what it does, when to pick it over its neighbour, what the answer holds.
    pub description: &'static str,
    /// What `<program> help <tool>` adds to the description: the longer notes the tool list
    /// leaves out ("" when there are none).
    pub help: &'static str,
    /// Argument lists that work, for `<program> help <tool>`: each is printed after
    /// `<program> <tool> `.
    pub examples: &'static [&'static str],
    /// It changes nothing (MCP `readOnlyHint`).
    pub read_only: bool,
    /// It may end, close, overwrite or send something (MCP `destructiveHint`).
    pub destructive: bool,
    /// Its arguments as a JSON Schema object: what MCP lists and what each call is checked
    /// against. Build it with [`obj`] (adds the `desktop` argument) or [`obj_free`] (a tool
    /// that looks at no desktop).
    pub schema: fn() -> Value,
    /// Run one call: the arguments as checked against [`Tool::schema`]; `Err` is an error
    /// answer the agent reads.
    #[cfg(windows)]
    pub run: fn(&mut Ctx, &Value) -> R,
}

/// How the last picture maps to the screen: screen = origin + image / k.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub origin: (i32, i32),
    pub k: f64,
}

pub struct Ctx {
    pub cli: bool,
    #[cfg(windows)]
    pub uia: Option<crate::uia::Uia>,
    #[cfg(windows)]
    pub refs: crate::uia::Refs,
    /// Where the last `web` read stopped (`web.rs`).
    #[cfg(windows)]
    pub web: crate::web::Memo,
    shot: Option<Shot>,
    /// The hidden desktop this context works on (None: the owner's own).
    pub desk: Option<String>,
    /// The apps `launch` started here, ended when an MCP server's context goes (not the CLI's:
    /// each of its calls is a process of its own).
    pub started: Vec<Started>,
    /// This is the AI's own Windows session (the session agent): `apps` works on its screen.
    pub ai_session: bool,
    /// The cancel of the request running now (one never set outside a request): loops ask
    /// [`crate::wait::Cancel::is_set`], waits wake on it.
    #[cfg(windows)]
    pub cancel: crate::wait::Cancel,
    /// Where a call goes when it names no desktop, pinned to the hidden desktop once an MCP
    /// server's call has gone there ([`pinned_default`]): a switch flipped mid-session must not
    /// move the next unnamed call from the hidden desktop to the owner's screen. Never pinned to
    /// the owner's screen. None (the command line, a process per call): read at every call.
    pub pin: Option<std::sync::Arc<std::sync::OnceLock<bool>>>,
    /// The hidden desktops' workers this context sends calls to.
    #[cfg(windows)]
    pub desks: std::sync::Arc<crate::worker::Desks>,
}

/// An app `launch` started: a pid and when that process was born. A pid alone can name another
/// process later (Windows reuses them), so nothing is ended by pid alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Started {
    pub pid: u32,
    pub born: u64,
    /// `launch keep=true`: left running when the server that started it goes.
    pub keep: bool,
}

fn shot_file() -> std::path::PathBuf {
    std::env::temp_dir()
        .join(crate::ext::brand().temp(&format!("shot{}.json", crate::desktop::file_tag())))
}

impl Ctx {
    pub fn new(cli: bool) -> Ctx {
        let shot = if cli {
            std::fs::read_to_string(shot_file())
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                .and_then(|v| {
                    Some(Shot {
                        origin: (v["x"].as_i64()? as i32, v["y"].as_i64()? as i32),
                        k: v["k"].as_f64()?,
                    })
                })
        } else {
            None
        };
        Ctx {
            cli,
            #[cfg(windows)]
            uia: None,
            #[cfg(windows)]
            refs: if cli {
                crate::uia::Refs::load()
            } else {
                Default::default()
            },
            shot,
            desk: None,
            started: Vec::new(),
            ai_session: false,
            #[cfg(windows)]
            cancel: Default::default(),
            pin: (!cli).then(Default::default),
            #[cfg(windows)]
            desks: std::sync::Arc::new(crate::worker::Desks::new(cli)),
            #[cfg(windows)]
            web: Default::default(),
        }
    }
    /// End the apps this context started and was not told to keep (their own processes and the
    /// ones those started). What a hidden desktop's worker does as its MCP server goes: an app
    /// nobody can see must not outlive the agent that started it. Returns how many ended.
    #[cfg(windows)]
    pub fn end_started(&mut self) -> usize {
        let procs = crate::private::snapshot();
        let private = crate::private::scan_with(&procs);
        let mut n = 0;
        for s in std::mem::take(&mut self.started) {
            if s.keep || crate::private::created(s.pid) != s.born {
                continue;
            }
            let tree = run::tree_of(s.pid, &procs, &mut crate::private::created, &|p| {
                private.has(p)
            });
            n += tree.into_iter().filter(|m| run::terminate(*m)).count();
        }
        n
    }
    fn set_shot(&mut self, s: Shot) {
        self.shot = Some(s);
        if self.cli {
            let _ = std::fs::write(
                shot_file(),
                json!({"x": s.origin.0, "y": s.origin.1, "k": s.k}).to_string(),
            );
        }
    }
    #[cfg(windows)]
    pub fn uia(&mut self) -> Result<&crate::uia::Uia, String> {
        if self.uia.is_none() {
            self.uia = Some(crate::uia::Uia::new()?);
        }
        Ok(self.uia.as_ref().expect("just set"))
    }
    /// Say how far the request running now is (`notifications/progress`, about once a second,
    /// when the request asked for progress): `done` of `total`, in any unit that only grows.
    #[cfg(windows)]
    pub fn progress(&self, done: f64, total: Option<f64>, message: &str) {
        crate::wait::progress(done, total, message);
    }
    /// Whether a call that names no desktop goes to the hidden desktop ("Headless apps").
    #[cfg(windows)]
    pub fn headless_default(&self) -> bool {
        match &self.pin {
            Some(p) => pinned_default(p, crate::desktop::headless_enabled),
            None => crate::desktop::headless_enabled(),
        }
    }
}

/// The default desktop of an MCP server's context: once a call has gone to the hidden desktop,
/// every later one does (a switch flipped off mid-session must not move the agent onto the
/// owner's screen); until then the switch is read at every call, so turning "Headless apps" on
/// takes an agent off the owner's screen at its next call (as built the first value read was
/// kept, off included, until the server restarted).
pub fn pinned_default(pin: &std::sync::OnceLock<bool>, read: impl FnOnce() -> bool) -> bool {
    if let Some(v) = pin.get() {
        return *v;
    }
    let on = read();
    if on {
        let _ = pin.set(true);
    }
    on
}

/// Every tool: the core ones ([`TOOLS`]), then the extension's; only those named in
/// `<PREFIX>_TOOLS` when it is set ([`only`]). A tool left out is neither listed nor called, over
/// MCP or the command line.
pub fn all() -> impl Iterator<Item = &'static Tool> {
    let t = TOOLS.iter();
    #[cfg(test)]
    let t = t.chain(TEST_TOOLS.iter());
    let only = only();
    t.chain(crate::ext::ext().tools.iter())
        .filter(move |t| only.is_none_or(|names| names.iter().any(|n| n == t.name)))
}

/// `<PREFIX>_TOOLS` (`CLIPPY_TOOLS`): a comma-separated list of the tools a client may use, read
/// once. Unset or blank: every tool. A client given a few tools reads only their descriptions.
fn only() -> Option<&'static [String]> {
    static ONLY: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    ONLY.get_or_init(|| {
        let raw = std::env::var(crate::ext::brand().env("TOOLS")).ok()?;
        parse_only(&raw)
    })
    .as_deref()
}

/// The names in a `<PREFIX>_TOOLS` value; None when it names none.
fn parse_only(raw: &str) -> Option<Vec<String>> {
    let names: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    (!names.is_empty()).then_some(names)
}

#[cfg(test)]
mod only_tests {
    #[test]
    fn a_tools_list_is_read_as_names() {
        assert_eq!(super::parse_only(""), None);
        assert_eq!(super::parse_only(" , "), None);
        assert_eq!(
            super::parse_only("screenshot, ocr,"),
            Some(vec!["screenshot".to_string(), "ocr".to_string()])
        );
    }
}

pub fn find(name: &str) -> Option<&'static Tool> {
    all().find(|t| t.name == name)
}

/// Tools that don't look at a desktop: they answer the same wherever they run. (`process` is
/// not one: the windows it lists are those of the desktop the call works on.)
const DESKTOP_FREE: &[&str] = &["processes", "system"];

/// [`DESKTOP_FREE`], or one of the extension's that looks at no desktop.
pub fn desktop_free(name: &str) -> bool {
    DESKTOP_FREE.contains(&name) || crate::ext::ext().desktop_free.contains(&name)
}

/// Whether the extension's AI session (`desktop=session`) is up.
#[cfg(windows)]
fn session_ready() -> bool {
    crate::ext::ext()
        .session
        .as_ref()
        .is_some_and(|s| (s.ready)())
}

/// A tool run in the extension's AI session (`desktop=session`).
#[cfg(windows)]
fn session_forward(name: &str, args: Value) -> Res {
    match &crate::ext::ext().session {
        Some(s) => (s.forward)(name, args),
        None => Res::err(format!(
            "desktop=session: {} has no AI session. Use headless (the default), ghost or real",
            crate::ext::brand().program
        )),
    }
}

/// Calls on the owner's screen that need its desktop: a screen saver that doesn't lock the PC
/// is ended first ([`run::end_open_saver`]).
const SAVER_ENDS: &[&str] = &[
    "screenshot",
    "ui_tree",
    "find_elements",
    "act",
    "ocr",
    "window",
    "input",
    "wait_for",
    "record",
];

/// Where a call runs, once its `desktop` argument (and its refs) are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lane {
    /// On this context (a worker's own desktop).
    Here,
    /// A tool that looks at no desktop: anywhere.
    Free,
    /// The owner's own desktop. `said`: the caller asked for it (else the "Headless apps"
    /// switch is off and the answer says where it ran).
    Real { said: bool },
    /// The ghost apps (on the owner's desktop, from this context's thread).
    Ghost,
    /// The extension's AI session.
    Session,
    /// A hidden desktop's worker.
    Hidden(String),
}

/// The keys `args` may have, by `tool`'s schema, when it lists them strictly.
fn allowed_keys(schema: &Value) -> Option<Vec<String>> {
    if schema.get("additionalProperties") != Some(&Value::Bool(false)) {
        return None;
    }
    Some(
        schema["properties"]
            .as_object()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default(),
    )
}

/// An argument the tool doesn't take is an error that lists the ones it does (as built an
/// unknown key was dropped: `find_elements label=Copy` listed every element as a match).
pub fn check_args(t: &Tool, args: &Value) -> Result<(), String> {
    let schema = (t.schema)();
    let Some(keys) = allowed_keys(&schema) else {
        return Ok(());
    };
    let Some(given) = args.as_object() else {
        return Err(format!(
            "{}: arguments are an object of names and values",
            t.name
        ));
    };
    let unknown: Vec<&str> = given
        .keys()
        .map(String::as_str)
        .filter(|k| !keys.iter().any(|x| x == k))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} takes no {}: its arguments are {}",
        t.name,
        unknown.join(", "),
        keys.join(", ")
    ))
}

/// The JSON types a schema property takes (`"string"`, `["string", "integer"]`).
pub fn prop_types(schema: &Value, key: &str) -> Vec<String> {
    match &schema["properties"][key]["type"] {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// A number or a boolean given where the schema takes only text becomes that text
/// (`act value=42`, `find_elements name=2024`): as built the tool read it as missing.
pub fn normalize_args(t: &Tool, args: &mut Value) {
    let schema = (t.schema)();
    let Some(m) = args.as_object_mut() else {
        return;
    };
    for (k, v) in m.iter_mut() {
        if !matches!(v, Value::Number(_) | Value::Bool(_)) {
            continue;
        }
        if prop_types(&schema, k) == ["string"] {
            *v = Value::String(v.to_string());
        }
    }
}

/// The desktop a target is, as a ref records it (`real`, `ghost`, a hidden desktop's name).
#[cfg(windows)]
fn target_key(t: &crate::desktop::Target) -> String {
    use crate::desktop::Target;
    match t {
        Target::Real => "real".into(),
        Target::Ghost => "ghost".into(),
        Target::Session => "session".into(),
        Target::Hidden(n) => n.clone(),
    }
}

/// A desktop as an answer names it.
#[cfg(windows)]
fn desk_words(key: &str) -> String {
    match key {
        "real" => "the owner's desktop (desktop=real)".into(),
        "ghost" => "the ghost apps (desktop=ghost)".into(),
        k if k == crate::desktop::headless_name() => {
            format!("the hidden desktop {k} (desktop=headless)")
        }
        k => format!("desktop {k}"),
    }
}

/// This crate's tests lend a browser of their own on a private desktop, named in the call.
#[cfg(windows)]
fn named_test_desktop(want: &Option<String>) -> bool {
    cfg!(test) && want.as_deref().is_some_and(|w| w.starts_with("clippy-"))
}

/// Whether a call's `window` is a handle of a window on the shared browser's desktop.
#[cfg(windows)]
fn in_shared_browser(args: &Value) -> bool {
    args.get("window")
        .and_then(Value::as_str)
        .and_then(crate::win::parse_hwnd)
        .is_some_and(crate::share::on_desk)
}

/// Where a call goes: its tool checked, its arguments checked against the tool's schema, its
/// `desktop` read (and taken out). A ref names the desktop it was made on: a call that names
/// no desktop goes there, one that names another is refused.
#[cfg(windows)]
pub fn route(ctx: &Ctx, name: &str, args: &mut Value) -> Result<Lane, Res> {
    use crate::desktop::{Target, parse_target};
    let Some(tool) = find(name) else {
        return Err(Res::err(format!("unknown tool {name:?}")));
    };
    if args.is_null() {
        *args = json!({});
    }
    if !args.is_object() {
        return Err(Res::err(format!(
            "{name}: arguments are an object of names and values"
        )));
    }
    let want = match args.as_object_mut().and_then(|o| o.remove("desktop")) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(Res::err("desktop: give its name as text")),
    };
    normalize_args(tool, args);
    check_args(tool, args).map_err(Res::err)?;
    if desktop_free(name) {
        return Ok(if ctx.desk.is_some() {
            Lane::Here
        } else {
            Lane::Free
        });
    }
    // a ref belongs to the desktop it was read on
    let mut want = want.filter(|w| !w.trim().is_empty());
    let mut from_ref = false;
    for key in ["ref", "root"] {
        let Some(r) = args.get(key).and_then(Value::as_str) else {
            continue;
        };
        let Some(d) = crate::uia::ref_data(r) else {
            continue;
        };
        if d.desk.is_empty() {
            continue;
        }
        match &want {
            None => {
                want = Some(d.desk.clone());
                from_ref = true;
            }
            Some(w) => {
                let t = parse_target(Some(w), true).map_err(Res::err)?;
                if target_key(&t) != d.desk {
                    return Err(Res::err(format!(
                        "{r} was read on {}, not on {}: leave desktop out (the ref goes there by itself) or read this desktop again",
                        desk_words(&d.desk),
                        desk_words(&target_key(&t))
                    )));
                }
            }
        }
    }
    let target = parse_target(want.as_deref(), ctx.headless_default()).map_err(Res::err)?;
    // a desktop named by a typo is not made (it made a new empty one and said "0 app
    // windows"): only `launch` starts one
    if let (Target::Hidden(d), Some(w)) = (&target, &want)
        && !from_ref
        && !matches!(
            w.trim().to_ascii_lowercase().as_str(),
            "headless" | "hidden"
        )
        && *d != crate::desktop::headless_name()
        && ctx.desk.as_deref() != Some(d.as_str())
        && name != "launch"
        && crate::desktop::Desk::open(d).is_none()
    {
        let mut have = crate::desktop::existing();
        have.retain(|n| !n.eq_ignore_ascii_case("Default"));
        return Err(Res::err(format!(
            "no desktop {d:?}: say desktop=headless, ghost, real{} or one that exists{}; launch starts one",
            if crate::ext::ext().session.is_some() {
                ", session"
            } else {
                ""
            },
            if have.is_empty() {
                String::new()
            } else {
                format!(" ({})", have.join(", "))
            }
        )));
    }
    // a ghost app's window named by its handle is on no hidden desktop: the call is for
    // the ghost apps, said or not
    let ghost_window = || {
        args.get("window")
            .and_then(Value::as_str)
            .and_then(crate::win::parse_hwnd)
            .is_some_and(|h| crate::ghost::is_ghost(windows::Win32::Foundation::HWND(h as *mut _)))
    };
    let target = match target {
        Target::Hidden(_) if want.is_none() && ctx.desk.is_none() && ghost_window() => {
            Target::Ghost
        }
        // `web window=` is the owner's own browser, lent: on their desktop, said or not (as
        // built the call went to the hidden desktop whatever it said, and was told there to
        // add the desktop=real it had)
        _ if name == "web"
            && ctx.desk.is_none()
            && args.get("window").is_some_and(|w| !w.is_null())
            && !in_shared_browser(args)
            && !matches!(target, Target::Session)
            && !named_test_desktop(&want) =>
        {
            Target::Real
        }
        // clippy's browser lives on a hidden desktop of its own, every agent's window in it,
        // whatever the call or the "Headless apps" switch says: only its `owner` action ever
        // shows a page, and that names the owner's desktop
        _ if name == "web"
            && ctx.desk.is_none()
            && !matches!(target, Target::Session)
            && !named_test_desktop(&want) =>
        {
            Target::Hidden(crate::share::desk())
        }
        // one of its windows named by its handle: the call goes to it
        Target::Hidden(ref d)
            if ctx.desk.is_none()
                && *d == crate::desktop::headless_name()
                && in_shared_browser(args) =>
        {
            Target::Hidden(crate::share::desk())
        }
        t => t,
    };
    // a context that already lives on a hidden desktop (a worker's own) runs here
    match target {
        Target::Ghost if ctx.desk.is_none() => Ok(Lane::Ghost),
        Target::Real if ctx.desk.is_none() => Ok(Lane::Real {
            said: want.is_some() || from_ref,
        }),
        Target::Ghost | Target::Real => Err(Res::err(
            "desktop=ghost and desktop=real can't be reached from a hidden desktop's own call: call it without a desktop argument",
        )),
        Target::Hidden(d) if ctx.desk.as_deref() == Some(d.as_str()) => Ok(Lane::Here),
        Target::Hidden(d) => Ok(Lane::Hidden(d)),
        Target::Session => Ok(Lane::Session),
    }
}

/// What every answer from a hidden desktop gets: the hint where a window wasn't found, the
/// ghost apps' count on the lists (`from_owner`: asked by a context on the owner's desktop),
/// and the desktop's name when no coding agent was found to name it.
#[cfg(windows)]
pub fn finish_hidden(name: &str, desk: &str, from_owner: bool, r: &mut Res) {
    let headless = desk == crate::desktop::headless_name();
    if r.error && headless {
        let hint =
            " (headless desktop: apps started with launch; desktop=real for the owner's screen)";
        if let Some(Part::Text(t)) = r.parts.first_mut()
            && t.contains("no window matches")
            && !t.contains(hint)
            // (the answer says already that there is none here)
            && !t.contains("launch starts one")
        {
            t.push_str(hint);
        }
    }
    // the ghost apps are on no hidden desktop: its lists say that they exist
    if !r.error && from_owner && matches!(name, "overview" | "apps") {
        let n = crate::win::ghost_count_on_owner();
        if n > 0
            && let Some(Part::Text(t)) = r.parts.first_mut()
        {
            t.push_str(&format!(
                "\nGhost apps: {n} window(s) on the owner's desktop, invisible (apps desktop=ghost lists them)"
            ));
        }
    }
    // so is the shared browser, on a desktop of its own
    if !r.error
        && headless
        && from_owner
        && matches!(name, "overview" | "apps")
        && let Some(pages) = crate::web::pages_line()
        && let Some(Part::Text(t)) = r.parts.first_mut()
    {
        t.push_str(&pages);
    }
    if headless && let Some(note) = crate::desktop::agent_note() {
        r.prefix(&format!("Desktop {desk}: {note}"));
    }
}

/// Run a call where [`route`] sent it.
#[cfg(windows)]
pub fn run_lane(ctx: &mut Ctx, lane: Lane, name: &str, args: Value) -> Res {
    match lane {
        Lane::Here | Lane::Free => call_here(ctx, name, args),
        Lane::Ghost => crate::desktop::as_ghost(|| call_here(ctx, name, args)),
        Lane::Real { said } => {
            let note = if SAVER_ENDS.contains(&name) {
                run::end_open_saver()
            } else {
                None
            };
            let mut r = call_here(ctx, name, args);
            if let Some(n) = note {
                r.prefix(&n);
            }
            if !said && !ctx.ai_session {
                r.prefix("On the owner's screen (Headless apps is off):");
            }
            r
        }
        Lane::Session => session_forward(name, args),
        Lane::Hidden(d) => {
            let mut r = ctx.desks.call(&d, name, args);
            finish_hidden(name, &d, ctx.desk.is_none(), &mut r);
            r
        }
    }
}

/// Run a tool where its `desktop` argument says: the hidden desktop by default (the "Headless
/// apps" setting), the owner's own with `desktop=real`, the AI's session with `desktop=session`.
pub fn call(ctx: &mut Ctx, name: &str, args: Value) -> Res {
    #[cfg(windows)]
    {
        let mut args = args;
        match route(ctx, name, &mut args) {
            Ok(lane) => run_lane(ctx, lane, name, args),
            Err(r) => r,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, args, name);
        Res::err(format!(
            "{} runs on Windows only",
            crate::ext::brand().program
        ))
    }
}

pub fn call_here(ctx: &mut Ctx, name: &str, args: Value) -> Res {
    let Some(t) = find(name) else {
        return Res::err(format!("unknown tool {name:?}"));
    };
    let args = if args.is_null() { json!({}) } else { args };
    #[cfg(windows)]
    {
        // the refs it names, as this thread meets them (one made on another thread, or by an
        // earlier command line call)
        for key in ["ref", "root"] {
            if let Some(r) = args.get(key).and_then(Value::as_str) {
                ctx.refs.import(r);
            }
        }
        let watch = changes::acts(name, &args);
        #[cfg(windows)]
        if changes::closes(name, &args) {
            ctx.refs.release();
        }
        // a web read answers a still page at once only when nothing was done since the last
        let web_read = name == "web"
            && args
                .get("action")
                .and_then(Value::as_str)
                .is_none_or(|a| a.eq_ignore_ascii_case("read"));
        if !web_read && (watch || name == "web") {
            ctx.web.forget_still();
        }
        let before = watch.then(changes::Seen::now);
        // an MCP server's call on the owner's desktop: a refusal of their browser names the ask
        let offer = !ctx.cli && ctx.desk.is_none() && !ctx.ai_session;
        let run = |ctx: &mut Ctx| match crate::grant::offering(offer, || (t.run)(ctx, &args)) {
            Ok(r) => r,
            Err(e) => Res::err(e),
        };
        // in the shared browser what presses and types waits for its turn at the keyboard, and
        // what it opens is this agent's
        let r = if matches!(name, "act" | "input") && crate::share::here() {
            crate::web::claiming(std::time::Duration::ZERO, || {
                if name == "input" {
                    crate::web::focus_mine(&args);
                }
                run(ctx)
            })
            .unwrap_or_else(Res::err)
        } else {
            run(ctx)
        };
        // a key, a press or a page change may have taken a window of the lent browser to one
        // of its own pages before its title says so: the next scan reads it again
        if matches!(name, "input" | "act" | "web") {
            crate::web::forget_own_pages();
        }
        let r = match before {
            Some(b) => changes::tell(ctx, b, r),
            None => r,
        };
        // the owner's windows brought forward to be read go back where they were
        let mut r = r;
        if let Some(note) = crate::win::put_back() {
            r.prefix(&note);
        }
        if ctx.cli {
            ctx.refs.save();
        }
        r
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, args, t);
        Res::err(format!(
            "{} runs on Windows only",
            crate::ext::brand().program
        ))
    }
}

// ---------- the tools' code, one file per area ----------

mod schema;
pub use schema::{DESKTOP_DESC, TOOLS, WINDOW_DESC, obj, obj_free};

#[cfg(windows)]
mod act;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
pub mod changes;
#[cfg(windows)]
mod look;
#[cfg(windows)]
mod record;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod wait;

/// Every tool's code under one path (`tools::run::launch`), whichever file it lives in.
#[cfg(windows)]
pub mod run {
    pub use super::act::*;
    pub use super::apps::*;
    pub use super::look::*;
    pub use super::record::*;
    pub use super::sys::*;
    pub use super::wait::*;
}

/// A tool only the tests have: it waits `ms` (as a request, so a cancel ends it) and says
/// which desktop it ran on and when it began and ended.
#[cfg(all(test, windows))]
static TEST_TOOLS: &[Tool] = &[
    Tool {
        name: "test_panic",
        title: "Test panic",
        summary: "tests only",
        description: "Panics (tests only): the worker it ran on must go on.",
        help: "",
        examples: &[],
        read_only: true,
        destructive: false,
        schema: || obj(json!({}), &[]),
        run: |_, _| panic!("a test tool's panic"),
    },
    Tool {
        name: "test_wait",
        title: "Test wait",
        summary: "tests only",
        description: "Waits ms milliseconds and says on which desktop it ran (tests only).",
        help: "",
        examples: &[],
        read_only: true,
        destructive: false,
        schema: || {
            obj(
                json!({"ms": {"type": "integer"}, "tag": {"type": "string"}}),
                &[],
            )
        },
        run: |ctx, a| {
            let ms = arg_i64(a, "ms").unwrap_or(0).max(0) as u64;
            let began = std::time::Instant::now();
            let ended = crate::wait::until(
                std::time::Duration::from_millis(ms),
                std::time::Duration::from_millis(50),
                None,
                || None::<()>,
            );
            let _ = ended;
            if ctx.cancel.is_set() {
                return Err("cancelled".into());
            }
            Ok(Res::text(format!(
                "{} {} {}",
                crate::desktop::here_key(),
                arg_str(a, "tag").unwrap_or(""),
                began.elapsed().as_millis()
            )))
        },
    },
];
#[cfg(all(test, not(windows)))]
static TEST_TOOLS: &[Tool] = &[];

#[cfg(all(test, windows))]
mod tests {
    use serde_json::json;

    #[test]
    fn a_screen_saver_is_ended_only_for_calls_that_need_the_desktop() {
        for n in super::SAVER_ENDS {
            assert!(super::find(n).is_some(), "{n} is no tool");
            assert!(!super::DESKTOP_FREE.contains(n), "{n} looks at no desktop");
        }
        // overview only describes: it says a saver is up and leaves it
        assert!(!super::SAVER_ENDS.contains(&"overview"));
        // a recording of the owner's screen would be of the saver (and end at once as locked)
        assert!(super::SAVER_ENDS.contains(&"record"));
    }

    /// With no extension, `desktop=session` has nowhere to go: it says so instead of running.
    #[test]
    fn desktop_session_with_no_extension_says_there_is_none() {
        let mut ctx = super::Ctx::new(false);
        let r = super::call(&mut ctx, "overview", json!({"desktop": "session"}));
        assert!(r.error);
        assert!(
            super::text_of(&r).contains("has no AI session"),
            "{}",
            super::text_of(&r)
        );
    }

    /// An argument the tool doesn't take is an error naming the ones it does.
    #[test]
    fn an_unknown_argument_is_refused_with_the_known_ones() {
        let mut ctx = super::Ctx::new(false);
        let r = super::call(
            &mut ctx,
            "find_elements",
            json!({"window": "x", "label": "Copy"}),
        );
        let t = super::text_of(&r);
        assert!(r.error && t.contains("label") && t.contains("name"), "{t}");
        // the tools that look at no desktop don't advertise one, and one given is let pass
        let schema = (super::find("processes").unwrap().schema)();
        assert!(schema["properties"].get("desktop").is_none());
        let r = super::call(&mut ctx, "system", json!({"desktop": "real"}));
        assert!(!r.error, "{}", super::text_of(&r));
    }

    /// A number or a boolean given for a text argument is that text.
    #[test]
    fn numbers_for_text_arguments_become_text() {
        let t = super::find("act").unwrap();
        let mut a = json!({"value": 42, "name": true, "times": 3, "window": 12});
        super::normalize_args(t, &mut a);
        assert_eq!(a["value"], "42");
        assert_eq!(a["name"], "true");
        assert_eq!(a["times"], 3, "an integer argument stays a number");
        assert_eq!(a["window"], 12, "a handle may be a number");
    }

    /// A desktop name that names no desktop is an error listing what exists: no new empty
    /// desktop is made for it (only launch makes one).
    /// `web window=` goes to the owner's desktop, where the lent browser is, whether the call
    /// says so or not; without a window `web` is clippy's own browser, hidden, whatever it says.
    #[test]
    fn web_with_a_window_goes_to_the_lent_browser_and_without_one_stays_hidden() {
        let ctx = super::Ctx::new(false);
        let lane = |mut a: serde_json::Value| match super::route(&ctx, "web", &mut a) {
            Ok(super::Lane::Real { .. }) => "real",
            Ok(super::Lane::Hidden(_)) => "hidden",
            Ok(_) => "other",
            Err(_) => "refused",
        };
        let read = json!({"action": "read", "window": "0x890C18"});
        assert_eq!(lane(read.clone()), "real");
        let mut said = read;
        said["desktop"] = json!("real");
        assert_eq!(lane(said), "real");
        assert_eq!(lane(json!({"action": "read"})), "hidden");
        assert_eq!(lane(json!({"action": "read", "desktop": "real"})), "hidden");
    }

    #[test]
    fn a_misspelled_desktop_is_not_made() {
        let mut ctx = super::Ctx::new(false);
        let odd = format!("clippy-typo-{}", std::process::id());
        let r = super::call(&mut ctx, "overview", json!({"desktop": odd}));
        let t = super::text_of(&r);
        assert!(r.error && t.contains("no desktop"), "{t}");
        // what to say names the hidden desktop whatever the switch makes the default
        assert!(
            t.contains("desktop=headless") && !t.contains("the default"),
            "{t}"
        );
        assert!(crate::desktop::Desk::open(&odd).is_none(), "it was made");
    }

    /// An MCP context's default desktop: the switch read at every call while it says the
    /// owner's screen, kept once it has said the hidden desktop.
    #[test]
    fn the_default_is_pinned_to_the_hidden_desktop_only() {
        let pin = std::sync::OnceLock::new();
        // off: the owner's screen, and read again at the next call
        assert!(!super::pinned_default(&pin, || false));
        assert!(pin.get().is_none());
        // turned on mid-session: the next call goes to the hidden desktop...
        assert!(super::pinned_default(&pin, || true));
        // ... and stays there when it is turned off again
        assert!(super::pinned_default(&pin, || false));
        assert!(super::pinned_default(&pin, || panic!(
            "not read once pinned"
        )));
    }

    /// With "Headless apps" off, a call that names no desktop says it ran on the owner's
    /// screen; one that names it doesn't.
    #[test]
    fn a_call_on_the_owners_screen_by_the_switch_says_so() {
        let mut ctx = super::Ctx::new(false);
        let pin = ctx.pin.clone().unwrap();
        // (the switch as off for this context: the code itself never pins the owner's screen)
        let _ = pin.set(false);
        let r = super::call(&mut ctx, "test_wait", json!({}));
        assert!(
            super::text_of(&r).starts_with("On the owner's screen (Headless apps is off"),
            "{}",
            super::text_of(&r)
        );
        let r = super::call(&mut ctx, "test_wait", json!({"desktop": "real"}));
        assert!(!super::text_of(&r).contains("Headless apps is off"));
        // the command line reads it at every call
        assert!(super::Ctx::new(true).pin.is_none());
    }

    /// A tool that panics on a desktop's worker is answered as an error, and that desktop's
    /// next call is answered as ever.
    #[test]
    fn a_panic_in_a_tool_leaves_its_desktops_worker_going() {
        if !crate::live_test::live_desktop("a_panic_in_a_tool_leaves_its_desktops_worker_going") {
            return;
        }
        let d = format!("clippy-panic-{}", std::process::id());
        let _keep = crate::desktop::Desk::create(&d).unwrap();
        let mut ctx = super::Ctx::new(false);
        let r = super::call(&mut ctx, "test_panic", json!({"desktop": d}));
        let t = super::text_of(&r);
        assert!(
            r.error && t.contains("test_panic failed inside") && t.contains("a test tool's panic"),
            "{t}"
        );
        let r = super::call(&mut ctx, "test_wait", json!({"desktop": d, "tag": "after"}));
        assert!(
            !r.error && super::text_of(&r).contains("after"),
            "{}",
            super::text_of(&r)
        );
    }

    /// Tool annotations: a title each, the destructive ones marked, reads idempotent, only the
    /// web open-world. A hint left out is the protocol's default (readOnlyHint false,
    /// destructiveHint true, idempotentHint false, openWorldHint true).
    #[test]
    fn every_tool_says_what_kind_it_is() {
        let l = crate::mcp::tool_list();
        for t in l["tools"].as_array().unwrap() {
            assert!(!t["title"].as_str().unwrap_or("").is_empty(), "{t}");
            let mut a = serde_json::Map::new();
            for (k, d) in [
                ("readOnlyHint", false),
                ("destructiveHint", true),
                ("idempotentHint", false),
                ("openWorldHint", true),
            ] {
                a.insert(
                    k.into(),
                    t["annotations"].get(k).cloned().unwrap_or(json!(d)),
                );
            }
            let a = serde_json::Value::Object(a);
            let name = t["name"].as_str().unwrap();
            if [
                "apps",
                "window",
                "input",
                "clipboard",
                "act",
                "launch",
                "web",
            ]
            .contains(&name)
            {
                assert_eq!(a["destructiveHint"], true, "{name}");
            }
            // (destructiveHint means something only when readOnlyHint is false)
            if a["readOnlyHint"] == true {
                assert_eq!(a["idempotentHint"], true, "{name}");
            }
            let tool = super::find(name).unwrap();
            assert_eq!(a["readOnlyHint"], tool.read_only, "{name}");
            if !tool.read_only {
                assert_eq!(a["destructiveHint"], tool.destructive, "{name}");
            }
            assert_eq!(a["openWorldHint"], name == "web", "{name}");
        }
    }
}
