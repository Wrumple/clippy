//! `<program> install`: agents get clippy by default. Run by hand or by a build: the program is
//! copied out of the build folder, the skill is written, and the MCP server `clippy` is
//! registered at USER scope for Claude Code (`~/.claude.json`) and Codex (`~/.codex/config.toml`).
//!
//! Idempotent: a second run changes nothing. Every path is a parameter ([`Places`]), so the tests
//! run against a temporary HOME and never see the owner's real `~/.claude` or `~/.codex`. Only the
//! `clippy` entry is touched; every other server, setting and comment stays as it was, and a
//! `clippy` server of another program's is left whole unless `--replace` (its file is then saved
//! beside itself first). Where the brand wants it ([`crate::ext::Ext::add_to_path`]) the program's
//! folder goes on the user's `Path` ([`PathStore`]: the tests give one of their own).
//!
//! Codex's tool timeout is 60 s unless a server says more; a recording is up to two minutes, so
//! `tool_timeout_sec` is set where Codex reads it.

use crate::ext::{brand, ext};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// What Codex waits for one tool call of `clippy`: a 2 minute recording and the post, with room.
pub const CODEX_TOOL_TIMEOUT_S: u32 = 300;
pub const CODEX_STARTUP_TIMEOUT_S: u32 = 30;

/// The ghost apps' helper, built beside the program (`ghost.rs` `HELPER`).
const HELPER: &str = "clippy_ghost.dll";

/// The name the tool had before ([`crate::ext::Former`]): an install takes that name's server
/// entries, skill, program and settings folder along, so an agent doesn't get the same tools
/// twice. Only what the old install made: a server of that name counts when its command is the
/// old program.
fn former() -> Option<&'static crate::ext::Former> {
    ext().former.as_ref()
}

/// Whether a command (a server entry's `command`) is the old program.
fn old_program(command: &str) -> bool {
    let Some(f) = former() else {
        return false;
    };
    command
        .trim()
        .trim_matches('"')
        .to_ascii_lowercase()
        .replace('/', "\\")
        .rsplit('\\')
        .next()
        .is_some_and(|name| name == f.program.to_ascii_lowercase())
}

/// Whether `~/.claude.json` still carries the old name's entry.
fn claude_has_old(root: &Value) -> bool {
    former().is_some_and(|f| {
        root.pointer(&format!("/mcpServers/{}/command", f.server))
            .and_then(Value::as_str)
            .is_some_and(old_program)
    })
}

/// Where an install writes: all of it under these folders.
pub struct Places {
    /// `~` (Claude Code's `.claude.json` and `.claude\skills`, Codex's `.codex`).
    pub home: PathBuf,
    /// `%LOCALAPPDATA%` (the program goes to [`crate::ext::Brand::bin_dir`]).
    pub local: PathBuf,
    /// Environment variables the MCP server entry carries ([`crate::ext::Ext::install_env`]).
    pub env: Vec<(String, String)>,
}

/// What an install did, one line each.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub lines: Vec<String>,
}

/// What `install` is asked to do beyond copying the program and writing the skill.
#[derive(Default)]
pub struct Opts<'a> {
    /// Register the MCP server with Claude Code and Codex.
    pub register: bool,
    /// A server named `clippy` of another program's is put aside for this one (`--replace`).
    pub replace: bool,
    /// The user's `Path`, to put the program's folder on: None leaves it alone (`--no-path`,
    /// the tests, a brand that does not want it).
    pub path: Option<&'a mut dyn PathStore>,
}

/// Where the user's `Path` is kept: the real one is `HKCU\Environment` ([`RegPath`]); tests
/// give a key of their own.
pub trait PathStore {
    /// The value and its registry type (`REG_SZ` 1, `REG_EXPAND_SZ` 2); None: there is none.
    fn read(&self) -> Result<Option<(String, u32)>, String>;
    /// Write the value with that type.
    fn write(&mut self, value: &str, kind: u32) -> Result<(), String>;
    /// Tell running programs the environment changed (`WM_SETTINGCHANGE`).
    fn announce(&self) {}
}

/// `kind` of a `Path` that is not there yet: what Windows itself gives a user's `Path`.
pub const REG_EXPAND_SZ: u32 = 2;

/// The entries of a `Path` value equal to `dir`, as Windows reads them: case and a trailing
/// backslash aside, `%NAME%` expanded by `expand` (pure).
fn same_dir(entry: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> bool {
    let norm = |s: &str| {
        expand(s.trim().trim_matches('"'))
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    !entry.trim().is_empty() && norm(entry) == norm(dir)
}

/// `%NAME%` in `s` from this process's environment (a name it lacks stays as written).
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => {
                let name = &after[..j];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `old` with `dir` as its last entry; None when it is on it already (pure).
pub fn path_with(old: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Option<String> {
    if old.split(';').any(|e| same_dir(e, dir, expand)) {
        return None;
    }
    let kept = old.trim_end_matches(';');
    Some(if kept.trim().is_empty() {
        dir.to_string()
    } else {
        format!("{kept};{dir}")
    })
}

/// `old` without its entries that are `dir`; None when it has none (pure). Every other entry,
/// and how it is written, stays.
pub fn path_without(old: &str, dir: &str, expand: &dyn Fn(&str) -> String) -> Option<String> {
    let parts: Vec<&str> = old.split(';').collect();
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|e| !same_dir(e, dir, expand))
        .collect();
    (kept.len() != parts.len()).then(|| kept.join(";"))
}

/// The program's folder put on the user's `Path` (type kept, no second entry): the line the
/// install report gives.
fn add_to_path(store: &mut dyn PathStore, dir: &str) -> Result<String, String> {
    let (old, kind) = store.read()?.unwrap_or((String::new(), REG_EXPAND_SZ));
    match path_with(&old, dir, &expand_env) {
        None => Ok(format!("Path: {dir} is on your user Path already")),
        Some(new) => {
            store.write(&new, kind)?;
            store.announce();
            Ok(format!("Path: added {dir} to your user Path"))
        }
    }
}

/// The program's folder taken off the user's `Path`: the report's line, None when it was not on.
fn remove_from_path(store: &mut dyn PathStore, dir: &str) -> Result<Option<String>, String> {
    let Some((old, kind)) = store.read()? else {
        return Ok(None);
    };
    match path_without(&old, dir, &expand_env) {
        None => Ok(None),
        Some(new) => {
            store.write(&new, kind)?;
            store.announce();
            Ok(Some(format!("Path: removed {dir} from your user Path")))
        }
    }
}

/// The user's `Path` in the registry: `HKCU\<key>`'s `Path` value (`Environment` is the real
/// one; a test names a key of its own and no announcement is made).
#[cfg(windows)]
pub struct RegPath {
    pub key: String,
    pub announce: bool,
}

#[cfg(windows)]
impl RegPath {
    /// The user's own `Path` (`HKCU\Environment`), announced to running programs when changed.
    pub fn user() -> RegPath {
        RegPath {
            key: "Environment".into(),
            announce: true,
        }
    }
}

#[cfg(windows)]
impl PathStore for RegPath {
    fn read(&self) -> Result<Option<(String, u32)>, String> {
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
            RegGetValueW,
        };
        let key = crate::util::wide(&self.key);
        let name = crate::util::wide("Path");
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let mut kind = REG_VALUE_TYPE(0);
        let mut bytes = 0u32;
        // SAFETY: NUL-terminated names; the first call asks only the size, the second fills a
        // buffer of that size.
        unsafe {
            let r = RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(key.as_ptr()),
                windows::core::PCWSTR(name.as_ptr()),
                flags,
                Some(&mut kind),
                None,
                Some(&mut bytes),
            );
            if r == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if r != ERROR_SUCCESS {
                return Err(format!("the user's Path can't be read ({})", r.0));
            }
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
            let mut bytes = (buf.len() * 2) as u32;
            let r = RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(key.as_ptr()),
                windows::core::PCWSTR(name.as_ptr()),
                flags,
                Some(&mut kind),
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            );
            if r != ERROR_SUCCESS {
                return Err(format!("the user's Path can't be read ({})", r.0));
            }
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Ok(Some((String::from_utf16_lossy(&buf[..n]), kind.0)))
        }
    }

    fn write(&mut self, value: &str, kind: u32) -> Result<(), String> {
        use windows::Win32::Foundation::ERROR_SUCCESS;
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_VALUE_TYPE,
            RegCloseKey, RegCreateKeyExW, RegSetValueExW,
        };
        let key = crate::util::wide(&self.key);
        let name = crate::util::wide("Path");
        let data: Vec<u8> = crate::util::wide(value)
            .iter()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        let mut h = HKEY::default();
        // SAFETY: NUL-terminated names, a byte buffer of the length given; the key is closed.
        unsafe {
            let r = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(key.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut h,
                None,
            );
            if r != ERROR_SUCCESS {
                return Err(format!("the user's Path can't be written ({})", r.0));
            }
            let r = RegSetValueExW(
                h,
                windows::core::PCWSTR(name.as_ptr()),
                None,
                REG_VALUE_TYPE(kind),
                Some(&data),
            );
            let _ = RegCloseKey(h);
            if r != ERROR_SUCCESS {
                return Err(format!("the user's Path can't be written ({})", r.0));
            }
        }
        Ok(())
    }

    fn announce(&self) {
        if !self.announce {
            return;
        }
        use windows::Win32::UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        };
        let what = crate::util::wide("Environment");
        // SAFETY: a NUL-terminated string that outlives the call; at most 2 s for each window.
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(what.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                2000,
                None,
            );
        }
    }
}

/// The extension a file is written under before it is renamed over the real one.
fn tmp_ext() -> String {
    brand().temp("tmp")
}

/// A name in `path`'s folder no other writer uses: `<name>.<pid>-<random>.<tmp>` (two installs
/// at once each write their own).
fn tmp_path(path: &Path) -> PathBuf {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    let tag: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.{}-{tag}.{}", std::process::id(), tmp_ext()))
}

/// A file's text, "" when there is no file. Any other failure (no right to read it, a
/// folder by that name, text that isn't UTF-8) is an error: the install stops and writes
/// nothing, rather than replace a file it couldn't read with one of its own.
fn read_existing(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!(
            "{} can't be read ({e}): left as it is",
            path.display()
        )),
    }
}

/// What a file is now, to tell whether someone wrote it since: its length and write time.
fn stamp(path: &Path) -> Option<(u64, Option<std::time::SystemTime>)> {
    std::fs::metadata(path)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// A temp file that is deleted however the function that made it ends, unless it was renamed
/// into place ([`TmpFile::kept`]).
struct TmpFile(Option<PathBuf>);

impl TmpFile {
    fn beside(path: &Path) -> TmpFile {
        TmpFile(Some(tmp_path(path)))
    }
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }
    /// It is the real file now: not deleted.
    fn kept(mut self) {
        self.0 = None;
    }
}

