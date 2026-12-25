//! The program's command line: `serve` speaks MCP over stdio (one JSON-RPC message per line);
//! `<tool> [json | key=value ...]` runs one tool from a shell and prints its answer, so a headless
//! agent with no MCP server configured can use it through its shell. `tools` lists them.

use crate::ext::{Ext, brand, ext};
use crate::{install, mcp, tools};
use serde_json::{Map, Value};
use std::io::Write;

/// The commands of the program itself (not tools), for `help` and the nearest-name hint.
const COMMANDS: &[&str] = &[
    "serve",
    "install",
    "uninstall",
    "mcp-config",
    "doctor",
    "headless",
    "devtools",
    "browser",
    "asks",
    "tools",
    "help",
    "call",
];

fn usage() -> String {
    let p = brand().program;
    let (on_path, no_path) = if ext().add_to_path {
        (
            ", put it on your Path",
            format!("{p} install --no-path        leave your Path alone\n"),
        )
    } else {
        ("", String::new())
    };
    let mut s = format!(
        "{p} {} - eyes and hands on the Windows desktop for AI agents (MCP server + CLI)\n\n\
         {p} serve                    MCP over stdio (claude mcp add clippy -- {p} serve)\n\
         {p} install [--no-mcp]       copy to %LOCALAPPDATA%\\{}, write the skill, register the MCP server{on_path}\n\
         {p} install --replace        also in place of another program's MCP server named clippy\n\
         {no_path}\
         {p} uninstall [--purge]      remove the MCP entries, the skill and the program (--purge: settings too)\n\
         {p} mcp-config               print the MCP server entry for another client\n\
         {p} doctor                   check what the tools need on this PC, one line each\n\
         {p} headless [on|off]        the Headless apps setting (on: tools work on a hidden desktop)\n\
         {p} devtools [on|off]        whether clippy's browser has a DevTools port (on: live page pictures)\n\
         {p} browser [name|path|auto] which browser web uses (auto: the PC's default), and the ones found\n\
         {p} asks [post|upload on|off] the owner's questions before a post or an upload (on)\n",
        brand().version,
        brand().bin_dir
    );
    for c in ext().commands {
        if let Some(u) = c.usage {
            // each line starts at the margin, as the lines above do
            for l in u.lines() {
                s.push_str(l.trim_start());
                s.push('\n');
            }
        }
    }
    s.push_str(&format!(
        "{p} tools                    list the tools\n\
         {p} help [tool]              this text, or one tool's arguments and examples (also {p} <tool> --help)\n\
         {p} <tool> [json|key=value]  run one tool; pictures go to out=<file> or a temp file (record: out= is its video)\n\
         {p} --version                print the version\n\n\
         {agent}=<id>: the agent whose hidden desktop a call uses (default: the coding agent\n\
         this command runs under, past a wrapper such as `timeout`; with none, the terminal it\n\
         is typed in: every command there shares one hidden desktop, another terminal has its own)\n\n",
        agent = brand().env("AGENT")
    ));
    s.push_str(&tool_list());
    s
}

/// The tools, a line each.
fn tool_list() -> String {
    let mut s = format!(
        "Tools ({} help <tool>: its arguments and examples):\n",
        brand().program
    );
    for t in tools::all() {
        s.push_str(&format!("  {:<14} {}\n", t.name, t.summary));
    }
    s
}

/// Edit distance between two names (pure).
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(!ca.eq_ignore_ascii_case(cb));
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The name of `names` nearest to `asked` (pure).
pub fn nearest<'a>(asked: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    names.into_iter().min_by_key(|n| {
        // a name that starts with what was asked ("screen" for screenshot) comes first
        let prefix = n.starts_with(&asked.to_ascii_lowercase());
        (usize::from(!prefix), distance(asked, n))
    })
}

/// Text wrapped to `width` columns, every line after the first indented by `indent` (pure).
fn wrap(text: &str, indent: usize, width: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::new();
    for (k, para) in text.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
            out.push_str(&pad);
        }
        let mut col = indent;
        let mut first = true;
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            if !first && col + 1 + word.chars().count() > width {
                out.push('\n');
                out.push_str(&pad);
                col = indent;
                first = true;
            }
            if !first {
                out.push(' ');
                col += 1;
            }
            out.push_str(word);
            col += word.chars().count();
            first = false;
        }
    }
    out
}