impl Drop for TmpFile {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn atomic_write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    let tmp = TmpFile::beside(path);
    std::fs::write(tmp.path(), text).map_err(|e| format!("{}: {e}", tmp.path().display()))?;
    std::fs::rename(tmp.path(), path).map_err(|e| format!("{}: {e}", path.display()))?;
    tmp.kept();
    Ok(())
}

/// The file in the settings folder that lists the skill texts an install wrote (a hash of
/// each), so an uninstall takes out only a SKILL.md this program wrote.
const SKILL_RECORD: &str = "skills-written.txt";

/// A stable hash of a text (FNV-1a, 64 bits), as hex (pure).
fn text_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The hashes of the skill texts installs wrote (their record in folder `dir`).
fn skills_written(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(SKILL_RECORD))
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Whether a skill file's text is one this program wrote: today's text, one recorded, or an
/// earlier version of it (written before the record was kept): its front matter opens as this
/// program's does, name and the start of the description.
fn skill_is_ours(text: &str, record: &Path) -> bool {
    text == ext().skill
        || skills_written(record).contains(&text_hash(text))
        || same_head(text, ext().skill)
}

/// Whether two skill texts open alike: the `---` line, the `name:` line and the description's
/// first 60 characters (pure).
fn same_head(a: &str, b: &str) -> bool {
    let head = |t: &str| -> Option<String> {
        let mut l = t.lines();
        let (dash, name, desc) = (l.next()?, l.next()?, l.next()?);
        (dash.trim() == "---" && name.starts_with("name:") && desc.starts_with("description:"))
            .then(|| format!("{name}\n{}", desc.chars().take(60).collect::<String>()))
    };
    head(a).is_some_and(|h| Some(h) == head(b))
}

/// Write the skill at `skill` (its SKILL.md) and record that this program wrote it. A SKILL.md
/// there that this program didn't write is kept beside it as `SKILL.md.bak-<n>`, and said.
fn write_skill(skill: &Path, record: &Path, report: &mut Report) -> Result<(), String> {
    let text = ext().skill;
    match std::fs::read_to_string(skill) {
        Ok(old) if old != text && !skill_is_ours(&old, record) => {
            let back = (1..1000)
                .map(|n| skill.with_file_name(format!("SKILL.md.bak-{n}")))
                .find(|p| !p.exists())
                .ok_or_else(|| format!("{}: no free backup name", skill.display()))?;
            std::fs::copy(skill, &back).map_err(|e| format!("{}: {e}", back.display()))?;
            report.lines.push(format!(
                "a SKILL.md this program didn't write was there: kept as {}",
                back.display()
            ));
        }
        _ => {}
    }
    // recorded before it is written: an install stopped between the two leaves a file the
    // uninstall still knows
    let mut written = skills_written(record);
    let h = text_hash(text);
    if !written.contains(&h) {
        written.push(h);
        atomic_write(&record.join(SKILL_RECORD), &(written.join("\n") + "\n"))?;
    }
    atomic_write(skill, text)
}

/// Take out the skill folder `dir` when this program wrote its SKILL.md (`ours`): the file goes,
/// the folder only when nothing else is left in it. What stays is said.
fn remove_skill(dir: &Path, ours: &dyn Fn(&str) -> bool, report: &mut Report) {
    let file = dir.join("SKILL.md");
    let Ok(text) = std::fs::read_to_string(&file) else {
        return;
    };
    if !ours(&text) {
        report.lines.push(format!(
            "kept: {} (this program didn't write it)",
            file.display()
        ));
        return;
    }
    if std::fs::remove_file(&file).is_err() {
        report
            .lines
            .push(format!("kept: {} (can't be deleted)", file.display()));
        return;
    }
    if std::fs::remove_dir(dir).is_ok() {
        report
            .lines
            .push(format!("skill removed: {}", dir.display()));
    } else {
        report.lines.push(format!(
            "skill removed: {} (the folder stays: other files are in it)",
            file.display()
        ));
    }
}

/// Write `make(old text)` over `file`, where the old text is read now (none: ""): written
/// beside it and renamed over it only if the file is still what was read (its length and
/// write time); read and made again once if not. `make` returning None: nothing to write.
fn rewrite(
    file: &Path,
    make: &dyn Fn(&str) -> Result<Option<String>, String>,
) -> Result<bool, String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for _ in 0..2 {
        let before = stamp(file);
        let old = read_existing(file)?;
        let Some(text) = make(&old)? else {
            return Ok(false);
        };
        if text == old {
            return Ok(false);
        }
        // gone on every way out of here but the rename (an error reading the file again too)
        let tmp = TmpFile::beside(file);
        std::fs::write(tmp.path(), &text).map_err(|e| format!("{}: {e}", tmp.path().display()))?;
        if stamp(file) != before || read_existing(file)? != old {
            drop(tmp);
            std::thread::sleep(std::time::Duration::from_millis(150));
            continue;
        }
        std::fs::rename(tmp.path(), file).map_err(|e| format!("{}: {e}", file.display()))?;
        tmp.kept();
        return Ok(true);
    }
    Err(format!(
        "{} kept changing (another program is writing it): run the install again",
        file.display()
    ))
}

/// The `clippy` entry of Claude Code's `mcpServers`: this program and its env vars, and what
/// the owner put in the entry already (their own env vars, other keys) kept.
fn claude_entry(have: Option<&Value>, exe: &str, env: &[(String, String)]) -> Value {
    let mut entry = match have {
        Some(Value::Object(m)) => Value::Object(m.clone()),
        _ => json!({}),
    };
    entry["type"] = json!("stdio");
    entry["command"] = json!(exe);
    entry["args"] = json!(["serve"]);
    if !entry.get("env").is_some_and(Value::is_object) {
        entry["env"] = json!({});
    }
    for (k, v) in env {
        entry["env"][k] = json!(v);
    }
    entry
}

/// Whether `~/.claude.json` already carries this very entry. Then the file is NOT written: it
/// is Claude Code's own state file (sign-in, every project's history), every running session
/// rewrites it, and it is never spelled the way this program would spell it - as built, every
/// install wrote the whole file again and could drop what a session saved in between.
pub fn claude_current(old: &str, exe: &str, env: &[(String, String)]) -> bool {
    serde_json::from_str::<Value>(old).ok().is_some_and(|v| {
        let have = v.pointer("/mcpServers/clippy");
        !claude_has_old(&v) && have.is_some_and(|h| *h == claude_entry(Some(h), exe, env))
    })
}

/// Put the entry into `~/.claude.json`: nothing when it is there already; else the file as it
/// is NOW with the entry set, written beside it and renamed over it only if nobody wrote the
/// file in between (tried again: a session saving at that moment wins, then we do).
fn write_claude(
    file: &Path,
    exe: &str,
    env: &[(String, String)],
    clean: bool,
) -> Result<bool, String> {
    rewrite(file, &|old| {
        if claude_current(old, exe, env) {
            return Ok(None);
        }
        claude_json_with(old, exe, env, clean).map(Some)
    })
    .map_err(|e| {
        if e.contains("kept changing") {
            "~/.claude.json kept changing (Claude Code is writing it): run the install again".into()
        } else {
            e
        }
    })
}

/// `~/.claude.json` with `mcpServers.clippy` set to this program (every other key kept, in the
/// order it had).
pub fn claude_json(old: &str, exe: &str, env: &[(String, String)]) -> Result<String, String> {
    claude_json_with(old, exe, env, false)
}

/// [`claude_json`]; `clean`: the entry written new, nothing of the one there kept (it was
/// another program's: `--replace`).
pub fn claude_json_with(
    old: &str,
    exe: &str,
    env: &[(String, String)],
    clean: bool,
) -> Result<String, String> {
    let mut root: Value = if old.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(old)
            .map_err(|e| format!("~/.claude.json isn't JSON ({e}): left as it is"))?
    };
    let had_old = claude_has_old(&root);
    let obj = root
        .as_object_mut()
        .ok_or("~/.claude.json isn't an object: left as it is")?;
    let servers = obj
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    let servers = servers
        .as_object_mut()
        .ok_or("~/.claude.json's mcpServers isn't an object: left as it is")?;
    let have = if clean { None } else { servers.get("clippy") };
    let entry = claude_entry(have, exe, env);
    servers.insert("clippy".into(), entry);
    if had_old && let Some(f) = former() {
        servers.shift_remove(f.server);
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// A TOML basic string.
pub fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// What a TOML statement is.
#[derive(Debug, PartialEq)]
enum StmtKind {
    /// `[table]` or `[[array]]`.
    Header,
    /// `key = value`, every line of it (a multi-line array or string).
    Key(String),
    /// A comment or a blank line.
    Other,
}

/// One statement of a TOML file, as it is in the text.
#[derive(Debug)]
struct Stmt {
    /// Where it is in the text (its line ends included).
    start: usize,
    end: usize,
    kind: StmtKind,
    /// The table it is in (a header: its own name), dotted, quotes gone.
    table: String,
    /// A key: where its value starts, and where a comment after the value starts.
    value_at: usize,
    comment_at: Option<usize>,
}

/// Where a value being read is: inside brackets this deep, inside a multi-line string.
#[derive(Default)]
struct Scan {
    depth: i32,
    ml: Option<&'static str>,
    comment: Option<usize>,
}

impl Scan {
    /// Read `s` (it starts at `base` in the text) on from where the last line left off.
    fn line(&mut self, s: &str, base: usize) {
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if let Some(q) = self.ml {
                if q == "\"\"\"" && b[i] == b'\\' {
                    i += 2;
                } else if s[i..].starts_with(q) {
                    self.ml = None;
                    i += 3;
                } else {
                    i += 1;
                }
                continue;
            }
            match b[i] {
                b'#' => {
                    if self.depth == 0 {
                        self.comment = Some(base + i);
                    }
                    return;
                }
                q @ (b'"' | b'\'') => {
                    let three = if q == b'"' { "\"\"\"" } else { "'''" };
                    if s[i..].starts_with(three) {
                        self.ml = Some(three);
                        i += 3;
                        continue;
                    }
                    i += 1;
                    while i < b.len() && b[i] != b'\n' {
                        if q == b'"' && b[i] == b'\\' {
                            i += 2;
                            continue;
                        }
                        if b[i] == q {
                            break;
                        }
                        i += 1;
                    }
                }
                b'[' | b'{' => self.depth += 1,
                b']' | b'}' => self.depth -= 1,
                _ => {}
            }
            i += 1;
        }
    }
    fn open(&self) -> bool {
        self.depth > 0 || self.ml.is_some()
    }
}

/// A table header's name: `[ mcp_servers."clippy" ]` is `mcp_servers.clippy` (pure).
fn header_name(line: &str) -> String {
    let t = line.trim().trim_start_matches('[');
    t.split(']')
        .next()
        .unwrap_or("")
        .split('.')
        .map(|p| p.trim().trim_matches('"').trim_matches('\''))
        .collect::<Vec<_>>()
        .join(".")
}

/// A TOML text as its statements, in order, covering every byte of it (pure). Read as far as
/// an editor needs: headers, keys with their whole values (a multi-line array or string spans
/// lines), comments and blank lines.
fn toml_stmts(text: &str) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    let mut table = String::new();
    let mut scan = Scan::default();
    let mut off = 0;
    for line in text.split_inclusive('\n') {
        let at = off;
        off += line.len();
        if scan.open() {
            scan.line(line, at);
            if let Some(last) = out.last_mut() {
                last.end = off;
                if !scan.open() {
                    last.comment_at = scan.comment;
                }
            }
            continue;
        }
        let t = line.trim_start();
        if t.is_empty() || t.starts_with('#') {
            out.push(Stmt {
                start: at,
                end: off,
                kind: StmtKind::Other,
                table: table.clone(),
                value_at: at,
                comment_at: None,
            });
            continue;
        }
        if t.starts_with('[') {
            table = header_name(t);
            out.push(Stmt {
                start: at,
                end: off,
                kind: StmtKind::Header,
                table: table.clone(),
                value_at: at,
                comment_at: None,
            });
            continue;
        }
        // the key: up to the `=` outside quotes
        let mut eq = None;
        let mut quote: Option<char> = None;
        for (i, c) in line.char_indices() {
            match (quote, c) {
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (None, '=') => {
                    eq = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let Some(eq) = eq else {
            out.push(Stmt {
                start: at,
                end: off,
                kind: StmtKind::Other,
                table: table.clone(),
                value_at: at,
                comment_at: None,
            });
            continue;
        };
        let key: String = line[..eq]
            .split('.')
            .map(|p| p.trim().trim_matches('"').trim_matches('\''))
            .collect::<Vec<_>>()
            .join(".");
        let rest = &line[eq + 1..];
        let value_at = at + eq + 1 + (rest.len() - rest.trim_start_matches([' ', '\t']).len());
        scan = Scan::default();
        scan.line(&line[value_at - at..], value_at);
        out.push(Stmt {
            start: at,
            end: off,
            kind: StmtKind::Key(key),
            table: table.clone(),
            value_at,
            comment_at: if scan.open() { None } else { scan.comment },
        });
    }
    out
}

/// The line end a statement's text finishes with ("" for the file's last line without one).
fn line_end(s: &str) -> &'static str {
    if s.ends_with("\r\n") {
        "\r\n"
    } else if s.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

/// A key statement's value as written (less a comment after it and the line end).
fn value_text<'a>(text: &'a str, s: &Stmt) -> &'a str {
    let body = &text[..s.end - line_end(&text[s.start..s.end]).len()];
    let to = s.comment_at.unwrap_or(body.len()).min(body.len());
    text[s.value_at.min(to)..to].trim_end()
}

/// The text a key statement becomes with `value` for its value: the key and its spacing as they
/// were, a comment after the value kept.
fn with_value(text: &str, s: &Stmt, value: &str) -> String {
    let whole = &text[s.start..s.end];
    let end = line_end(whole);
    let comment = s
        .comment_at
        .map(|c| format!(" {}", text[c..s.end - end.len()].trim_end()))
        .unwrap_or_default();
    format!("{}{value}{comment}{end}", &text[s.start..s.value_at])
}

/// The items of an inline table's text (`{ A = "1", B = "2" }`), split at its own commas (pure).
fn inline_items(v: &str) -> Vec<String> {
    let inner = v.trim().trim_start_matches('{').trim_end_matches('}');
    let mut out = Vec::new();
    let (mut cur, mut depth, mut quote) = (String::new(), 0i32, None::<char>);
    for c in inner.chars() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '[' | '{') => depth += 1,
            (None, ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => {
                out.push(std::mem::take(&mut cur).trim().to_string());
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out.retain(|i| !i.is_empty());
    out
}

/// `~/.codex/config.toml` with the `[mcp_servers.clippy]` table pointing at this program, its
/// env vars set, and Codex told to wait for a two minute recording. Edited in place: only the
/// `command` and `args` values change (a timeout or env var that is missing is added); every
/// other line of the file, the table and its sub-tables included, stays byte for byte, comments
/// and a value spread over lines too.
pub fn codex_toml(old: &str, exe: &str, env: &[(String, String)]) -> String {
    let nl = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let stmts = toml_stmts(old);
    const MAIN: &str = "mcp_servers.clippy";
    const ENV: &str = "mcp_servers.clippy.env";
    // the old name's tables go whole, when their server is the old program
    let old_table = former().map(|f| format!("mcp_servers.{}", f.server));
    let has_old = old_table.as_ref().is_some_and(|t| {
        stmts.iter().any(|s| {
            s.table == *t
                && s.kind == StmtKind::Key("command".into())
                && old_program(&value_text(old, s).trim_matches('"').replace("\\\\", "\\"))
        })
    });
    let gone = |table: &str| {
        has_old
            && old_table
                .as_ref()
                .is_some_and(|t| table == t || table.starts_with(&format!("{t}.")))
    };
    // (from, to, new text): a statement replaced, or text put in at a place (from == to)
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for s in &stmts {
        if gone(&s.table) {
            edits.push((s.start, s.end, String::new()));
        }
    }
    // a table's statements after its header, to the next header
    let region = |h: usize| -> Vec<&Stmt> {
        stmts[h + 1..]
            .iter()
            .take_while(|s| s.kind != StmtKind::Header)
            .collect()
    };
    fn key_in<'a>(r: &[&'a Stmt], k: &str) -> Option<&'a Stmt> {
        r.iter()
            .copied()
            .find(|s| s.kind == StmtKind::Key(k.into()))
    }
    // after the last key of a region (else after its header): where new keys go
    let anchor = |h: usize, r: &[&Stmt]| {
        r.iter()
            .rev()
            .find(|s| matches!(s.kind, StmtKind::Key(_)))
            .map_or(stmts[h].end, |s| s.end)
    };
    let newline_before = |at: usize| {
        if at > 0 && !old[..at].ends_with('\n') {
            nl
        } else {
            ""
        }
    };
    let env_header = stmts
        .iter()
        .position(|s| s.kind == StmtKind::Header && s.table == ENV);
    let main_header = stmts
        .iter()
        .position(|s| s.kind == StmtKind::Header && s.table == MAIN);
    let entry = |k: &str, v: &str| format!("{k} = {}", toml_str(v));
    if let Some(h) = env_header {
        let r = region(h);
        let mut add = String::new();
        for (k, v) in env {
            match key_in(&r, k) {
                Some(s) if value_text(old, s) != toml_str(v) => {
                    edits.push((s.start, s.end, with_value(old, s, &toml_str(v))))
                }
                Some(_) => {}
                None => add.push_str(&format!("{}{nl}", entry(k, v))),
            }
        }
        if !add.is_empty() {
            let at = stmts[h].end;
            edits.push((at, at, format!("{}{add}", newline_before(at))));
        }
    }
    let mut fresh = String::new();
    match main_header {
        Some(h) => {
            let r = region(h);
            let mut add: Vec<String> = Vec::new();
            for (k, v) in [
                ("command", toml_str(exe)),
                ("args", "[\"serve\"]".to_string()),
            ] {
                match key_in(&r, k) {
                    Some(s) if value_text(old, s) != v => {
                        edits.push((s.start, s.end, with_value(old, s, &v)))
                    }
                    Some(_) => {}
                    None => add.push(format!("{k} = {v}")),
                }
            }
            for (k, v) in [
                ("startup_timeout_sec", CODEX_STARTUP_TIMEOUT_S),
                ("tool_timeout_sec", CODEX_TOOL_TIMEOUT_S),
            ] {
                if key_in(&r, k).is_none() {
                    add.push(format!("{k} = {v}"));
                }
            }
            let mut tail = String::new();
            if !env.is_empty() && env_header.is_none() {
                // the env vars in the form the table already has them: an inline table or
                // dotted keys of their own, else a table of their own after this one
                if let Some(s) = key_in(&r, "env") {
                    let mut items: Vec<String> = inline_items(value_text(old, s))
                        .into_iter()
                        .filter(|i| {
                            let k = i.split('=').next().unwrap_or("").trim().trim_matches('"');
                            !env.iter().any(|(e, _)| e == k)
                        })
                        .collect();
                    items.extend(env.iter().map(|(k, v)| entry(k, v)));
                    edits.push((
                        s.start,
                        s.end,
                        with_value(old, s, &format!("{{ {} }}", items.join(", "))),
                    ));
                } else if r
                    .iter()
                    .any(|s| matches!(&s.kind, StmtKind::Key(k) if k.starts_with("env.")))
                {
                    for (k, v) in env {
                        match key_in(&r, &format!("env.{k}")) {
                            Some(s) if value_text(old, s) != toml_str(v) => {
                                edits.push((s.start, s.end, with_value(old, s, &toml_str(v))))
                            }
                            Some(_) => {}
                            None => add.push(format!("env.{}", entry(k, v))),
                        }
                    }
                } else {
                    tail.push_str(&format!("{nl}[{ENV}]{nl}"));
                    for (k, v) in env {
                        tail.push_str(&format!("{}{nl}", entry(k, v)));
                    }
                }
            }
            if !add.is_empty() || !tail.is_empty() {
                let at = anchor(h, &r);
                let mut text = newline_before(at).to_string();
                for a in add {
                    text.push_str(&a);
                    text.push_str(nl);
                }
                text.push_str(&tail);
                edits.push((at, at, text));
            }
        }
        None => {
            let mut block = vec![
                format!("[{MAIN}]"),
                format!("command = {}", toml_str(exe)),
                "args = [\"serve\"]".to_string(),
                format!("startup_timeout_sec = {CODEX_STARTUP_TIMEOUT_S}"),
                format!("tool_timeout_sec = {CODEX_TOOL_TIMEOUT_S}"),
            ];
            if !env.is_empty() && env_header.is_none() {
                block.push(String::new());
                block.push(format!("[{ENV}]"));
                block.extend(env.iter().map(|(k, v)| entry(k, v)));
            }
            fresh = block.join(nl);
            fresh.push_str(nl);
        }
    }
    edits.sort_by_key(|e| (e.0, e.1));
    let mut out = String::with_capacity(old.len() + 256);
    let mut at = 0;
    for (from, to, text) in edits {
        if from < at {
            continue;
        }
        out.push_str(&old[at..from]);
        out.push_str(&text);
        at = to;
    }
    out.push_str(&old[at..]);
    if !fresh.is_empty() {
        // after what is there, one blank line between
        let kept = out.trim_end().len();
        out.truncate(kept);
        if !out.is_empty() {
            out.push_str(nl);
            out.push_str(nl);
        }
        out.push_str(&fresh);
    }
    out
}