/// A schema property's kind in words: its type, required, enum, limits and default (pure).
fn kind_words(p: &Value, required: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    let ty = match &p["type"] {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" or "),
        _ => "any".into(),
    };
    let ty = if ty.contains("array") {
        let item = p["items"]["type"].as_str().unwrap_or("any");
        let mut t = ty.replace("array", &format!("array of {item}"));
        match (p["minItems"].as_u64(), p["maxItems"].as_u64()) {
            (Some(a), Some(b)) if a == b => t.push_str(&format!(" ({a} items)")),
            (_, Some(b)) => t.push_str(&format!(" (at most {b})")),
            _ => {}
        }
        t
    } else {
        ty
    };
    parts.push(ty);
    if required {
        parts.push("required".into());
    }
    if let Some(e) = p["enum"].as_array() {
        let vals: Vec<String> = e
            .iter()
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
            .collect();
        parts.push(format!("one of: {}", vals.join(" | ")));
    }
    match (&p["minimum"], &p["maximum"]) {
        (Value::Number(a), Value::Number(b)) => parts.push(format!("{a} to {b}")),
        (Value::Number(a), _) => parts.push(format!("at least {a}")),
        (_, Value::Number(b)) => parts.push(format!("at most {b}")),
        _ => {}
    }
    if let Some(d) = p.get("default") {
        parts.push(format!(
            "default {}",
            d.as_str().map_or_else(|| d.to_string(), str::to_string)
        ));
    }
    parts.join(", ")
}

/// What `help <tool>` prints: the description, every parameter, the longer notes and the
/// examples (pure).
pub fn tool_help(t: &tools::Tool, program: &str) -> String {
    const W: usize = 100;
    let mut s = format!(
        "{} - {}\n\n{}\n",
        t.name,
        t.title,
        wrap(t.description, 0, W)
    );
    let schema = (t.schema)();
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if let Some(props) = schema["properties"].as_object().filter(|p| !p.is_empty()) {
        s.push_str("\nArguments:\n");
        for (k, p) in props {
            s.push_str(&format!(
                "  {k:<16} {}\n",
                wrap(&kind_words(p, required.contains(&k.as_str())), 19, W)
            ));
            if let Some(d) = p["description"].as_str().filter(|d| !d.is_empty()) {
                s.push_str(&format!("  {:<16} {}\n", "", wrap(d, 19, W)));
            }
        }
    }
    if !t.help.trim().is_empty() {
        s.push_str(&format!("\n{}\n", wrap(t.help.trim(), 0, W)));
    }
    if !t.examples.is_empty() {
        s.push_str("\nExamples:\n");
        for e in t.examples {
            s.push_str(&format!("  {program} {} {e}\n", t.name));
        }
    }
    s
}

/// `help [tool]`: the usage, or one tool's help; an unknown name gets the nearest.
fn help(name: Option<&str>) -> i32 {
    let Some(name) = name else {
        print!("{}", usage());
        return 0;
    };
    if let Some(t) = tools::find(name) {
        print!("{}", tool_help(t, brand().program));
        return 0;
    }
    if name == "asks" {
        println!("{}", asks_help_text(brand().program));
        return 0;
    }
    if COMMANDS.contains(&name) || ext().commands.iter().any(|c| c.name == name) {
        print!("{}", usage());
        return 0;
    }
    match nearest(name, tools::all().map(|t| t.name)) {
        Some(n) => eprintln!(
            "no tool {name}: did you mean {n}? ({} tools lists them)",
            brand().program
        ),
        None => eprintln!("no tool {name}"),
    }
    2
}

/// A first word that is no command and no tool: said, with the nearest name when one is close.
fn unknown(word: &str) -> i32 {
    let names = COMMANDS
        .iter()
        .copied()
        .chain(tools::all().map(|t| t.name))
        .chain(ext().commands.iter().map(|c| c.name));
    let p = brand().program;
    match nearest(word, names).filter(|n| distance(word, n) <= 2) {
        Some(n) => {
            eprintln!("{word}: no such command or tool: did you mean {n}? ({p} help lists them)")
        }
        None => eprintln!("{word}: no such command or tool ({p} help lists them)"),
    }
    2
}

/// `-h` / `--help` after a tool's name.
fn asks_help(rest: &[String]) -> bool {
    rest.first()
        .is_some_and(|a| matches!(a.as_str(), "--help" | "-h" | "/?"))
}

/// [`parse_args`] for tool `name`: a value is read as its schema says. A text argument stays
/// text whatever it looks like (`name=2024`, `value=true`, `text=[x]`); an integer, boolean or
/// array one is read as JSON.
pub fn parse_tool_args(name: &str, rest: &[String]) -> Result<Map<String, Value>, String> {
    let mut m = parse_args(rest)?;
    let Some(t) = tools::find(name) else {
        return Ok(m);
    };
    if rest.len() == 1 && rest[0].trim_start().starts_with('{') {
        return Ok(m);
    }
    let schema = (t.schema)();
    for a in rest {
        let Some((k, v)) = a.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let types = tools::prop_types(&schema, k);
        if !types.is_empty() && types.iter().all(|t| t == "string") {
            m.insert(k.to_string(), Value::String(v.to_string()));
        }
    }
    Ok(m)
}

/// `key=value` pairs (or one JSON object) into tool arguments. Values that parse as JSON keep
/// their type (`depth=3`, `marks=true`, `region=[0,0,800,600]`), anything else is a string.
pub fn parse_args(rest: &[String]) -> Result<Map<String, Value>, String> {
    if rest.len() == 1 && rest[0].trim_start().starts_with('{') {
        return match serde_json::from_str::<Value>(&rest[0]) {
            Ok(Value::Object(m)) => Ok(m),
            _ => Err("arguments: not a JSON object".into()),
        };
    }
    let mut m = Map::new();
    for a in rest {
        let Some((k, v)) = a.split_once('=') else {
            return Err(format!("argument {a:?}: expected key=value"));
        };
        let val = match serde_json::from_str::<Value>(v) {
            Ok(
                j @ (Value::Number(_)
                | Value::Bool(_)
                | Value::Array(_)
                | Value::Object(_)
                | Value::Null),
            ) => j,
            _ => Value::String(v.to_string()),
        };
        m.insert(k.trim().to_string(), val);
    }
    Ok(m)
}

fn run_cli(name: &str, rest: &[String]) -> i32 {
    let mut args = match parse_tool_args(name, rest) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    // `record`'s out is its video file, not where pictures go
    let out_path = if name == "record" {
        None
    } else {
        args.remove("out")
            .and_then(|v| v.as_str().map(str::to_string))
    };
    let mut ctx = tools::Ctx::new(true);
    let res = tools::call(&mut ctx, name, Value::Object(args));
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    let mut images = 0;
    for part in &res.parts {
        match part {
            tools::Part::Text(t) => {
                let _ = writeln!(o, "{t}");
            }
            tools::Part::Image { mime, data } => {
                let ext = if *mime == "image/png" { "png" } else { "jpg" };
                let path = match (&out_path, images) {
                    (Some(p), 0) => p.clone(),
                    (Some(p), n) => format!("{p}.{n}.{ext}"),
                    (None, _) => {
                        let stamp = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        std::env::temp_dir()
                            .join(brand().temp(&format!("{stamp}-{images}.{ext}")))
                            .display()
                            .to_string()
                    }
                };
                images += 1;
                match std::fs::write(&path, data) {
                    Ok(()) => {
                        let _ = writeln!(o, "image: {path}");
                    }
                    Err(e) => {
                        let _ = writeln!(o, "image not saved ({path}): {e}");
                    }
                }
            }
        }
    }
    if res.error { 1 } else { 0 }
}