/// Copy `from` to `dest`: first to a name of its own in the same folder, then renamed over
/// `dest` (one in use - a running program, a loaded helper - is renamed aside first to
/// `<aside><stamp>.<ext>`: Windows lets it be renamed, not replaced). A copy that fails leaves
/// `dest` as it was; a rename that fails puts the old one back.
fn put_in_place(from: &Path, dest: &Path, aside: &str, ext: &str) -> Result<(), String> {
    let guard = TmpFile::beside(dest);
    let tmp = guard.path().to_path_buf();
    if let Err(e) = std::fs::copy(from, &tmp) {
        return Err(format!("copy to {}: {e}", dest.display()));
    }
    if std::fs::rename(&tmp, dest).is_ok() {
        guard.kept();
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let old = dest.with_file_name(format!("{aside}{stamp}.{ext}"));
    let moved = dest.exists() && std::fs::rename(dest, &old).is_ok();
    match std::fs::rename(&tmp, dest) {
        Ok(()) => {
            guard.kept();
            Ok(())
        }
        Err(e) => {
            if moved {
                let _ = std::fs::rename(&old, dest);
            }
            Err(format!("{}: {e}", dest.display()))
        }
    }
}

/// Copy `me` to `<local>\<bin folder>\<program>.exe` (a running older copy is renamed aside:
/// Windows lets a running exe be renamed, not replaced), write the skill, register the server.
pub fn run(me: &Path, places: &Places, register: bool) -> Result<Report, String> {
    run_with(
        me,
        places,
        Opts {
            register,
            ..Opts::default()
        },
    )
}

/// [`run`] with every choice: `--replace`, and the user's `Path` (put the program's folder on
/// it when the brand wants that, [`crate::ext::Ext::add_to_path`]). The report ends with what a
/// person does next.
pub fn run_with(me: &Path, places: &Places, opts: Opts) -> Result<Report, String> {
    let Opts {
        register,
        replace,
        path,
    } = opts;
    let b = brand();
    let mut report = Report::default();
    let bin = places.local.join(b.bin_dir);
    let dest = bin.join(b.exe());
    let old_copy = format!("{}.old-", b.program);
    let helper_stem = HELPER.trim_end_matches(".dll");
    let old_helper = format!("{helper_stem}.old-");
    std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    if let Ok(rd) = std::fs::read_dir(&bin) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(&old_copy) || name.starts_with(&old_helper) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let same = std::fs::canonicalize(me).ok() == std::fs::canonicalize(&dest).ok();
    let identical = !same
        && std::fs::metadata(me).ok().map(|m| m.len())
            == std::fs::metadata(&dest).ok().map(|m| m.len())
        && std::fs::read(me).ok() == std::fs::read(&dest).ok();
    if !same && !identical {
        put_in_place(me, &dest, &old_copy, "exe")?;
    }
    // the ghost apps' helper (`clippy-ghost`), built beside the program: without it a ghost
    // app's windows are hidden from outside only, a moment after they show. One that a running
    // ghost app has loaded is renamed aside, as the program is
    let helper = me.with_file_name(HELPER);
    let helper_dest = bin.join(HELPER);
    if helper.is_file()
        && std::fs::canonicalize(&helper).ok() != std::fs::canonicalize(&helper_dest).ok()
        && std::fs::read(&helper).ok() != std::fs::read(&helper_dest).ok()
    {
        put_in_place(&helper, &helper_dest, &old_helper, "dll")?;
    }
    report.lines.push(format!("program: {}", dest.display()));
    let exe = dest.display().to_string();

    let claude_dir = places.home.join(".claude");
    let codex_dir = places.home.join(".codex");
    if let Some(f) = former() {
        // the old name's program, skill and settings folder (a running old server keeps its
        // program: Windows won't delete it, and the next install takes it)
        let old_exe = f.program.to_ascii_lowercase();
        let old_stem = old_exe.trim_end_matches(".exe").to_string();
        let old_copies = format!("{old_stem}.old-");
        if let Ok(rd) = std::fs::read_dir(&bin) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                if name == old_exe || name.starts_with(&old_copies) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        for dir in [&claude_dir, &codex_dir] {
            let old = dir.join("skills").join(f.server);
            // the old program's skill names it; the file goes, the folder when nothing is left
            if std::fs::read_to_string(old.join("SKILL.md")).is_ok_and(|t| t.contains(&old_stem))
                && std::fs::remove_file(old.join("SKILL.md")).is_ok()
            {
                let _ = std::fs::remove_dir(&old);
                report
                    .lines
                    .push(format!("removed the old skill: {}", old.display()));
            }
        }
        let state = places.local.join(b.settings_dir);
        if let Some(parent) = state.parent() {
            let old_state = parent.join(f.server);
            if old_state.is_dir() && !state.exists() && std::fs::rename(&old_state, &state).is_ok()
            {
                report
                    .lines
                    .push(format!("settings moved to {}", state.display()));
            }
        }
        (f.before_register)(places, &mut report);
    }
    let claude_file = places.home.join(".claude.json");
    let claude_here = claude_dir.is_dir() || claude_file.is_file();
    let codex_here = codex_dir.is_dir();
    if claude_here {
        let skill = claude_dir.join("skills").join("clippy").join("SKILL.md");
        write_skill(&skill, &places.local.join(b.settings_dir), &mut report)?;
        report.lines.push(format!("skill: {}", skill.display()));
    }
    if codex_here {
        let skill = codex_dir.join("skills").join("clippy").join("SKILL.md");
        write_skill(&skill, &places.local.join(b.settings_dir), &mut report)?;
        report.lines.push(format!("skill: {}", skill.display()));
    }
    if register {
        register_servers(&mut report, places, &exe, claude_here, codex_here, replace)?;
    }
    let on_path = match path {
        Some(store) if ext().add_to_path => {
            let dir = bin.display().to_string();
            report.lines.push(add_to_path(store, &dir)?);
            true
        }
        _ => false,
    };
    if ext().add_to_path {
        report.lines.push(if on_path {
            format!("Open a new terminal, then: {} doctor", b.program)
        } else {
            format!("Next: \"{exe}\" doctor")
        });
    }
    Ok(report)
}

/// The MCP server registered with Claude Code and Codex (those set up for this user). A
/// `clippy` server of another program's is left as it is and said, unless `replace`: then its
/// file is saved beside itself and the entry written new.
fn register_servers(
    report: &mut Report,
    places: &Places,
    exe: &str,
    claude_here: bool,
    codex_here: bool,
    replace: bool,
) -> Result<(), String> {
    let claude_file = places.home.join(".claude.json");
    if claude_here {
        let other = claude_foreign(&read_existing(&claude_file)?);
        match other {
            Some(cmd) if !replace => report.lines.push(foreign_line("Claude Code", &cmd)),
            _ => {
                if let Some(cmd) = &other {
                    let bak = back_up(&claude_file)?;
                    report.lines.push(format!(
                        "Claude Code: the other clippy server ({cmd}) replaced; the file as it was: {}",
                        bak.display()
                    ));
                }
                write_claude(&claude_file, exe, &places.env, other.is_some())?;
                report.lines.push(
                    "MCP server: clippy (Claude Code, user scope; new sessions load it)".into(),
                );
            }
        }
    } else {
        report
            .lines
            .push("Claude Code isn't set up for this user: no MCP server written".into());
    }
    if codex_here {
        let file = places.home.join(".codex").join("config.toml");
        let other = codex_foreign(&read_existing(&file)?);
        match other {
            Some(cmd) if !replace => report.lines.push(foreign_line("Codex", &cmd)),
            _ => {
                if let Some(cmd) = &other {
                    let bak = back_up(&file)?;
                    report.lines.push(format!(
                        "Codex: the other clippy server ({cmd}) replaced; the file as it was: {}",
                        bak.display()
                    ));
                }
                let clean = other.is_some();
                rewrite(&file, &|old| {
                    let base = if clean {
                        codex_strip(old)
                    } else {
                        old.to_string()
                    };
                    Ok(Some(codex_toml(&base, exe, &places.env)))
                })?;
                report.lines.push(format!(
                    "MCP server: clippy (Codex, user scope; a tool may take {CODEX_TOOL_TIMEOUT_S} s)"
                ));
            }
        }
    } else {
        report
            .lines
            .push("Codex isn't set up for this user: no MCP server written".into());
    }
    Ok(())
}

/// The installed program's path (`<local>\<bin folder>\<program>.exe`).
pub fn installed(local: &Path) -> PathBuf {
    local.join(brand().bin_dir).join(brand().exe())
}

/// What `<program> mcp-config` prints: the MCP server entry for any client that takes the
/// usual `mcpServers` JSON, naming the installed program.
pub fn mcp_config(local: &Path) -> String {
    let v = json!({"mcpServers": {"clippy": {
        "command": installed(local).display().to_string(),
        "args": ["serve"],
    }}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// An MCP client `install` registers the server with: its name, whether it is set up for this
/// user, the file holding its servers, and the command that file's `clippy` entry runs.
#[derive(Debug, PartialEq)]
pub struct Client {
    pub name: &'static str,
    pub present: bool,
    pub file: PathBuf,
    pub command: Option<String>,
}

/// The clients `install` writes to (Claude Code, Codex), read only: what each registers now.
pub fn clients(home: &Path) -> Vec<Client> {
    let claude_file = home.join(".claude.json");
    let codex_dir = home.join(".codex");
    let codex_file = codex_dir.join("config.toml");
    let read = |p: &Path| std::fs::read_to_string(p).ok();
    vec![
        Client {
            name: "Claude Code",
            present: home.join(".claude").is_dir() || claude_file.is_file(),
            command: read(&claude_file).and_then(|t| claude_command(&t)),
            file: claude_file,
        },
        Client {
            name: "Codex",
            present: codex_dir.is_dir(),
            command: read(&codex_file).and_then(|t| codex_command(&t)),
            file: codex_file,
        },
    ]
}

/// The command `~/.claude.json`'s `clippy` server runs (None: no such entry, or not JSON) (pure).
pub fn claude_command(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .pointer("/mcpServers/clippy/command")
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// The command `~/.codex/config.toml`'s `[mcp_servers.clippy]` table runs (None: no such
/// table or no command in it) (pure).
pub fn codex_command(text: &str) -> Option<String> {
    let s = toml_stmts(text)
        .into_iter()
        .find(|s| s.table == "mcp_servers.clippy" && s.kind == StmtKind::Key("command".into()))?;
    let v = value_text(text, &s);
    Some(if let Some(lit) = v.strip_prefix('\'') {
        lit.trim_end_matches('\'').to_string()
    } else {
        v.trim_matches('"')
            .replace("\\\\", "\\")
            .replace("\\\"", "\"")
    })
}

/// Whether a server entry's command is this program installed (or any copy of it by name).
fn is_ours(command: &str) -> bool {
    command
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .rsplit('\\')
        .next()
        .is_some_and(|n| n.eq_ignore_ascii_case(&brand().exe()))
}

/// `~/.claude.json` without this program's `clippy` entry (None: nothing to take out).
pub fn claude_without(old: &str) -> Result<Option<String>, String> {
    if old.trim().is_empty() {
        return Ok(None);
    }
    let mut root: Value = serde_json::from_str(old)
        .map_err(|e| format!("~/.claude.json isn't JSON ({e}): left as it is"))?;
    let ours = root
        .pointer("/mcpServers/clippy/command")
        .and_then(Value::as_str)
        .is_some_and(is_ours);
    if !ours {
        return Ok(None);
    }
    if let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) {
        servers.shift_remove("clippy");
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(Some(text))
}

/// `~/.codex/config.toml` without this program's `[mcp_servers.clippy]` tables (None: nothing
/// to take out). Everything else, comments too, stays.
pub fn codex_without(old: &str) -> Option<String> {
    let ours = toml_stmts(old).iter().any(|s| {
        s.table == "mcp_servers.clippy"
            && s.kind == StmtKind::Key("command".into())
            && is_ours(&value_text(old, s).trim_matches('"').replace("\\\\", "\\"))
    });
    ours.then(|| codex_strip(old))
}

/// Whether a table name is the `clippy` server's or one of its sub-tables.
fn clippy_table(n: &str) -> bool {
    n == "mcp_servers.clippy" || n.starts_with("mcp_servers.clippy.")
}

/// `~/.codex/config.toml` without its `[mcp_servers.clippy]` tables, whoever's they are.
fn codex_strip(old: &str) -> String {
    let nl = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let stmts = toml_stmts(old);
    let ours_table = clippy_table;
    let mut out = String::with_capacity(old.len());
    for s in &stmts {
        if !ours_table(&s.table) {
            out.push_str(&old[s.start..s.end]);
        }
    }
    let kept = out.trim_end().len();
    out.truncate(kept);
    if !out.is_empty() {
        out.push_str(nl);
    }
    out
}

/// What another program's `clippy` server runs, as a report names it: its command, else its
/// address, else "no command". None: the server is this program or the brand's former one.
fn foreign_of(command: Option<&str>, url: Option<&str>) -> Option<String> {
    match command.map(str::trim).filter(|c| !c.is_empty()) {
        Some(c) if is_ours(c) || old_program(c) => None,
        Some(c) => Some(c.to_string()),
        None => Some(url.map_or_else(|| "no command".to_string(), str::to_string)),
    }
}

/// Whether a registered server's command is another program's: `install` leaves it unless
/// `--replace`.
pub fn other_program(command: &str) -> bool {
    foreign_of(Some(command), None).is_some()
}

/// The `clippy` server `~/.claude.json` registers when it is another program's (pure).
pub fn claude_foreign(old: &str) -> Option<String> {
    let v: Value = serde_json::from_str(old).ok()?;
    let e = v.pointer("/mcpServers/clippy")?;
    foreign_of(
        e.get("command").and_then(Value::as_str),
        e.get("url").and_then(Value::as_str),
    )
}

/// The `clippy` server `~/.codex/config.toml` registers when it is another program's (pure).
pub fn codex_foreign(old: &str) -> Option<String> {
    let stmts = toml_stmts(old);
    if !stmts.iter().any(|s| clippy_table(&s.table)) {
        return None;
    }
    let url = stmts
        .iter()
        .find(|s| s.table == "mcp_servers.clippy" && s.kind == StmtKind::Key("url".into()))
        .map(|s| value_text(old, s).trim_matches('"').to_string());
    foreign_of(codex_command(old).as_deref(), url.as_deref())
}

/// Save `file` beside itself as `<file>.clippy-bak-<n>` (the first number free): its path.
fn back_up(file: &Path) -> Result<PathBuf, String> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bak = (1..)
        .map(|n| file.with_file_name(format!("{name}.clippy-bak-{n}")))
        .find(|p| !p.exists())
        .expect("a free number");
    std::fs::copy(file, &bak).map_err(|e| format!("{}: {e}", bak.display()))?;
    Ok(bak)
}

/// What the report says of a client whose `clippy` server is another program's.
fn foreign_line(client: &str, command: &str) -> String {
    format!(
        "{client}: another server named clippy is registered ({command}): not changed; --replace takes its place"
    )
}

/// `<program> uninstall [--purge]`: the MCP entries (Claude Code, Codex), the skills, the
/// installed program and its helper go. Settings and the browser profile (the sites the owner
/// signed in to) stay unless `purge`. A program still running is renamed aside and named in
/// the report: Windows deletes no running program.
pub fn uninstall(places: &Places, purge: bool) -> Result<Report, String> {
    uninstall_with(places, purge, None)
}

/// [`uninstall`], and the program's folder taken off the user's `Path` (`path`: where it is
/// kept; only the entry `install` put there goes).
pub fn uninstall_with(
    places: &Places,
    purge: bool,
    path: Option<&mut dyn PathStore>,
) -> Result<Report, String> {
    let b = brand();
    let mut report = Report::default();
    if let Some(store) = path.filter(|_| ext().add_to_path) {
        let dir = places.local.join(b.bin_dir).display().to_string();
        if let Some(line) = remove_from_path(store, &dir)? {
            report.lines.push(line);
        }
    }
    let claude_file = places.home.join(".claude.json");
    if rewrite(&claude_file, &|old| claude_without(old))? {
        report.lines.push("MCP server removed: Claude Code".into());
    }
    let codex_file = places.home.join(".codex").join("config.toml");
    if codex_file.is_file() && rewrite(&codex_file, &|old| Ok(codex_without(old)))? {
        report.lines.push("MCP server removed: Codex".into());
    }
    let record = places.local.join(b.settings_dir);
    for dir in [places.home.join(".claude"), places.home.join(".codex")] {
        let skill = dir.join("skills").join("clippy");
        remove_skill(&skill, &|t| skill_is_ours(t, &record), &mut report);
    }
    let bin = places.local.join(b.bin_dir);
    let stem = HELPER.trim_end_matches(".dll");
    let old_copy = format!("{}.old-", b.program);
    let old_helper = format!("{stem}.old-");
    let mut left: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&bin) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let ours = name.eq_ignore_ascii_case(&b.exe())
                || name.eq_ignore_ascii_case(HELPER)
                || name.starts_with(&old_copy)
                || name.starts_with(&old_helper);
            if !ours {
                continue;
            }
            if std::fs::remove_file(e.path()).is_ok() {
                report
                    .lines
                    .push(format!("removed: {}", e.path().display()));
            } else {
                left.push(e.path().display().to_string());
            }
        }
    }
    if !left.is_empty() {
        report.lines.push(format!(
            "still running (delete once it ends): {}",
            left.join(", ")
        ));
    }
    let state = places.local.join(b.settings_dir);
    if purge {
        if state.is_dir() {
            std::fs::remove_dir_all(&state).map_err(|e| format!("{}: {e}", state.display()))?;
            report.lines.push(format!(
                "settings and browser profile removed: {}",
                state.display()
            ));
        }
    } else if state.is_dir() {
        report.lines.push(format!(
            "kept: settings and browser profile ({}; --purge removes them)",
            state.display()
        ));
    }
    if report.lines.is_empty() {
        report.lines.push("nothing of it was installed".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let mut b = [0u8; 6];
            let _ = getrandom::fill(&mut b);
            let p = std::env::temp_dir().join(format!(
                "clippy-install-{}",
                b.iter().map(|x| format!("{x:02x}")).collect::<String>()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn data_env(dir: &Path) -> Vec<(String, String)> {
        vec![("EXAMPLE_DATA".into(), dir.display().to_string())]
    }

    fn places(t: &Tmp) -> Places {
        let (home, local) = (t.0.join("home"), t.0.join("local"));
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        Places {
            home,
            local,
            env: data_env(&t.0.join("data")),
        }
    }

    fn fake_exe(t: &Tmp) -> PathBuf {
        let p = t.0.join("built").join(brand().exe());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"MZ not really").unwrap();
        p
    }

    #[test]
    fn claude_json_keeps_every_other_key_and_server() {
        let old = r#"{"numStartups": 7, "mcpServers": {"other": {"type": "stdio", "command": "x"}}, "projects": {"C:/p": {}}}"#;
        let env = data_env(Path::new("C:\\data"));
        let out = claude_json(old, "C:\\bin\\clippy.exe", &env).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["numStartups"], 7);
        assert_eq!(v["mcpServers"]["other"]["command"], "x");
        assert_eq!(v["mcpServers"]["clippy"]["command"], "C:\\bin\\clippy.exe");
        assert_eq!(v["mcpServers"]["clippy"]["args"], json!(["serve"]));
        assert_eq!(v["mcpServers"]["clippy"]["env"]["EXAMPLE_DATA"], "C:\\data");
        assert_eq!(claude_json(&out, "C:\\bin\\clippy.exe", &env).unwrap(), out);
        // a file that isn't JSON is left alone, not overwritten
        assert!(claude_json("{not json", "x", &[]).is_err());
        assert!(claude_json("[1]", "x", &[]).is_err());
    }

    #[test]
    fn codex_toml_sets_the_server_and_a_tool_timeout_long_enough_for_a_recording() {
        let old = "model = \"gpt\"\n# my note\n[mcp_servers.other]\ncommand = \"o\"\n\n[mcp_servers.clippy]\ncommand = \"old\"\n[mcp_servers.clippy.env]\nA = \"1\"\n\n[tui]\nx = 1\n";
        let env = data_env(Path::new("C:\\data"));
        let out = codex_toml(old, "C:\\bin\\clippy.exe", &env);
        assert!(out.contains("model = \"gpt\"\n# my note\n"), "{out}");
        assert!(
            out.contains("[mcp_servers.other]\ncommand = \"o\""),
            "{out}"
        );
        assert!(
            out.contains("[tui]\nx = 1"),
            "the table after the old entry stays: {out}"
        );
        // the old command goes; the owner's own env var stays
        assert!(
            !out.contains("command = \"old\"") && out.contains("A = \"1\""),
            "{out}"
        );
        assert!(
            out.contains("command = \"C:\\\\bin\\\\clippy.exe\""),
            "{out}"
        );
        assert!(out.contains("tool_timeout_sec = 300"), "{out}");
        const {
            assert!(
                CODEX_TOOL_TIMEOUT_S as f64 > 120.0 + 30.0,
                "2 minutes of recording plus the post"
            )
        };
        assert!(
            out.contains("[mcp_servers.clippy.env]\nEXAMPLE_DATA = \"C:\\\\data\""),
            "{out}"
        );
        assert_eq!(
            codex_toml(&out, "C:\\bin\\clippy.exe", &env),
            out,
            "twice is once"
        );
        // no file yet
        assert!(codex_toml("", "e", &[]).starts_with("[mcp_servers.clippy]\n"));
    }

    /// The ghost apps' helper goes with the program; a newer build replaces it (one in use
    /// would be moved aside: here none is, so none is left beside it).
    #[test]
    fn install_takes_the_ghost_helper_from_beside_the_program() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        let bin = p.local.join(brand().bin_dir);
        run(&me, &p, false).unwrap();
        assert!(!bin.join(HELPER).exists(), "none built: none installed");
        std::fs::write(me.with_file_name(HELPER), b"MZ helper one").unwrap();
        run(&me, &p, false).unwrap();
        assert_eq!(std::fs::read(bin.join(HELPER)).unwrap(), b"MZ helper one");
        std::fs::write(me.with_file_name(HELPER), b"MZ helper two").unwrap();
        run(&me, &p, false).unwrap();
        assert_eq!(std::fs::read(bin.join(HELPER)).unwrap(), b"MZ helper two");
        let old = |bin: &Path| {
            std::fs::read_dir(bin)
                .unwrap()
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("clippy_ghost.old-")
                })
                .count()
        };
        assert_eq!(old(&bin), 0, "replaced where it was");
        run(&me, &p, false).unwrap();
        assert_eq!(old(&bin), 0);
    }

    /// A config file that is there but can't be read stops the install: nothing is written
    /// over it, and nothing else is written after it.
    #[test]
    fn a_config_that_cannot_be_read_is_never_replaced() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        // not UTF-8 (a file some other program wrote): kept byte for byte
        let claude = p.home.join(".claude.json");
        std::fs::write(&claude, b"{\"x\": \"\xff\xfe\"}").unwrap();
        let e = run(&me, &p, true).unwrap_err();
        assert!(e.contains("can't be read"), "{e}");
        assert_eq!(std::fs::read(&claude).unwrap(), b"{\"x\": \"\xff\xfe\"}");
        assert!(
            !p.home.join(".codex").join("config.toml").exists(),
            "nothing after it"
        );
        // a folder where the file goes
        std::fs::remove_file(&claude).unwrap();
        std::fs::create_dir_all(p.home.join(".codex").join("config.toml")).unwrap();
        let e = run(&me, &p, true).unwrap_err();
        assert!(e.contains("config.toml"), "{e}");
        assert!(p.home.join(".codex").join("config.toml").is_dir());
        // no temp file left anywhere
        let stray = |dir: &Path| {
            std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(&tmp_ext()))
                .count()
        };
        assert_eq!(stray(&p.home) + stray(&p.home.join(".codex")), 0);
    }

    /// The owner's own env vars and keys in the `clippy` entry stay through an install.
    #[test]
    fn the_owners_own_keys_in_the_entry_stay() {
        let env = data_env(Path::new("C:\\data"));
        let old = r#"{"mcpServers": {"clippy": {"type": "stdio", "command": "old.exe", "args": [], "env": {"MY_TOKEN_FILE": "C:\\t", "EXAMPLE_DATA": "old"}, "timeout": 9}}}"#;
        let out = claude_json(old, "C:\\bin\\clippy.exe", &env).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let e = &v["mcpServers"]["clippy"];
        assert_eq!(e["env"]["MY_TOKEN_FILE"], "C:\\t");
        assert_eq!(e["env"]["EXAMPLE_DATA"], "C:\\data");
        assert_eq!(e["timeout"], 9);
        assert_eq!(e["command"], "C:\\bin\\clippy.exe");
        assert!(claude_current(&out, "C:\\bin\\clippy.exe", &env));
        let old = "[mcp_servers.clippy]\ncommand = \"old\"\nenabled = true\n[mcp_servers.clippy.env]\nMY_TOKEN_FILE = \"x\"\nEXAMPLE_DATA = \"old\"\n[mcp_servers.clippy.tools.screenshot]\napproval = \"never\"\n";
        let out = codex_toml(old, "C:\\bin\\clippy.exe", &env);
        assert!(out.contains("enabled = true"), "{out}");
        assert!(out.contains("MY_TOKEN_FILE = \"x\""), "{out}");
        assert!(!out.contains("EXAMPLE_DATA = \"old\""), "{out}");
        assert!(
            out.contains("[mcp_servers.clippy.tools.screenshot]\napproval = \"never\""),
            "{out}"
        );
        assert_eq!(
            codex_toml(&out, "C:\\bin\\clippy.exe", &env),
            out,
            "twice is once"
        );
    }

    /// The table is edited in place: a multi-line `args`, comments, a multi-line string of the
    /// owner's, the key order and every sub-table stay byte for byte; only `command` and `args`
    /// get their values.
    #[test]
    fn codex_toml_edits_the_table_in_place_and_keeps_every_other_byte() {
        let env = data_env(Path::new("C:\\data"));
        let old = concat!(
            "# top\r\n",
            "[mcp_servers.clippy]\r\n",
            "# my comment = not a key\r\n",
            "args = [\r\n",
            "  \"serve\",   # the verb\r\n",
            "  \"--x\",\r\n",
            "]\r\n",
            "command   =   'C:\\old\\clippy.exe'   # where it was\r\n",
            "notes = \"\"\"\r\n",
            "[not.a.table]\r\n",
            "command = \"inside a string\"\r\n",
            "\"\"\"\r\n",
            "startup_timeout_sec = 45\r\n",
            "tool_timeout_sec = 600\r\n",
            "\r\n",
            "[mcp_servers.clippy.env]\r\n",
            "EXAMPLE_DATA = \"C:\\\\data\"\r\n",
            "MINE = \"keep\" # mine\r\n",
            "\r\n",
            "[mcp_servers.clippy.tools.screenshot]\r\n",
            "approval = \"never\"\r\n",
            "[tui]\r\n",
            "x = [1,\r\n",
            "  2]\r\n",
        );
        let out = codex_toml(old, "C:\\bin\\clippy.exe", &env);
        let want = old
            .replace(
                "args = [\r\n  \"serve\",   # the verb\r\n  \"--x\",\r\n]\r\n",
                "args = [\"serve\"]\r\n",
            )
            .replace(
                "command   =   'C:\\old\\clippy.exe'   # where it was\r\n",
                "command   =   \"C:\\\\bin\\\\clippy.exe\" # where it was\r\n",
            );
        assert_eq!(out, want);
        assert_eq!(
            codex_toml(&out, "C:\\bin\\clippy.exe", &env),
            out,
            "twice is once"
        );
        // the owner's own timeouts are theirs; the text inside the string is no key
        assert!(
            out.contains("tool_timeout_sec = 600") && out.contains("command = \"inside a string\"")
        );
        // the uninstall takes the tables out whole and nothing else
        let without = codex_without(&out).expect("ours");
        assert_eq!(without, "# top\r\n[tui]\r\nx = [1,\r\n  2]\r\n");
        // env as an inline table and as dotted keys
        let inline = "[mcp_servers.clippy]\ncommand = \"o\"\nenv = { MINE = \"1\", EXAMPLE_DATA = \"old\" }\n";
        let out = codex_toml(inline, "C:\\b\\clippy.exe", &env);
        assert!(
            out.contains("env = { MINE = \"1\", EXAMPLE_DATA = \"C:\\\\data\" }"),
            "{out}"
        );
        assert!(!out.contains("[mcp_servers.clippy.env]"), "{out}");
        assert_eq!(codex_toml(&out, "C:\\b\\clippy.exe", &env), out);
        let dotted = "[mcp_servers.clippy]\ncommand = \"o\"\nenv.EXAMPLE_DATA = \"old\"\n";
        let out = codex_toml(dotted, "C:\\b\\clippy.exe", &env);
        assert!(out.contains("env.EXAMPLE_DATA = \"C:\\\\data\""), "{out}");
        assert!(!out.contains("[mcp_servers.clippy.env]"), "{out}");
    }

    /// The skill: a SKILL.md this program didn't write is kept as a backup and said; uninstall
    /// takes out only what this program wrote, and the folder only when nothing else is in it.
    #[test]
    fn a_skill_this_program_did_not_write_is_kept() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        let dir = p.home.join(".claude").join("skills").join("clippy");
        std::fs::create_dir_all(&dir).unwrap();
        // another tool called clippy, its text naming this program by chance
        let theirs = format!(
            "---\nname: clippy\ndescription: a linter helper, not {}\n---\n",
            brand().program
        );
        std::fs::write(dir.join("SKILL.md"), &theirs).unwrap();
        let r = run(&me, &p, false).unwrap();
        assert!(
            r.lines.iter().any(|l| l.contains("SKILL.md.bak-1")),
            "{r:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("SKILL.md.bak-1")).unwrap(),
            theirs
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("SKILL.md")).unwrap(),
            ext().skill
        );
        // a second install: nothing more is backed up
        run(&me, &p, false).unwrap();
        assert!(!dir.join("SKILL.md.bak-2").exists());
        // uninstall: ours goes, the backup (and so the folder) stays
        let r = uninstall(&p, false).unwrap();
        assert!(!dir.join("SKILL.md").exists());
        assert!(dir.join("SKILL.md.bak-1").exists(), "{r:?}");
        assert!(r.lines.iter().any(|l| l.contains("folder stays")), "{r:?}");
        // a SKILL.md of someone else's: uninstall keeps it and says so
        std::fs::write(dir.join("SKILL.md"), &theirs).unwrap();
        let r = uninstall(&p, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("SKILL.md")).unwrap(),
            theirs
        );
        assert!(r.lines.iter().any(|l| l.contains("didn't write")), "{r:?}");
        // a text an install wrote before (recorded) or an earlier version of this one: ours
        let bin = p.local.join(brand().settings_dir);
        std::fs::write(
            bin.join(SKILL_RECORD),
            format!("{}\n", text_hash("old text\n")),
        )
        .unwrap();
        assert!(skill_is_ours("old text\n", &bin));
        let earlier = format!(
            "{}\nan older body\n",
            ext().skill.lines().take(4).collect::<Vec<_>>().join("\n")
        );
        assert!(skill_is_ours(&earlier, &bin));
        assert!(!skill_is_ours(&theirs, &bin));
    }

    /// A write that fails after its temp file is made leaves no temp file: the temp is deleted
    /// however the write ends (the file can't be read again, the rename fails).
    #[test]
    fn a_failed_write_leaves_no_temp_file() {
        let t = Tmp::new();
        let stray = |dir: &Path| {
            std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().ends_with(&tmp_ext()))
                .count()
        };
        // the file turns unreadable (not UTF-8) while the new text is made: the read again fails
        let f = t.0.join("config.toml");
        std::fs::write(&f, "a = 1\n").unwrap();
        let e = rewrite(&f, &|old| {
            let at = std::fs::metadata(&f).unwrap().modified().unwrap();
            std::fs::write(&f, b"a = \xff\n").unwrap();
            // same length, same write time: only the read again can tell
            let h = std::fs::File::options().write(true).open(&f).unwrap();
            h.set_modified(at).unwrap();
            Ok(Some(format!("{old}b = 2\n")))
        })
        .unwrap_err();
        assert!(e.contains("can't be read"), "{e}");
        assert_eq!(stray(&t.0), 0);
        // a rename onto a folder fails: no temp left
        let d = t.0.join("dir.toml");
        std::fs::create_dir_all(d.join("x")).unwrap();
        assert!(atomic_write(&d, "x").is_err());
        assert_eq!(stray(&t.0), 0);
    }

    /// Temp names are each writer's own; a file written while the new text was made is read
    /// again; a copy that fails leaves the program that was there.
    #[test]
    fn writes_go_through_names_of_their_own_and_never_leave_a_hole() {
        let t = Tmp::new();
        let f = t.0.join("config.toml");
        assert_ne!(tmp_path(&f), tmp_path(&f));
        std::fs::write(&f, "a = 1\n").unwrap();
        let calls = std::cell::Cell::new(0);
        let wrote = rewrite(&f, &|old| {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                // another program saves the file while this one makes its text
                std::fs::write(&f, "a = 1\nb = 2\n").unwrap();
            }
            Ok(Some(format!("{old}c = 3\n")))
        })
        .unwrap();
        assert!(wrote);
        assert_eq!(calls.get(), 2);
        assert_eq!(
            std::fs::read_to_string(&f).unwrap(),
            "a = 1\nb = 2\nc = 3\n"
        );
        // a copy from a program that isn't there: the installed one stays, no temp is left
        let dest = t.0.join("bin").join("prog.exe");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, b"MZ old").unwrap();
        assert!(put_in_place(&t.0.join("missing.exe"), &dest, "prog.old-", "exe").is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"MZ old");
        assert_eq!(
            std::fs::read_dir(dest.parent().unwrap()).unwrap().count(),
            1
        );
        std::fs::write(t.0.join("new.exe"), b"MZ new").unwrap();
        put_in_place(&t.0.join("new.exe"), &dest, "prog.old-", "exe").unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"MZ new");
    }

    /// Uninstall takes out what install put in and nothing else; settings stay unless purged.
    #[test]
    fn uninstall_takes_out_what_install_put_in() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        std::fs::write(
            p.home.join(".claude.json"),
            r#"{"theme": "dark", "mcpServers": {"other": {"command": "o.exe"}}}"#,
        )
        .unwrap();
        std::fs::write(
            p.home.join(".codex").join("config.toml"),
            "# mine\n[mcp_servers.other]\ncommand = \"o\"\n",
        )
        .unwrap();
        run(&me, &p, true).unwrap();
        let settings = p.local.join(brand().settings_dir).join("browser-msedge");
        std::fs::create_dir_all(&settings).unwrap();
        let r = uninstall(&p, false).unwrap();
        assert!(r.lines.iter().any(|l| l.contains("Claude Code")), "{r:?}");
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(p.home.join(".claude.json")).unwrap())
                .unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["mcpServers"]["other"]["command"], "o.exe");
        assert!(v["mcpServers"].get("clippy").is_none());
        let codex = std::fs::read_to_string(p.home.join(".codex").join("config.toml")).unwrap();
        assert_eq!(codex, "# mine\n[mcp_servers.other]\ncommand = \"o\"\n");
        assert!(
            !p.home
                .join(".claude")
                .join("skills")
                .join("clippy")
                .exists()
        );
        assert!(!p.home.join(".codex").join("skills").join("clippy").exists());
        assert!(!installed(&p.local).exists());
        assert!(settings.is_dir(), "the browser profile stays");
        assert!(r.lines.iter().any(|l| l.contains("--purge")), "{r:?}");
        // a second run finds nothing; a purge takes the settings
        let again = uninstall(&p, true).unwrap();
        assert!(!settings.exists(), "{again:?}");
        // an entry of another program named clippy is not ours to take
        std::fs::write(
            p.home.join(".claude.json"),
            r#"{"mcpServers": {"clippy": {"command": "C:\\other\\thing.exe"}}}"#,
        )
        .unwrap();
        uninstall(&p, false).unwrap();
        assert!(
            std::fs::read_to_string(p.home.join(".claude.json"))
                .unwrap()
                .contains("thing.exe")
        );
    }

    #[test]
    fn mcp_config_names_the_installed_program() {
        let local = Path::new("C:\\Users\\x\\AppData\\Local");
        let v: Value = serde_json::from_str(&mcp_config(local)).unwrap();
        assert_eq!(
            v["mcpServers"]["clippy"]["command"],
            installed(local).display().to_string()
        );
        assert_eq!(v["mcpServers"]["clippy"]["args"], json!(["serve"]));
    }

    #[test]
    fn install_writes_only_under_the_homes_it_is_given_and_twice_changes_nothing() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        std::fs::write(p.home.join(".claude.json"), r#"{"theme": "dark"}"#).unwrap();
        let first = run(&me, &p, true).unwrap();
        assert!(
            first.lines.iter().any(|l| l.contains("Claude Code")),
            "{first:?}"
        );
        assert!(first.lines.iter().any(|l| l.contains("Codex")), "{first:?}");
        let claude = std::fs::read_to_string(p.home.join(".claude.json")).unwrap();
        let codex = std::fs::read_to_string(p.home.join(".codex").join("config.toml")).unwrap();
        let v: Value = serde_json::from_str(&claude).unwrap();
        assert_eq!(v["theme"], "dark");
        let exe = p.local.join(brand().bin_dir).join(brand().exe());
        assert_eq!(
            v["mcpServers"]["clippy"]["command"],
            exe.display().to_string()
        );
        assert!(exe.is_file());
        for skills in [".claude", ".codex"] {
            let s = p
                .home
                .join(skills)
                .join("skills")
                .join("clippy")
                .join("SKILL.md");
            assert_eq!(std::fs::read_to_string(s).unwrap(), ext().skill);
        }
        assert!(codex.contains("tool_timeout_sec"), "{codex}");
        let again = run(&me, &p, true).unwrap();
        assert_eq!(again.lines, first.lines);
        assert_eq!(
            std::fs::read_to_string(p.home.join(".claude.json")).unwrap(),
            claude
        );
        assert_eq!(
            std::fs::read_to_string(p.home.join(".codex").join("config.toml")).unwrap(),
            codex
        );
        // nothing old was left behind by the second copy (same bytes: no copy at all)
        let bin = p.local.join(brand().bin_dir);
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 1);
        assert!(
            p.local
                .join(brand().settings_dir)
                .join(SKILL_RECORD)
                .is_file()
        );
    }

    /// Claude Code's own file, spelled its own way (no trailing newline, its own indent and key
    /// order), with the entry already right: not one byte of it is written.
    #[test]
    fn claude_codes_own_file_is_left_untouched_once_the_entry_is_there() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        let file = p.home.join(".claude.json");
        std::fs::write(&file, r#"{"zeta": 1, "alpha": {"b": 2, "a": 1}}"#).unwrap();
        run(&me, &p, true).unwrap();
        // Claude Code saves it again its own way: other keys first, four spaces, no newline at the end
        let ours: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let theirs = format!(
            "{{\n    \"zeta\": 2,\n    \"mcpServers\": {{\"clippy\": {}}},\n    \"alpha\": {{\"b\": 2, \"a\": 1}}\n}}",
            ours["mcpServers"]["clippy"]
        );
        std::fs::write(&file, &theirs).unwrap();
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        run(&me, &p, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            theirs,
            "not rewritten"
        );
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before
        );
        assert!(!p.home.join(format!(".claude.{}", tmp_ext())).exists());
        // the entry moved (another data folder): written, and the other keys keep their order
        let other = Places {
            home: p.home.clone(),
            local: p.local.clone(),
            env: data_env(&t.0.join("data2")),
        };
        run(&me, &other, true).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(
            v["mcpServers"]["clippy"]["env"]["EXAMPLE_DATA"]
                .as_str()
                .unwrap()
                .ends_with("data2")
        );
        assert_eq!(v["zeta"], 2);
        let at = |k: &str| text.find(k).unwrap();
        assert!(
            at("\"zeta\"") < at("\"mcpServers\"") && at("\"mcpServers\"") < at("\"alpha\""),
            "{text}"
        );
        assert!(at("\"b\"") < at("\"a\""), "{text}");
    }

    #[test]
    fn a_user_without_codex_or_claude_gets_neither_file_made() {
        let t = Tmp::new();
        let p = Places {
            home: t.0.join("bare-home"),
            local: t.0.join("local"),
            env: Vec::new(),
        };
        std::fs::create_dir_all(&p.home).unwrap();
        let r = run(&fake_exe(&t), &p, true).unwrap();
        assert!(
            r.lines.iter().any(|l| l.contains("Codex isn't set up")),
            "{r:?}"
        );
        assert!(
            !p.home.join(".claude.json").exists()
                && !p.home.join(".codex").exists()
                && !p.home.join(".claude").exists()
        );
    }

    #[test]
    fn no_mcp_writes_the_skill_and_the_program_only() {
        let t = Tmp::new();
        let p = places(&t);
        run(&fake_exe(&t), &p, false).unwrap();
        assert!(!p.home.join(".claude.json").exists());
        assert!(!p.home.join(".codex").join("config.toml").exists());
        assert!(
            p.home
                .join(".claude")
                .join("skills")
                .join("clippy")
                .join("SKILL.md")
                .is_file()
        );
    }

    /// With no extension, a server that has some other name is never touched.
    #[test]
    fn with_no_former_name_no_other_server_is_touched() {
        let t = Tmp::new();
        let p = places(&t);
        let claude = p.home.join(".claude.json");
        std::fs::write(
            &claude,
            r#"{"mcpServers": {"sight": {"command": "C:\\tools\\sight.exe"}}}"#,
        )
        .unwrap();
        run(&fake_exe(&t), &p, true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        assert_eq!(v["mcpServers"]["sight"]["command"], "C:\\tools\\sight.exe");
        assert!(v["mcpServers"]["clippy"].is_object());
    }

    /// What each client registers is read back as an install writes it, and as a person may
    /// have written it by hand (a literal string, another server beside it).
    #[test]
    fn the_registered_command_is_read_back_from_each_client() {
        let exe = r"C:\Users\x\AppData\Local\Clippy\bin\clippy.exe";
        let claude = claude_json("{}", exe, &[]).unwrap();
        assert_eq!(claude_command(&claude).as_deref(), Some(exe));
        assert_eq!(
            claude_command(r#"{"mcpServers": {"other": {"command": "x"}}}"#),
            None
        );
        assert_eq!(claude_command("not json"), None);
        let codex = codex_toml("[tui]\nx = 1\n", exe, &[]);
        assert_eq!(codex_command(&codex).as_deref(), Some(exe));
        assert_eq!(
            codex_command("[mcp_servers.clippy]\ncommand = 'C:\\a\\clippy.exe' # mine\n")
                .as_deref(),
            Some(r"C:\a\clippy.exe")
        );
        assert_eq!(
            codex_command("[mcp_servers.other]\ncommand = \"x\"\n"),
            None
        );
    }

    /// A client is set up when its folder is there; the file's entry is reported as found.
    #[test]
    fn clients_report_what_is_set_up_and_registered() {
        let t = Tmp::new();
        let p = places(&t);
        let none = clients(&t.0.join("nobody"));
        assert!(
            none.iter().all(|c| !c.present && c.command.is_none()),
            "{none:?}"
        );
        run(&fake_exe(&t), &p, true).unwrap();
        let cs = clients(&p.home);
        assert_eq!(
            cs.iter().map(|c| c.name).collect::<Vec<_>>(),
            ["Claude Code", "Codex"]
        );
        for c in &cs {
            assert!(c.present, "{c:?}");
            assert_eq!(
                c.command.as_deref(),
                Some(installed(&p.local).display().to_string().as_str()),
                "{c:?}"
            );
        }
    }

    /// A user's `Path` held in memory: what the registry holds, and how often it was written.
    struct MemPath(Option<(String, u32)>, usize);
    impl PathStore for MemPath {
        fn read(&self) -> Result<Option<(String, u32)>, String> {
            Ok(self.0.clone())
        }
        fn write(&mut self, value: &str, kind: u32) -> Result<(), String> {
            self.0 = Some((value.to_string(), kind));
            self.1 += 1;
            Ok(())
        }
    }

    #[test]
    fn the_programs_folder_goes_on_the_path_once_and_comes_off_alone() {
        let e = |s: &str| s.replace("%LOCALAPPDATA%", r"C:\Users\u\AppData\Local");
        let dir = r"C:\Users\u\AppData\Local\Clippy\bin";
        assert_eq!(
            path_with(r"C:\a;C:\b", dir, &e).as_deref(),
            Some(r"C:\a;C:\b;C:\Users\u\AppData\Local\Clippy\bin")
        );
        assert_eq!(path_with("", dir, &e).as_deref(), Some(dir));
        assert_eq!(
            path_with(r"C:\a;", dir, &e).as_deref(),
            Some(&*format!(r"C:\a;{dir}"))
        );
        // there already, however it is written
        for have in [
            r"C:\a;C:\USERS\U\AppData\Local\Clippy\bin\",
            r"%LOCALAPPDATA%\Clippy\bin;C:\a",
        ] {
            assert_eq!(path_with(have, dir, &e), None, "{have}");
        }
        // out again: only that entry, the rest as it was written
        assert_eq!(
            path_without(
                r"%SystemRoot%;C:\a;C:\Users\u\AppData\Local\Clippy\bin",
                dir,
                &e
            )
            .as_deref(),
            Some(r"%SystemRoot%;C:\a")
        );
        assert_eq!(path_without(r"C:\a;C:\Clippy\bin", dir, &e), None);
        // through install and uninstall: the type kept, no second entry
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        let mut store = MemPath(Some((r"%SystemRoot%\x;C:\a".into(), REG_EXPAND_SZ)), 0);
        fn opts(s: &mut MemPath) -> Opts<'_> {
            Opts {
                path: Some(s as &mut dyn PathStore),
                ..Opts::default()
            }
        }
        let r = run_with(&me, &p, opts(&mut store)).unwrap();
        let bin = p.local.join(brand().bin_dir).display().to_string();
        assert_eq!(
            store.0,
            Some((format!(r"%SystemRoot%\x;C:\a;{bin}"), REG_EXPAND_SZ))
        );
        assert!(
            r.lines
                .contains(&format!("Path: added {bin} to your user Path"))
        );
        assert_eq!(
            r.lines.last().unwrap(),
            "Open a new terminal, then: clippy doctor"
        );
        let r = run_with(&me, &p, opts(&mut store)).unwrap();
        assert_eq!(store.1, 1, "written once: {:?}", r.lines);
        let r = uninstall_with(&p, false, Some(&mut store as &mut dyn PathStore)).unwrap();
        assert_eq!(
            store.0,
            Some((r"%SystemRoot%\x;C:\a".into(), REG_EXPAND_SZ))
        );
        assert!(r.lines[0].starts_with("Path: removed"), "{:?}", r.lines);
        // a plain string stays one; no Path yet: made as Windows makes it
        let mut plain = MemPath(Some(("C:\\a".into(), 1)), 0);
        run_with(&me, &p, opts(&mut plain)).unwrap();
        assert_eq!(plain.0.unwrap().1, 1);
        let mut none = MemPath(None, 0);
        run_with(&me, &p, opts(&mut none)).unwrap();
        assert_eq!(none.0, Some((bin.clone(), REG_EXPAND_SZ)));
        // --no-path (no store): the next step names the program in full
        let r = run(&me, &p, false).unwrap();
        assert!(
            r.lines.last().unwrap().starts_with("Next: \"")
                && r.lines.last().unwrap().ends_with("\" doctor"),
            "{:?}",
            r.lines
        );
    }

    /// The registry's own `Path`, on a key of the test's own under HKCU (never `Environment`).
    #[cfg(windows)]
    #[test]
    fn the_registry_path_keeps_its_type() {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        let mut b = [0u8; 4];
        let _ = getrandom::fill(&mut b);
        let key = format!(
            r"Software\clippy-test-path-{}",
            b.iter().map(|x| format!("{x:02x}")).collect::<String>()
        );
        struct Gone(String);
        impl Drop for Gone {
            fn drop(&mut self) {
                let w = crate::util::wide(&self.0);
                // SAFETY: a NUL-terminated name of the test's own key.
                let _ =
                    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, windows::core::PCWSTR(w.as_ptr())) };
            }
        }
        let _gone = Gone(key.clone());
        let mut r = RegPath {
            key,
            announce: false,
        };
        assert_eq!(r.read().unwrap(), None);
        let dir = r"C:\x\Clippy\bin";
        assert!(add_to_path(&mut r, dir).unwrap().starts_with("Path: added"));
        assert_eq!(r.read().unwrap(), Some((dir.to_string(), REG_EXPAND_SZ)));
        r.write(r"%SystemRoot%;C:\a", 1).unwrap();
        add_to_path(&mut r, dir).unwrap();
        assert_eq!(
            r.read().unwrap(),
            Some((format!(r"%SystemRoot%;C:\a;{dir}"), 1)),
            "REG_SZ kept, %SystemRoot% not expanded"
        );
        assert!(add_to_path(&mut r, dir).unwrap().contains("already"));
        assert!(remove_from_path(&mut r, dir).unwrap().is_some());
        assert_eq!(r.read().unwrap(), Some((r"%SystemRoot%;C:\a".into(), 1)));
    }

    /// A `clippy` server of another program's is left whole, said, and the other client still
    /// gets ours; `--replace` puts a clean entry in its place and keeps the file as it was.
    #[test]
    fn another_programs_clippy_server_is_left_alone_unless_replaced() {
        let t = Tmp::new();
        let p = places(&t);
        let me = fake_exe(&t);
        let claude = p.home.join(".claude.json");
        let theirs = r#"{"mcpServers": {"clippy": {"type": "stdio", "command": "C:\\tools\\other-clippy.exe", "args": ["--mcp"], "env": {"TOKEN": "t"}}}}"#;
        std::fs::write(&claude, theirs).unwrap();
        let r = run(&me, &p, true).unwrap();
        assert_eq!(
            std::fs::read_to_string(&claude).unwrap(),
            theirs,
            "unchanged"
        );
        assert!(
            r.lines.contains(&r"Claude Code: another server named clippy is registered (C:\tools\other-clippy.exe): not changed; --replace takes its place".to_string()),
            "{:?}",
            r.lines
        );
        // the other client still gets it
        let codex = p.home.join(".codex").join("config.toml");
        assert_eq!(
            codex_command(&std::fs::read_to_string(&codex).unwrap()),
            Some(installed(&p.local).display().to_string())
        );
        // a Codex server of another's, by URL
        let other = "[mcp_servers.clippy]\nurl = \"http://localhost:9/mcp\"\nbearer = \"x\"\n";
        std::fs::write(&codex, other).unwrap();
        let r = run(&me, &p, true).unwrap();
        assert_eq!(std::fs::read_to_string(&codex).unwrap(), other);
        assert!(
            r.lines.iter().any(|l| l.starts_with(
                "Codex: another server named clippy is registered (http://localhost:9/mcp)"
            )),
            "{:?}",
            r.lines
        );
        // --replace: a clean entry, the old file kept beside
        let opts = Opts {
            register: true,
            replace: true,
            path: None,
        };
        run_with(&me, &p, opts).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        let e = &v["mcpServers"]["clippy"];
        assert_eq!(e["command"], installed(&p.local).display().to_string());
        assert_eq!(e["args"], json!(["serve"]));
        assert!(
            e["env"].get("TOKEN").is_none(),
            "nothing of theirs mixed in: {e}"
        );
        let bak = p.home.join(".claude.json.clippy-bak-1");
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), theirs);
        let c = std::fs::read_to_string(&codex).unwrap();
        assert!(!c.contains("bearer") && !c.contains("url ="), "{c}");
        assert_eq!(
            codex_command(&c),
            Some(installed(&p.local).display().to_string())
        );
        assert_eq!(
            std::fs::read_to_string(p.home.join(".codex").join("config.toml.clippy-bak-1"))
                .unwrap(),
            other
        );
        // ours now: a second install neither refuses nor saves another copy
        let r = run(&me, &p, true).unwrap();
        assert!(
            !r.lines.iter().any(|l| l.contains("another server")),
            "{:?}",
            r.lines
        );
        assert!(!p.home.join(".claude.json.clippy-bak-2").exists());
    }
}