/// `install [--no-mcp]`: the program to `%LOCALAPPDATA%\<bin folder>`, the skill, and the MCP
/// server at user scope for Claude Code and Codex (install.rs). Again after a rebuild is
/// harmless. `--home` / `--local` name other folders (the tests'): never the owner's own.
fn install(rest: &[String]) -> i32 {
    if let Some(code) = not_run("install", rest, &["--no-mcp", "--replace", "--no-path"]) {
        return code;
    }
    let flag = |name: &str| {
        rest.iter()
            .position(|a| a == name)
            .and_then(|i| rest.get(i + 1))
            .map(std::path::PathBuf::from)
    };
    let from_env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from);
    let (Some(local), Some(home)) = (
        flag("--local").or_else(|| from_env("LOCALAPPDATA")),
        flag("--home").or_else(|| from_env("USERPROFILE")),
    ) else {
        eprintln!("LOCALAPPDATA / USERPROFILE not set");
        return 1;
    };
    let Ok(me) = std::env::current_exe() else {
        eprintln!("can't find this program");
        return 1;
    };
    let places = install::Places {
        home,
        local,
        env: ext().install_env.map(|f| f(rest)).unwrap_or_default(),
    };
    let mut store = path_store(rest);
    let opts = install::Opts {
        register: !rest.iter().any(|a| a == "--no-mcp"),
        replace: rest.iter().any(|a| a == "--replace"),
        path: store
            .as_mut()
            .map(|s| &mut **s as &mut dyn install::PathStore),
    };
    match install::run_with(&me, &places, opts) {
        Ok(report) => {
            for l in report.lines {
                println!("{l}");
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `install` / `uninstall` asked for help, or given an argument they do not know: the exit
/// code, and NOTHING is changed (as built, `install --help` installed: the flag was ignored).
/// `plain` are the command's own switches; the folders' flags and the program's own
/// ([`Ext::install_flags`]) each take a value.
fn not_run(command: &str, rest: &[String], plain: &[&str]) -> Option<i32> {
    if rest
        .iter()
        .any(|a| matches!(a.as_str(), "--help" | "-h" | "/?" | "help"))
    {
        return Some(help(None));
    }
    let mut i = 0;
    while let Some(a) = rest.get(i).map(String::as_str) {
        if plain.contains(&a) {
            i += 1;
        } else if matches!(a, "--local" | "--home" | "--path-key")
            || ext().install_flags.contains(&a)
        {
            i += 2;
        } else {
            let p = brand().program;
            eprintln!("{p} {command}: unknown argument {a}: nothing was changed ({p} help)");
            return Some(2);
        }
    }
    None
}

/// The user's `Path` that `install` / `uninstall` change, when the brand wants it there: None
/// with `--no-path`, and with `--home` / `--local` (the tests' folders: the real `Path` is never
/// touched for them) unless `--path-key <key under HKCU>` names a stand-in.
fn path_store(rest: &[String]) -> Option<Box<dyn install::PathStore>> {
    let has = |f: &str| rest.iter().any(|a| a == f);
    if !ext().add_to_path || has("--no-path") {
        return None;
    }
    #[cfg(windows)]
    {
        let named = rest
            .iter()
            .position(|a| a == "--path-key")
            .and_then(|i| rest.get(i + 1));
        if let Some(key) = named {
            return Some(Box::new(install::RegPath {
                key: key.clone(),
                announce: false,
            }));
        }
        if has("--home") || has("--local") {
            return None;
        }
        Some(Box::new(install::RegPath::user()))
    }
    #[cfg(not(windows))]
    None
}

/// The folders `install` / `uninstall` work in: `--local` / `--home` (the tests'), else the
/// user's own.
fn folders(rest: &[String]) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let flag = |name: &str| {
        rest.iter()
            .position(|a| a == name)
            .and_then(|i| rest.get(i + 1))
            .map(std::path::PathBuf::from)
    };
    let from_env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from);
    Some((
        flag("--local").or_else(|| from_env("LOCALAPPDATA"))?,
        flag("--home").or_else(|| from_env("USERPROFILE"))?,
    ))
}

/// `uninstall [--purge]` (install.rs `uninstall`).
fn uninstall(rest: &[String]) -> i32 {
    if let Some(code) = not_run("uninstall", rest, &["--purge", "--no-path"]) {
        return code;
    }
    let Some((local, home)) = folders(rest) else {
        eprintln!("LOCALAPPDATA / USERPROFILE not set");
        return 1;
    };
    let places = install::Places {
        home,
        local,
        env: Vec::new(),
    };
    let mut store = path_store(rest);
    match install::uninstall_with(
        &places,
        rest.iter().any(|a| a == "--purge"),
        store
            .as_mut()
            .map(|s| &mut **s as &mut dyn install::PathStore),
    ) {
        Ok(report) => {
            for l in report.lines {
                println!("{l}");
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// `mcp-config`: the MCP server entry naming the installed program, for any client.
fn mcp_config(rest: &[String]) -> i32 {
    let Some((local, _)) = folders(rest) else {
        eprintln!("LOCALAPPDATA not set");
        return 1;
    };
    println!("{}", install::mcp_config(&local));
    0
}

/// What the setting IS (either switch off is off), and which switch holds it off.
#[cfg(windows)]
fn headless_line() -> String {
    use crate::desktop;
    if desktop::headless_enabled() {
        return "Headless apps: on".into();
    }
    match desktop::headless_off_by() {
        Some(by) => format!("Headless apps: off (by {by})"),
        None => format!("Headless apps: off ({})", brand().env("HEADLESS")),
    }
}

/// `headless [on|off|status]`: the "Headless apps" setting (on unless turned off).
#[cfg(windows)]
fn headless_cmd(arg: Option<&str>) -> i32 {
    match arg {
        Some("on") | Some("off") => {
            let on = arg == Some("on");
            match crate::desktop::set_headless_enabled(on) {
                Ok(()) => {
                    println!("{}", headless_line());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        None | Some("status") => {
            println!("{}", headless_line());
            0
        }
        Some(o) => {
            eprintln!("headless {o}: on, off or status");
            2
        }
    }
}

/// What the DevTools setting is, as `devtools` and `doctor` say it.
#[cfg(windows)]
pub fn devtools_line() -> String {
    if crate::desktop::devtools_enabled() {
        "DevTools: on (clippy's browser gets a DevTools port on 127.0.0.1 for its page's live picture; any program on this PC can use that port while the browser runs)".into()
    } else {
        "DevTools: off (clippy's browser gets no DevTools port; a picture of its page on the hidden desktop is a still)".into()
    }
}

/// `devtools [on|off|status]`: whether clippy's browser is started with a DevTools port.
#[cfg(windows)]
fn devtools_cmd(arg: Option<&str>) -> i32 {
    match arg {
        Some("on") | Some("off") => {
            let on = arg == Some("on");
            if let Err(e) = crate::desktop::set_devtools_enabled(on) {
                eprintln!("{e}");
                return 1;
            }
            println!("{}", devtools_line());
            if !on && crate::web::running_with_port() {
                println!(
                    "clippy's browser is running with its port: it keeps it until it is closed ({} web action=close)",
                    brand().program
                );
            }
            0
        }
        None | Some("status") => {
            println!("{}", devtools_line());
            0
        }
        Some(o) => {
            eprintln!("devtools {o}: on, off or status");
            2
        }
    }
}

/// `browser [<name>|<path>|auto]`: which browser `web` uses and every supported one found, or
/// set it. The words after `browser` are one path (a path may hold spaces).
#[cfg(windows)]
fn browser_cmd(rest: &[String]) -> i32 {
    let word = rest.join(" ");
    let word = word.trim();
    if word.is_empty() || word.eq_ignore_ascii_case("status") {
        println!("{}", crate::browser::report());
        return 0;
    }
    match crate::browser::set(word) {
        Ok(None) => {
            println!(
                "web has no browser now (setting: {}): {}",
                crate::browser::setting(),
                crate::browser::chosen().err().unwrap_or_default()
            );
            0
        }
        Ok(Some(c)) => {
            println!(
                "web uses {}: {} (setting: {})",
                c.label(),
                c.path.display(),
                crate::browser::setting()
            );
            if let Some(running) = crate::web::running_browser()
                && !running.eq_ignore_ascii_case(&c.key)
            {
                println!(
                    "clippy's browser is running as {}: an agent with a page there stays in it until it closes the page; the next one gets {}",
                    crate::browser::by_key(&running).map_or(running.as_str(), |k| k.label),
                    c.kind.label
                );
            }
            0
        }
        Err(e) => {
            eprintln!("{e}");
            2
        }
    }
}

/// Why a change to the owner's questions is not taken: it is the OWNER's setting, typed in their
/// own terminal. Refused when a coding agent is above this process (its shell tool); over MCP
/// there is no way to it at all. `by_agent` is asked only for a change.
pub fn asks_refusal(change: bool, by_agent: impl FnOnce() -> bool) -> Option<String> {
    (change && by_agent()).then(|| {
        format!(
            "the questions are the owner's own setting: they run `{} asks post|upload on|off` themselves, in their own terminal",
            brand().program
        )
    })
}

/// `help asks`: the switches, who may turn them, and what that check is worth.
fn asks_help_text(p: &str) -> String {
    format!(
        "{p} asks                       the owner's questions and whether each is asked\n\
         {p} asks post on|off           ask before a press that posts or sends as the owner\n\
         {p} asks upload on|off         ask before a file of the owner's goes up to a site\n\n\
         The spend question has no off switch. A change is taken only when typed in the owner's own terminal: refused over MCP, under a coding agent (above it, in its environment, in an editor that runs one, a command it left running) and with input that is no console. {ASKS_HONEST}"
    )
}

/// What the switch's check guards, said plainly.
pub const ASKS_HONEST: &str = "This guards against an agent's own command, not against a program that edits the settings file.";

/// What `asks` lists: the three questions and whether each is asked.
#[cfg(windows)]
fn asks_lines() -> String {
    use crate::desktop::{Ask, asks};
    let state = |q: Ask| if asks(q) { "on" } else { "off" };
    format!(
        "spend: on (a press that spends the owner's money; no off switch)\npost: {} (a press that posts or sends as the owner)\nupload: {} (a file of the owner's going up to a site)",
        state(Ask::Post),
        state(Ask::Upload)
    )
}

/// `asks [post|upload on|off]`: the owner's questions before a post and an upload (both on
/// unless they turn one off); the spend question has no off switch.
#[cfg(windows)]
fn asks_cmd(rest: &[String]) -> i32 {
    use crate::desktop::Ask;
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let (q, on) = match words.as_slice() {
        [] | ["status"] => {
            println!("{}", asks_lines());
            return 0;
        }
        ["spend" | "spending" | "buy", ..] => {
            eprintln!(
                "the spend question has no off switch: every press that spends the owner's money asks them"
            );
            return 2;
        }
        [q @ ("post" | "upload"), v @ ("on" | "off")] => (
            if *q == "post" { Ask::Post } else { Ask::Upload },
            *v == "on",
        ),
        [q @ ("post" | "upload")] => {
            let q = if *q == "post" { Ask::Post } else { Ask::Upload };
            let on = crate::desktop::asks(q);
            println!("{}: {}", q.word(), if on { "on" } else { "off" });
            return 0;
        }
        _ => {
            eprintln!("asks: asks, asks post on|off, asks upload on|off");
            return 2;
        }
    };
    if let Some(why) = asks_refusal(true, crate::desktop::started_by_agent) {
        eprintln!("not changed: {why}");
        return 1;
    }
    if let Err(e) = crate::desktop::set_asks(q, on) {
        eprintln!("{e}");
        return 1;
    }
    println!("{}", asks_lines());
    0
}

/// Run one command line (the arguments after the program's name): its exit code.
pub fn run(argv: &[String]) -> i32 {
    let first = argv.first().map(String::as_str);
    let command = first.and_then(|c| ext().commands.iter().find(|x| x.name == c));
    match first {
        Some("serve") => {
            mcp::serve();
            0
        }
        Some("install") => install(&argv[1..]),
        Some("uninstall") => uninstall(&argv[1..]),
        Some("mcp-config") => mcp_config(&argv[1..]),
        _ if command.is_some() => (command.expect("found above").run)(&argv[1..]),
        #[cfg(windows)]
        Some("ghost-run") => crate::ghost::keeper_main(&argv[1..]),
        #[cfg(windows)]
        Some("signin-watch") => crate::signin::watch_main(&argv[1..]),
        #[cfg(windows)]
        Some("web-keep") => crate::share::keep_main(&argv[1..]),
        #[cfg(windows)]
        Some("headless") => headless_cmd(argv.get(1).map(String::as_str)),
        #[cfg(windows)]
        Some("devtools") => devtools_cmd(argv.get(1).map(String::as_str)),
        #[cfg(windows)]
        Some("browser") => browser_cmd(&argv[1..]),
        #[cfg(windows)]
        Some("asks") => asks_cmd(&argv[1..]),
        #[cfg(windows)]
        Some("doctor") => doctor(&argv[1..]),
        Some("tools") => {
            print!("{}", tool_list());
            0
        }
        Some("help" | "--help" | "-h" | "/?") => help(argv.get(1).map(String::as_str)),
        Some("--version" | "-V" | "version") => {
            println!("{} {}", brand().program, brand().version);
            0
        }
        Some("call") if argv.len() >= 2 && asks_help(&argv[2..]) => help(Some(&argv[1])),
        Some("call") if argv.len() >= 2 => run_cli(&argv[1], &argv[2..]),
        Some(name) if tools::find(name).is_some() && asks_help(&argv[1..]) => help(Some(name)),
        Some(name) if tools::find(name).is_some() => run_cli(name, &argv[1..]),
        None => {
            print!("{}", usage());
            0
        }
        Some(word) => unknown(word),
    }
}

/// `doctor`: what the tools need, checked (doctor.rs). `--home` / `--local` name the folders
/// `install` used (the tests').
#[cfg(windows)]
fn doctor(rest: &[String]) -> i32 {
    let Some((local, home)) = folders(rest) else {
        eprintln!("LOCALAPPDATA / USERPROFILE not set");
        return 1;
    };
    crate::doctor::run(&home, &local)
}

/// The whole program, for a `fn main`: sets `ext` (the extension, [`Ext::DEFAULT`] for plain
/// clippy), prepares the process, runs the command line (`serve`, a tool, `help`, `doctor`,
/// `install` ...) and exits with its code. See the crate's front page for an example.
pub fn main(ext: Ext) -> ! {
    crate::ext::set(ext);
    let argv: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    crate::util::process_setup();
    // what a run that died mid-recording left: its app unmuted, its scratch file gone
    #[cfg(windows)]
    crate::media::at_start();
    std::process::exit(run(&argv))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The post and upload questions are the owner's to turn off, in their own terminal: a
    /// change is refused when a coding agent is above the process, and no tool (MCP) changes
    /// them at all. A look at them is never refused.
    #[test]
    fn the_owners_questions_change_only_from_their_own_terminal() {
        let why = asks_refusal(true, || true).expect("refused under an agent");
        assert!(why.contains("in their own terminal"), "{why}");
        assert_eq!(asks_refusal(true, || false), None);
        assert_eq!(asks_refusal(false, || panic!("asked for a look")), None);
        assert!(COMMANDS.contains(&"asks"));
        assert!(tools::find("asks").is_none(), "no MCP way to the switches");
        assert!(
            tools::all().all(|t| !(t.schema)().to_string().contains("ask_post")),
            "no tool names the switch"
        );
    }

    /// `install --help` and a mistyped flag change nothing (as built both installed: into the
    /// user's own folders, over their skill file and onto their Path).
    #[test]
    fn install_and_uninstall_given_help_or_an_unknown_argument_change_nothing() {
        let dir = std::env::temp_dir().join(format!("clippy-cli-args-{}", std::process::id()));
        let (local, home) = (dir.join("local"), dir.join("home"));
        std::fs::create_dir_all(&local).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let at = |more: &[&str]| -> Vec<String> {
            let mut v: Vec<String> = more.iter().map(|s| s.to_string()).collect();
            v.extend(["--local".to_string(), local.display().to_string()]);
            v.extend(["--home".to_string(), home.display().to_string()]);
            v
        };
        let empty = |d: &std::path::Path| std::fs::read_dir(d).unwrap().next().is_none();
        for command in ["install", "uninstall"] {
            for (flag, code) in [
                ("--help", 0),
                ("-h", 0),
                ("/?", 0),
                ("--bogus", 2),
                ("now", 2),
            ] {
                assert_eq!(run(&at(&[command, flag])), code, "{command} {flag}");
                assert!(
                    empty(&local) && empty(&home),
                    "{command} {flag} wrote something"
                );
            }
        }
        // the flags it has are still taken, each with its value
        assert!(
            not_run(
                "install",
                &at(&["--no-mcp", "--replace", "--no-path"]),
                &["--no-mcp", "--replace", "--no-path"]
            )
            .is_none()
        );
        assert!(not_run("uninstall", &at(&["--purge"]), &["--purge", "--no-path"]).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn key_value_arguments_keep_their_types() {
        let a = parse_args(&[
            "depth=3".into(),
            "window=Notepad".into(),
            "marks=true".into(),
            "region=[1,2,3,4]".into(),
        ])
        .unwrap();
        assert_eq!(a["depth"], 3);
        assert_eq!(a["window"], "Notepad");
        assert_eq!(a["marks"], true);
        assert_eq!(a["region"][3], 4);
    }

    #[test]
    fn a_json_object_is_taken_whole() {
        let a = parse_args(&[r#"{"window":"x","depth":2}"#.into()]).unwrap();
        assert_eq!(a["depth"], 2);
    }

    /// A text argument stays text, whatever it looks like.
    #[test]
    fn a_text_argument_stays_text() {
        let a = parse_tool_args(
            "find_elements",
            &[
                "name=2024".into(),
                "window=12".into(),
                "max=3".into(),
                "value=true".into(),
            ],
        )
        .unwrap();
        assert_eq!(a["name"], "2024");
        assert_eq!(a["value"], "true");
        assert_eq!(a["max"], 3);
        // a window may be a handle number or text: as JSON says
        assert_eq!(a["window"], 12);
    }

    /// Every usage line starts at the margin.
    #[test]
    fn the_usage_lines_line_up() {
        for l in usage().lines().take_while(|l| !l.starts_with("Tools")) {
            assert!(!l.starts_with(' '), "{l:?}");
        }
        // every command of the program is in it
        for c in COMMANDS.iter().filter(|c| **c != "call") {
            assert!(
                usage().contains(&format!("clippy {c}")),
                "{c} is not in the usage"
            );
        }
        assert!(usage().contains("--version") && usage().contains(crate::VERSION));
    }

    /// An unknown name gets the nearest: a typo, a start of the name.
    #[test]
    fn an_unknown_name_gets_the_nearest() {
        let names = ["act", "apps", "screenshot", "ocr", "wait_for"];
        assert_eq!(nearest("ack", names), Some("act"));
        assert_eq!(nearest("screen", names), Some("screenshot"));
        assert_eq!(nearest("wiat_for", names), Some("wait_for"));
        assert_eq!(nearest("OCR", names), Some("ocr"));
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "abc"), 3);
    }

    fn sample_schema() -> Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": ["run", "stop"], "description": "What to do."},
                "seconds": {"type": "number", "minimum": 1, "maximum": 300, "default": 30, "description": "How long."},
                "region": {"type": "array", "items": {"type": "integer"}, "minItems": 4, "maxItems": 4},
                "window": {"type": ["string", "integer"]}
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    /// `help <tool>`: description, each argument with its type, required, choices, limits and
    /// default, the notes, the examples after the program's and tool's names.
    #[test]
    fn a_tools_help_has_every_argument_its_notes_and_examples() {
        const T: tools::Tool = tools::Tool {
            name: "sample",
            title: "Sample",
            summary: "a sample",
            description: "Does a sample thing.",
            help: "A longer note.",
            examples: &["action=run seconds=5", "action=stop"],
            read_only: true,
            destructive: false,
            schema: sample_schema,
            #[cfg(windows)]
            run: |_, _| Ok(tools::Res::text("")),
        };
        let h = tool_help(&T, "prog");
        assert!(
            h.starts_with("sample - Sample\n\nDoes a sample thing.\n"),
            "{h}"
        );
        for want in [
            "action           string, required, one of: run | stop",
            "What to do.",
            "seconds          number, 1 to 300, default 30",
            "region           array of integer (4 items)",
            "window           string or integer",
            "A longer note.",
            "  prog sample action=run seconds=5\n",
            "  prog sample action=stop\n",
        ] {
            assert!(h.contains(want), "{want:?} not in:\n{h}");
        }
        // a tool with no notes or examples has neither heading
        const U: tools::Tool = tools::Tool {
            help: "",
            examples: &[],
            ..T
        };
        let h = tool_help(&U, "prog");
        assert!(
            !h.contains("Examples:") && !h.contains("A longer note."),
            "{h}"
        );
    }

    #[test]
    fn long_text_is_wrapped_under_its_column() {
        let w = wrap("one two three four five six", 4, 14);
        assert_eq!(w, "one two\n    three four\n    five six");
        assert_eq!(wrap("a\nb", 2, 80), "a\n  b");
    }

    /// Every real tool's help is made (its schema reads), and names the tool.
    #[test]
    fn every_tool_has_a_help_page() {
        for t in tools::all() {
            let h = tool_help(t, "clippy");
            assert!(h.starts_with(t.name), "{h}");
            assert!(
                h.contains("Arguments:")
                    || (t.schema)()["properties"]
                        .as_object()
                        .is_none_or(|p| p.is_empty()),
                "{h}"
            );
        }
    }

    #[test]
    fn a_bare_word_is_refused() {
        assert!(parse_args(&["oops".into()]).is_err());
    }
}
