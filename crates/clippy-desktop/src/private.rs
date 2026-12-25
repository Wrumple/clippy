//! What clippy never shows: password managers' windows, browsers on the owner's own profile,
//! and whatever the extension's rules ([`crate::ext::Ext::private_rule`]) take for private.
//!
//! A process is private when
//! - its image is a password manager's or Windows' credential prompt ([`MANAGERS`], plus any
//!   names in `<PREFIX>_PRIVATE`, `;`-separated);
//! - it is a browser on the owner's own profile, or on a folder of its own that holds an account;
//! - the extension's rule says so;
//! - it is a WebView2 or browser process under one of those: the app window's renderers,
//!   checked with creation times so a reused pid never inherits privacy. Nothing else that
//!   descends from a private process is private.
//!
//! Private windows are listed as present (where they are, so a black box in a screenshot is
//! explained) but never titled, captured, read through UI Automation or OCR, typed into or
//! clicked.

use std::collections::{HashMap, HashSet};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

pub const MANAGERS: &[&str] = &[
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
    "dashlane.exe",
    "enpass.exe",
    "roboform.exe",
    "lastpass.exe",
    "nordpass.exe",
    "proton pass.exe",
    "protonpass.exe",
    "keeper.exe",
    "keeperpasswordmanager.exe",
    "credentialuibroker.exe",
];

/// Password managers that run in a console (`bw get password x | clip`): private while they run,
/// never started, and a clipboard filled while one runs is not read (`clip.rs`).
pub const CLI_MANAGERS: &[&str] = &[
    "bw.exe",
    "op.exe",
    "keepassxc-cli.exe",
    "gopass.exe",
    "pass.exe",
];

/// What a password manager's file says it is (its version resource), whatever the file is called
/// now: the product's name, as whole words.
const MANAGER_PRODUCTS: &[&str] = &[
    "keepass",
    "keepassxc",
    "1password",
    "bitwarden",
    "dashlane",
    "enpass",
    "roboform",
    "lastpass",
    "nordpass",
    "proton pass",
    "keeper password manager",
    "keeper desktop",
];

/// Makers whose every program is a password manager (Nord and Proton make others too: their
/// products are told apart by name above).
const MANAGER_COMPANIES: &[&str] = &[
    "agilebits",
    "bitwarden",
    "dashlane",
    "siber systems",
    "sinew software",
    "keeper security",
    "keepassxc team",
    "dominik reichl",
    "lastpass",
];

/// Whether a file's version strings (original file name, product, company) are a password
/// manager's: its name for the refusal, None when not (pure).
pub fn manager_by_version(original: &str, product: &str, company: &str) -> Option<String> {
    let words = |s: &str| {
        let n: String = s
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect();
        format!(" {} ", n.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let orig = original.trim().to_ascii_lowercase();
    if !orig.is_empty()
        && (MANAGERS.contains(&orig.as_str()) || CLI_MANAGERS.contains(&orig.as_str()))
    {
        return Some(orig);
    }
    let p = words(product);
    if let Some(m) = MANAGER_PRODUCTS
        .iter()
        .find(|m| p.contains(&format!(" {m} ")))
    {
        return Some(product.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(Some(m.to_string()));
    }
    let c = words(company);
    MANAGER_COMPANIES
        .iter()
        .find(|m| c.contains(&format!(" {m} ")))
        .map(|_| format!("{} ({})", product.trim(), company.trim()))
}

/// A path with every 8.3 short name in it spelled out (`C:\PROGRA~1\KEEPAS~1` is
/// `C:\Program Files\KeePassXC`), as it is when the file is there; else as given.
pub fn long_path(path: &str) -> String {
    use windows::Win32::Storage::FileSystem::GetLongPathNameW;
    if !path.contains('~') {
        return path.to_string();
    }
    let w = crate::util::wide(path);
    let mut buf = vec![0u16; 1024];
    // SAFETY: a NUL-terminated path and a buffer of the length given.
    let n = unsafe { GetLongPathNameW(windows::core::PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return path.to_string();
    }
    String::from_utf16_lossy(&buf[..n])
}

/// The version strings of a program file: (OriginalFilename, ProductName, CompanyName), each
/// empty when the file has none. Kept per path for the process's life.
fn version_strings(path: &str) -> Option<(String, String, String)> {
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    type Seen = HashMap<String, Option<(String, String, String)>>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    let key = path.to_ascii_lowercase();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        return v.clone();
    }
    let read = || -> Option<(String, String, String)> {
        let w = crate::util::wide(path);
        // SAFETY: a NUL-terminated path; the block is sized by the first call and outlives
        // every query into it; each answer is checked to lie inside the block.
        unsafe {
            let size = GetFileVersionInfoSizeW(windows::core::PCWSTR(w.as_ptr()), None);
            if size == 0 || size > 4 << 20 {
                return None;
            }
            let mut block = vec![0u8; size as usize];
            GetFileVersionInfoW(
                windows::core::PCWSTR(w.as_ptr()),
                None,
                size,
                block.as_mut_ptr().cast(),
            )
            .ok()?;
            let (lo, hi) = (
                block.as_ptr() as usize,
                block.as_ptr() as usize + block.len(),
            );
            let query = |sub: &str| -> Option<(*const u8, usize)> {
                let s = crate::util::wide(sub);
                let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut n = 0u32;
                VerQueryValueW(
                    block.as_ptr().cast(),
                    windows::core::PCWSTR(s.as_ptr()),
                    &mut p,
                    &mut n,
                )
                .as_bool()
                .then_some((p as *const u8, n as usize))
                .filter(|(p, _)| !p.is_null() && (*p as usize) >= lo && (*p as usize) < hi)
            };
            // the languages the file has strings in (the first one is read)
            let mut langs: Vec<String> = Vec::new();
            if let Some((p, n)) = query(r"\VarFileInfo\Translation") {
                let n = n.min(hi - p as usize) / 4;
                for i in 0..n.min(8) {
                    let at = p.add(i * 4);
                    let lang = u16::from_le_bytes([*at, *at.add(1)]);
                    let cp = u16::from_le_bytes([*at.add(2), *at.add(3)]);
                    langs.push(format!("{lang:04x}{cp:04x}"));
                }
            }
            langs.extend([
                "040904b0".to_string(),
                "040904e4".to_string(),
                "000004b0".to_string(),
            ]);
            let text = |name: &str| -> String {
                for l in &langs {
                    if let Some((p, n)) = query(&format!(r"\StringFileInfo\{l}\{name}")) {
                        let max = (hi - p as usize) / 2;
                        let units = std::slice::from_raw_parts(p as *const u16, n.min(max));
                        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
                        return String::from_utf16_lossy(&units[..end]);
                    }
                }
                String::new()
            };
            Some((
                text("OriginalFilename"),
                text("ProductName"),
                text("CompanyName"),
            ))
        }
    };
    let v = read();
    let mut s = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if s.len() > 2048 {
        s.clear();
    }
    s.insert(key, v.clone());
    v
}

/// Whether the program file at `path` is a password manager by what the file says it is (a
/// renamed copy keeps its version resource): the manager's name, None when not.
pub fn manager_file(path: &str) -> Option<String> {
    let (o, p, c) = version_strings(path)?;
    manager_by_version(&o, &p, &c)
}

/// The two families of browser that can hold the owner's logins: how each names its profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// `--user-data-dir=<folder>`: Chrome, Edge and every browser built on Chromium.
    Chromium,
    /// `-profile <folder>`: Firefox and its kin.
    Gecko,
}

/// Whether a program's PE version strings identify Microsoft Edge (not WebView2).
fn is_edge_by_version(orig: &str, product: &str) -> bool {
    let o = orig.trim().to_ascii_lowercase();
    if matches!(o.as_str(), "msedge.exe" | "msedge_proxy.exe") {
        return true;
    }
    let p = product.trim().to_ascii_lowercase();
    p.contains("microsoft edge") && !p.contains("webview")
}

/// Whether `dir` (or a version folder directly under it) carries the DLL pair beside Microsoft
/// Edge (`msedge_elf.dll` + `msedge.dll`).
fn has_edge_dlls(dir: &std::path::Path) -> bool {
    let here =
        |d: &std::path::Path| d.join("msedge_elf.dll").is_file() && d.join("msedge.dll").is_file();
    let version_dir = |n: &str| {
        let parts: Vec<&str> = n.split('.').collect();
        parts.len() >= 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    here(dir)
        || std::fs::read_dir(dir).is_ok_and(|rd| {
            rd.flatten().take(400).any(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && version_dir(&e.file_name().to_string_lossy())
                    && here(&e.path())
            })
        })
}

/// Whether the program file at `path` is Microsoft Edge (by name, PE version metadata, or the
/// `msedge_elf.dll` + `msedge.dll` pair beside it / in a version subfolder), never WebView2.
pub fn is_edge_file(path: &str) -> bool {
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let file = std::path::Path::new(path);
    let Some(name) = file
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
    else {
        return false;
    };
    if is_webview(&name) {
        return false;
    }
    if matches!(name.as_str(), "msedge.exe" | "msedge_proxy.exe") {
        return true;
    }
    let key = path.to_ascii_lowercase();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(&v) = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        return v;
    }
    let by_ver = version_strings(path).is_some_and(|(o, p, _)| is_edge_by_version(&o, &p));
    let by_dll = !by_ver && file.parent().is_some_and(has_edge_dlls);
    let v = by_ver || by_dll;
    let mut s = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if s.len() > 1024 {
        s.clear();
    }
    s.insert(key, v);
    v
}

/// A browser's family by its program's name (lower or any case), None for no browser of the list.
pub fn family_of_name(name: &str) -> Option<Family> {
    let n = name.to_ascii_lowercase();
    if !BROWSERS.contains(&n.as_str()) {
        return None;
    }
    Some(if is_gecko(&n) {
        Family::Gecko
    } else {
        Family::Chromium
    })
}

/// A browser's family by what sits beside its program file, whatever the file is called:
/// Chromium's `chrome_elf.dll` (or Edge's `msedge_elf.dll`) with its `chrome.dll` / `msedge.dll`,
/// beside it or in a version folder under it (an app built on CEF has the first and not the
/// second: it is no browser of the owner's); Gecko's `xul.dll` beside it. Kept per folder.
pub fn family_of_file(path: &str) -> Option<Family> {
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, Option<Family>>>> = OnceLock::new();
    let file = std::path::Path::new(path);
    let name = file.file_name()?.to_string_lossy().to_ascii_lowercase();
    if is_webview(&name) {
        return None;
    }
    if let Some(f) = family_of_name(&name) {
        return Some(f);
    }
    let dir = file.parent()?;
    let key = dir.to_string_lossy().to_ascii_lowercase();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        return *v;
    }
    let chromium_in = |d: &std::path::Path| {
        [
            ("chrome_elf.dll", "chrome.dll"),
            ("msedge_elf.dll", "msedge.dll"),
        ]
        .iter()
        .any(|(elf, main)| d.join(elf).is_file() && d.join(main).is_file())
    };
    let version_dir = |n: &str| {
        let parts: Vec<&str> = n.split('.').collect();
        parts.len() >= 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    let v = if dir.join("xul.dll").is_file() {
        Some(Family::Gecko)
    } else if chromium_in(dir)
        || std::fs::read_dir(dir).is_ok_and(|rd| {
            rd.flatten().take(400).any(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && version_dir(&e.file_name().to_string_lossy())
                    && chromium_in(&e.path())
            })
        })
    {
        Some(Family::Chromium)
    } else {
        None
    };
    let mut s = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if s.len() > 1024 {
        s.clear();
    }
    s.insert(key, v);
    v
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub threads: u32,
}

/// Every process now (Toolhelp: no handle to any of them is needed for this much).
pub fn snapshot() -> Vec<Proc> {
    let mut out = Vec::new();
    // SAFETY: a snapshot handle we own and close; the entry struct is sized before each call.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let n = e
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(e.szExeFile.len());
                out.push(Proc {
                    pid: e.th32ProcessID,
                    ppid: e.th32ParentProcessID,
                    name: String::from_utf16_lossy(&e.szExeFile[..n]),
                    threads: e.cntThreads,
                });
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle this struct owns.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn open_query(pid: u32) -> Option<Handle> {
    // SAFETY: OpenProcess with the least right that reads times, image path and memory.
    unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .ok()
            .map(Handle)
    }
}

/// The process's creation time (100 ns since 1601), 0 when unreadable.
pub fn created(pid: u32) -> u64 {
    let Some(h) = open_query(pid) else { return 0 };
    created_of(h.0)
}

/// Whether the process `pid` born at `born` still runs. (One that has ended keeps its pid and
/// its times for as long as anybody holds a handle to it: [`created`] alone says it is there.)
pub fn running(pid: u32, born: u64) -> bool {
    use windows::Win32::System::Threading::GetExitCodeProcess;
    let Some(h) = open_query(pid) else {
        return false;
    };
    let mut code = 0u32;
    // SAFETY: an out-pointer to a local, a handle open for the call.
    let known = unsafe { GetExitCodeProcess(h.0, &mut code) }.is_ok();
    // STILL_ACTIVE
    created_of(h.0) == born && (!known || code == 259)
}

/// The creation time of the process behind a handle (0 when unreadable).
pub fn created_of(h: HANDLE) -> u64 {
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: four out-pointers to locals.
    if unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.is_err() {
        return 0;
    }
    (u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime)
}

pub fn image_path(pid: u32) -> Option<String> {
    let h = open_query(pid)?;
    let mut buf = vec![0u16; 1024];
    let mut n = buf.len() as u32;
    // SAFETY: the buffer and its length in characters.
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n) }
        .ok()?;
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

/// The process's command line (NtQueryInformationProcess class 60), None when unreadable.
pub fn command_line(pid: u32) -> Option<String> {
    use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
    let h = open_query(pid)?;
    let mut buf = vec![0u64; 1024]; // 8 KiB, 8-aligned: a UNICODE_STRING, then its text
    let mut need = 0u32;
    // SAFETY: the buffer and its size in bytes; the answer's pointer is checked to lie inside it.
    let mut status = unsafe {
        NtQueryInformationProcess(
            h.0,
            PROCESSINFOCLASS(60),
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut need,
        )
    };
    if status.0 == 0xC000_0004_u32 as i32 && (need as usize) < (1 << 20) {
        buf = vec![0u64; (need as usize).div_ceil(8) + 1];
        // SAFETY: as above, with the size Windows asked for.
        status = unsafe {
            NtQueryInformationProcess(
                h.0,
                PROCESSINFOCLASS(60),
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut need,
            )
        };
    }
    if status.0 != 0 {
        return None;
    }
    let base = buf.as_ptr().cast::<u8>();
    // SAFETY: UNICODE_STRING { Length: u16, MaximumLength: u16, (pad), Buffer: *const u16 } at the
    // start of our own buffer; the text pointer is only read once proven to lie inside it.
    unsafe {
        let len = (base as *const u16).read_unaligned() as usize / 2;
        let ptr = (base.add(8) as *const *const u16).read_unaligned();
        let (start, end) = (base as usize, base as usize + buf.len() * 8);
        let p = ptr as usize;
        if ptr.is_null() || p < start || p + len * 2 > end || !p.is_multiple_of(2) {
            return None;
        }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(
            ptr, len,
        )))
    }
}

/// The window engine an app's windows may draw with (its children carry its windows' pixels).
pub fn is_webview(name: &str) -> bool {
    name.eq_ignore_ascii_case("msedgewebview2.exe")
}

/// Browsers whose profile can hold the owner's logins.
pub const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "brave.exe",
    "vivaldi.exe",
    "opera.exe",
    "opera_gx.exe",
    "chromium.exe",
    "arc.exe",
    "browser.exe", // Yandex
    "thorium.exe",
    "whale.exe",
    // what a browser's app shortcuts start: the browser itself, on the owner's profile
    "msedge_proxy.exe",
    "chrome_proxy.exe",
    "firefox.exe",
    "librewolf.exe",
    "waterfox.exe",
    "zen.exe",
    "floorp.exe",
];

/// Where browsers keep the owner's own profile (lower case, `\` separators).
const OWNER_PROFILE_DIRS: &[&str] = &[
    "\\google\\chrome\\user data",
    "\\microsoft\\edge\\user data",
    "\\bravesoftware\\",
    "\\vivaldi\\user data",
    "\\opera software\\",
    "\\chromium\\user data",
    "\\thebrowsercompany.arc",
    "\\arc\\user data",
    "\\yandex\\yandexbrowser\\user data",
    "\\thorium\\user data",
    "\\naver\\naver whale\\user data",
    "\\mozilla\\firefox\\profiles",
    "\\librewolf\\",
    "\\waterfox\\",
    "\\zen\\profiles",
    "\\floorp\\",
];

/// Firefox and its kin take the profile as `-profile <folder>`; the others are Chromium.
fn is_gecko(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "firefox.exe" | "librewolf.exe" | "waterfox.exe" | "zen.exe" | "floorp.exe"
    )
}

/// Basename of a program path, lower case with `.exe` ensured.
fn exe_name_of(prog: &str) -> String {
    let p = prog.trim().trim_matches('"');
    let base = p
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(p)
        .to_ascii_lowercase();
    if base.ends_with(".exe") {
        base
    } else {
        format!("{base}.exe")
    }
}

/// Basename stem of a program path, lower case without `.exe`.
fn exe_stem(prog: &str) -> String {
    let exe = exe_name_of(prog);
    exe.strip_suffix(".exe").unwrap_or(&exe).to_string()
}

/// Split `s` on unquoted `sep` characters, respecting double quotes (`"`).
fn split_cmd_segments(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '&' | '|' | ';' if !quoted => {
                let seg = s[start..i].trim();
                if !seg.is_empty() {
                    out.push(seg);
                }
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Extract the raw command tail after `cmd /c` (or `/k`, `/r`), unwrapping one outer pair of
/// double quotes when they wrap the whole command rather than a single quoted executable path.
fn cmd_inner_line(cmd: &str) -> Option<&str> {
    let mut i = 0;
    let b = cmd.as_bytes();
    let mut quoted = false;
    let mut first_word = true;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        while i < b.len() {
            if b[i] == b'"' {
                quoted = !quoted;
            } else if !quoted && b[i].is_ascii_whitespace() {
                break;
            }
            i += 1;
        }
        let tok = &cmd[start..i];
        if first_word {
            first_word = false;
            continue;
        }
        if tok.eq_ignore_ascii_case("/c")
            || tok.eq_ignore_ascii_case("/k")
            || tok.eq_ignore_ascii_case("/r")
        {
            let rest = cmd[i..].trim();
            if rest.is_empty() {
                return None;
            }
            if rest.starts_with('"') && rest.ends_with('"') && rest.len() >= 2 {
                let inner = &rest[1..rest.len() - 1];
                let unwrap = if inner.starts_with('"') {
                    true
                } else if !inner.contains('"') {
                    !(inner.to_ascii_lowercase().ends_with(".exe")
                        || std::path::Path::new(inner).is_file())
                } else {
                    let first = inner.split('"').next().unwrap_or("");
                    !(first.to_ascii_lowercase().ends_with(".exe")
                        || std::path::Path::new(first).is_file())
                };
                return Some(if unwrap { inner } else { rest });
            }
            return Some(rest);
        }
        // Other cmd switches (`/q`, `/d`, `/s`, `/v:off`, `/a`, `/u`, `/e:on`, etc.)
        if !tok.starts_with('/') {
            return None;
        }
    }
    None
}

/// Strip leading `call` / `start [title] [/switches]` from one `cmd` sub-command and return the
/// remaining `(program, args)` parsed via Windows `CommandLineToArgvW`.
fn strip_cmd_subcommand(sub: &str) -> Vec<String> {
    let mut cur = sub.trim();
    loop {
        let mut parts = argv(cur);
        if parts.is_empty() {
            return parts;
        }
        let head = parts[0].to_ascii_lowercase();
        if head == "call" {
            // Advance past the `call` token in the raw subcommand string.
            cur = cur
                .trim_start()
                .get(parts[0].len()..)
                .unwrap_or("")
                .trim_start();
            continue;
        }
        if head == "start" {
            let after_start = cur
                .trim_start()
                .get(parts[0].len()..)
                .unwrap_or("")
                .trim_start();
            let quoted_first = after_start.starts_with('"');
            parts.remove(0);
            if quoted_first
                && let Some(first) = parts.first()
                && (first.is_empty()
                    || (parts.len() > 1
                        && family_of_name(&exe_name_of(first)).is_none()
                        && !first.to_ascii_lowercase().ends_with(".exe")
                        && !std::path::Path::new(first).is_file()))
            {
                parts.remove(0);
            }
            while parts.first().is_some_and(|a| a.starts_with('/')) {
                let sw = parts.remove(0).to_ascii_lowercase();
                if matches!(sw.as_str(), "/d" | "/node" | "/affinity" | "/machine")
                    && !parts.is_empty()
                {
                    parts.remove(0);
                }
            }
            return parts;
        }
        return parts;
    }
}

/// Split a PowerShell script string into statements on unquoted `;` or `|`.
fn split_ps_statements(script: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut start = 0;
    let chars: Vec<(usize, char)> = script.char_indices().collect();
    let mut idx = 0;
    while idx < chars.len() {
        let (pos, c) = chars[idx];
        match c {
            '\'' if !in_double => {
                if in_single && chars.get(idx + 1).is_some_and(|&(_, n)| n == '\'') {
                    idx += 2;
                    continue;
                }
                in_single = !in_single;
            }
            '"' if !in_single => {
                if in_double && chars.get(idx + 1).is_some_and(|&(_, n)| n == '"') {
                    idx += 2;
                    continue;
                }
                in_double = !in_double;
            }
            ';' | '|' if !in_single && !in_double => {
                let seg = script[start..pos].trim();
                if !seg.is_empty() {
                    out.push(seg);
                }
                start = pos + c.len_utf8();
            }
            _ => {}
        }
        idx += 1;
    }
    let tail = script[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// Tokenize one PowerShell statement, concatenating adjacent quoted and unquoted parts within a
/// single token (supporting `'...'` and `"..."`), keeping `,` as a separate delimiter token.
fn ps_tokens(stmt: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut in_single = false;
    let mut in_double = false;
    let chars: Vec<char> = stmt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' if !in_double => {
                has = true;
                if in_single && chars.get(i + 1) == Some(&'\'') {
                    cur.push('\'');
                    i += 2;
                    continue;
                }
                in_single = !in_single;
            }
            '"' if !in_single => {
                has = true;
                if in_double && chars.get(i + 1) == Some(&'"') {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_double = !in_double;
            }
            ',' if !in_single && !in_double => {
                if has {
                    out.push((std::mem::take(&mut cur), false));
                    has = false;
                }
                out.push((",".into(), true));
            }
            c if !in_single && !in_double && c.is_whitespace() => {
                if has {
                    out.push((std::mem::take(&mut cur), false));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
        i += 1;
    }
    if has {
        out.push((cur, false));
    }
    out
}

/// Extract `(program, args)` invocations from a PowerShell command line (`parts` = `argv(cmd)`).
fn ps_invocations(parts: &[String], depth: u8) -> Vec<(String, Vec<String>)> {
    let mut i = 1;
    while i < parts.len() {
        let low = parts[i].to_ascii_lowercase();
        if matches!(low.as_str(), "-c" | "-command" | "/c" | "/command") {
            i += 1;
            break;
        }
        if matches!(low.as_str(), "-f" | "-file" | "/f" | "/file") {
            return Vec::new();
        }
        if matches!(
            low.as_str(),
            "-executionpolicy"
                | "-ep"
                | "-windowstyle"
                | "-w"
                | "-inputformat"
                | "-outputformat"
                | "-workingdirectory"
        ) {
            i += 2;
            continue;
        }
        if low.starts_with('-') || low.starts_with('/') {
            i += 1;
            continue;
        }
        break;
    }
    if i >= parts.len() {
        return Vec::new();
    }
    let script = parts[i..].join(" ");
    let mut out = Vec::new();
    for stmt in split_ps_statements(&script) {
        let mut toks = ps_tokens(stmt);
        while toks
            .first()
            .is_some_and(|(t, sep)| !*sep && matches!(t.as_str(), "&" | "."))
        {
            toks.remove(0);
        }
        if toks.is_empty() {
            continue;
        }
        let head = toks[0].0.to_ascii_lowercase();
        if matches!(head.as_str(), "start-process" | "saps" | "start") {
            let mut target: Option<String> = None;
            let mut arg_items: Vec<String> = Vec::new();
            let mut j = 1;
            while j < toks.len() {
                let (ref t, is_comma) = toks[j];
                if is_comma {
                    j += 1;
                    continue;
                }
                let tl = t.to_ascii_lowercase();
                if matches!(tl.as_str(), "-filepath" | "-path") {
                    if let Some((v, false)) = toks.get(j + 1) {
                        target = Some(v.clone());
                        j += 2;
                        continue;
                    }
                } else if matches!(tl.as_str(), "-argumentlist" | "-args") {
                    j += 1;
                    while j < toks.len() {
                        let (ref v, comma) = toks[j];
                        if comma {
                            j += 1;
                            continue;
                        }
                        if v.starts_with('-')
                            && !arg_items.is_empty()
                            && !toks.get(j - 1).is_some_and(|(_, c)| *c)
                        {
                            break;
                        }
                        arg_items.push(v.clone());
                        j += 1;
                    }
                    continue;
                } else if tl.starts_with('-') {
                    // Other Start-Process named parameter: skip switch (and value if present)
                    j += 1;
                    if !matches!(
                        tl.as_str(),
                        "-wait" | "-nonewwindow" | "-passthru" | "-useenvironment"
                    ) && toks
                        .get(j)
                        .is_some_and(|(v, comma)| !*comma && !v.starts_with('-'))
                    {
                        j += 1;
                    }
                    continue;
                }
                if target.is_none() {
                    target = Some(t.clone());
                } else {
                    arg_items.push(t.clone());
                }
                j += 1;
            }
            if let Some(prog) = target {
                // Start-Process joins ArgumentList with spaces and passes it to CreateProcess,
                // where the child browser splits it with CommandLineToArgvW.
                let joined = arg_items.join(" ");
                let child_args = if joined.is_empty() {
                    Vec::new()
                } else {
                    args_of(&joined)
                };
                out.push((prog, child_args));
            }
        } else {
            let prog = toks[0].0.clone();
            let args: Vec<String> = toks[1..]
                .iter()
                .filter(|(_, comma)| !*comma)
                .map(|(t, _)| t.clone())
                .collect();
            let stem = exe_stem(&prog);
            if depth < 4 && matches!(stem.as_str(), "cmd" | "powershell" | "pwsh") {
                let mut rebuilt = vec![prog];
                rebuilt.extend(args);
                out.extend(browser_invocations_inner(&rebuilt.join(" "), depth + 1).0);
            } else {
                out.push((prog, args));
            }
        }
    }
    out
}

/// Parse `cmd` into the `(program, args)` invocations it executes, and whether it ran through a
/// shell wrapper (`cmd`, `powershell`, `pwsh`). Direct launches use Windows `CommandLineToArgvW`
/// verbatim (`argv`), so mid-token quotes concatenate, quoted positional arguments are never
/// parsed as switches, single quotes are literal, and bare `--` terminates Chromium switches.
fn browser_invocations_inner(cmd: &str, depth: u8) -> (Vec<(String, Vec<String>)>, bool) {
    let parts = argv(cmd);
    if parts.is_empty() {
        return (Vec::new(), false);
    }
    let stem = exe_stem(&parts[0]);
    if depth < 4 && stem == "cmd" {
        let mut out = Vec::new();
        if let Some(inner) = cmd_inner_line(cmd) {
            for seg in split_cmd_segments(inner) {
                let sub = strip_cmd_subcommand(seg);
                if sub.is_empty() {
                    continue;
                }
                let sub_stem = exe_stem(&sub[0]);
                if matches!(sub_stem.as_str(), "cmd" | "powershell" | "pwsh") {
                    out.extend(browser_invocations_inner(seg, depth + 1).0);
                } else {
                    out.push((sub[0].clone(), sub[1..].to_vec()));
                }
            }
        }
        return (out, true);
    }
    if depth < 4 && matches!(stem.as_str(), "powershell" | "pwsh") {
        return (ps_invocations(&parts, depth), true);
    }
    (vec![(parts[0].clone(), parts[1..].to_vec())], false)
}

/// The `(program, args)` invocations in `cmd` relevant to `family`: for a direct browser command
/// line, its own `argv[1..]`; for a shell wrapper, every sub-command invoking a browser of
/// `family`.
fn invocations_for_family(family: Family, cmd: &str) -> Vec<(String, Vec<String>)> {
    let (calls, wrapped) = browser_invocations_inner(cmd, 0);
    if !wrapped {
        return calls;
    }
    calls
        .into_iter()
        .filter(|(prog, _)| {
            family_of_name(&exe_name_of(prog)) == Some(family)
                || family_of_file(&long_path(prog.trim_matches('"'))) == Some(family)
        })
        .collect()
}

/// Profile folders named in an already-tokenized `args` slice (`argv[1..]`), as a browser of
/// `family` reads them; `None` in the list is a switch with no value (default profile).
/// Chromium takes `--user-data-dir=<folder>` (with `--`, `-`, or `/`) and stops reading switches
/// at a bare `--`. Firefox takes `-profile <folder>` / `--profile=<folder>`.
fn profile_args_in(family: Family, args: &[String]) -> Vec<Option<String>> {
    let mut out = Vec::new();
    match family {
        Family::Chromium => {
            for arg in args {
                if arg == "--" {
                    break;
                }
                let Some(body) = arg
                    .strip_prefix("--")
                    .or_else(|| arg.strip_prefix('-'))
                    .or_else(|| arg.strip_prefix('/'))
                else {
                    continue;
                };
                if body.eq_ignore_ascii_case("user-data-dir") {
                    out.push(None);
                } else if let Some((name, val)) = body.split_once('=')
                    && name.eq_ignore_ascii_case("user-data-dir")
                {
                    let v = val.trim();
                    out.push((!v.is_empty()).then(|| v.to_string()));
                }
            }
        }
        Family::Gecko => {
            let mut i = 0;
            while i < args.len() {
                let arg = &args[i];
                if arg == "--" {
                    break;
                }
                if let Some(body) = arg.strip_prefix("--") {
                    if body.eq_ignore_ascii_case("profile") {
                        match args.get(i + 1) {
                            Some(next) if !next.trim().is_empty() => {
                                out.push(Some(next.trim().to_string()));
                                i += 2;
                                continue;
                            }
                            _ => out.push(None),
                        }
                    } else if let Some((name, val)) = body.split_once('=')
                        && name.eq_ignore_ascii_case("profile")
                    {
                        let v = val.trim();
                        out.push((!v.is_empty()).then(|| v.to_string()));
                    }
                } else if let Some(body) = arg.strip_prefix('-').or_else(|| arg.strip_prefix('/'))
                    && body.eq_ignore_ascii_case("profile")
                {
                    match args.get(i + 1) {
                        Some(next) if !next.trim().is_empty() => {
                            out.push(Some(next.trim().to_string()));
                            i += 2;
                            continue;
                        }
                        _ => out.push(None),
                    }
                }
                i += 1;
            }
        }
    }
    out
}

/// Whether a Gecko argument names a profile switch (`-p`, `--p`, `/p`, `-profilemanager`, ...).
fn is_gecko_named_profile_switch(arg: &str) -> bool {
    matches!(switch_name(arg).as_deref(), Some("p" | "profilemanager"))
}

/// Every profile folder a browser command line names, as the BROWSER reads it; `None` in the
/// list is a switch that names nothing. Chromium takes `--user-data-dir=<folder>` only (with
/// `-` or `/` too): `--user-data-dir <folder>` is the switch with NO value and a page to open,
/// so the browser runs on the default profile. Firefox takes `-profile <folder>`.
fn profile_args(family: Family, cmd: &str) -> Vec<Option<String>> {
    invocations_for_family(family, cmd)
        .into_iter()
        .flat_map(|(_, args)| profile_args_in(family, &args))
        .collect()
}

/// A folder as Windows resolves it, lower case: links, junctions, `..` and 8.3 short names
/// followed (the deepest part that exists is resolved, the rest is appended). None when it
/// can't be told (a `..` in a part that doesn't exist yet).
fn resolved(path: &str) -> Option<String> {
    let full = std::path::Path::new(path);
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut at = full;
    loop {
        if let Ok(c) = std::fs::canonicalize(at) {
            let mut out = c;
            for part in tail.iter().rev() {
                out.push(part);
            }
            let s = out.to_string_lossy().to_ascii_lowercase();
            return Some(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string());
        }
        let name = at.file_name()?;
        if name == ".." || name == "." {
            return None;
        }
        tail.push(name.to_os_string());
        at = at.parent()?;
    }
}

/// Whether a folder a browser was pointed at is (or leads to) one of the browsers' own places
/// for the owner's profile. What can't be told counts as the owner's: a variable in it, a
/// relative path, a folder that doesn't resolve.
fn owner_profile_dir(folder: &str) -> bool {
    let l = folder.to_ascii_lowercase().replace('/', "\\");
    let is_owner = |p: &str| OWNER_PROFILE_DIRS.iter().any(|d| p.contains(d));
    if is_owner(&l) || l.contains('%') || l.contains('$') {
        return true;
    }
    let b = l.as_bytes();
    let absolute = (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
        || l.starts_with("\\\\");
    if !absolute {
        return true;
    }
    match resolved(&l) {
        // the default folder reached through a junction, a link, `..` or a short name
        Some(real) => is_owner(&format!("{real}\\")) || is_owner(&real),
        None => true,
    }
}

/// Whether a browser command line runs on the owner's own profile (the one holding their
/// logins). It is NOT only when every profile folder it names is a folder of its own, and it
/// names at least one, the way the browser itself reads the line (the browser takes the LAST
/// one, so one stray switch decides). Anything else is the owner's: no folder named, a switch
/// with no value (`--user-data-dir C:\x` - the space form the browser doesn't take), one of
/// the browsers' default places (also through a junction, `..` or an 8.3 name), a variable or
/// a relative path, or a `--` in front (the browser reads no switch after it).
pub fn browser_on_owner_profile(name: &str, cmd: &str) -> bool {
    family_of_name(name).is_some_and(|f| on_owner_profile(f, cmd))
}

/// [`browser_on_owner_profile`] for a browser of `family` (one known by what sits beside it).
pub fn on_owner_profile(family: Family, cmd: &str) -> bool {
    let calls = invocations_for_family(family, cmd);
    if calls.is_empty() {
        return true;
    }
    calls.iter().any(|(_, args)| {
        let named = profile_args_in(family, args);
        if named.is_empty() {
            return true;
        }
        if family == Family::Gecko && args.iter().any(|a| is_gecko_named_profile_switch(a)) {
            return true;
        }
        named.iter().any(|v| match v {
            None => true,
            Some(folder) => owner_profile_dir(folder),
        })
    })
}

/// Why a program must not be started for an agent (the extension's own refusal, a password
/// manager, a browser on the owner's profile), None when it may. Looks at the whole command
/// line, so a wrapper (`cmd /c ...`, `powershell -c ...`) doesn't hide what it starts (pure but
/// for the extension's rule, for the tests).
pub fn launch_refusal(cmd: &str) -> Option<String> {
    refusal(cmd, None, false)
}

/// [`launch_refusal`] for a line started in `cwd` (where its relative names are), on the owner's
/// own screen (`owner_screen`: `desktop=real`, where opening a file with its program is what
/// they asked for) or not.
fn refusal(cmd: &str, cwd: Option<&str>, owner_screen: bool) -> Option<String> {
    // `%NAME%` through an interpreter: the line it runs is the one with the variables put in
    // (from this process's environment, which the line is started with); a variable that isn't
    // set stays as it is and is refused below
    let expanded;
    let cmd = if has_variable(cmd, '%') && interpreted(cmd) {
        expanded = expand_env(cmd);
        expanded.as_str()
    } else {
        cmd
    };
    // PowerShell's `$env:NAME`, and a variable the line itself sets to a literal, put in the
    // same way; a program named by a variable still unknown is refused (`uncheckable`)
    let ps_expanded;
    let cmd = if cmd.contains('$') && runs_powershell(cmd) {
        ps_expanded = expand_ps_vars(cmd, &|n: &str| std::env::var(n).ok());
        ps_expanded.as_str()
    } else {
        cmd
    };
    if let Some(why) = launch_refusal_one(cmd, cwd, owner_screen) {
        return Some(why);
    }
    // 8.3 short names (`C:\PROGRA~1\KEEPAS~1\KEEPAS~1.EXE`) read spelled out
    let long = expand_short_names(cmd);
    if long != cmd {
        return launch_refusal_one(&long, cwd, owner_screen);
    }
    None
}

/// Whether a line runs through PowerShell.
fn runs_powershell(cmd: &str) -> bool {
    word_names(&cmd.to_ascii_lowercase())
        .iter()
        .any(|n| n == "powershell" || n == "pwsh")
}

/// A PowerShell line with what its variables hold put in, where the line or the environment
/// says: `$env:NAME` / `${env:NAME}` from `env` (left as it is when unset), then a `$name` the
/// line sets to a quoted literal or to `$env:NAME` (`$p = 'C:\x\tool.exe'; & $p`). A value with a
/// space goes in single-quoted, as one word. Names are matched case-insensitively, as
/// PowerShell matches them (pure but for `env`).
fn expand_ps_vars(cmd: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let quote = |v: &str| {
        if v.contains(char::is_whitespace) {
            format!("'{v}'")
        } else {
            v.to_string()
        }
    };
    // `$env:NAME` and `${env:NAME}`
    let mut out = String::with_capacity(cmd.len());
    let mut i = 0;
    while i < cmd.len() {
        let rest = &cmd[i..];
        let starts = |p: &str| {
            rest.len() >= p.len() && rest.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes())
        };
        let (skip, braced) = if starts("${env:") {
            (6, true)
        } else if starts("$env:") {
            (5, false)
        } else {
            let c = rest.chars().next().expect("not at the end");
            out.push(c);
            i += c.len_utf8();
            continue;
        };
        let name: String = rest[skip..].chars().take_while(|c| ident(*c)).collect();
        let end =
            skip + name.len() + usize::from(braced && rest[skip + name.len()..].starts_with('}'));
        match (name.is_empty(), env(&name)) {
            (false, Some(v)) => out.push_str(&quote(&v)),
            _ => out.push_str(&rest[..end.max(1)]),
        }
        i += end.max(1);
    }
    // `$name = 'literal'` (or "literal", or `$env:NAME`), read from the line as given: its uses
    // get the value. A bare word there is a command PowerShell runs, not a value
    let mut set: Vec<(String, String)> = Vec::new();
    let b = cmd.as_bytes();
    let mut j = 0;
    while j < b.len() {
        if b[j] != b'$' {
            j += 1;
            continue;
        }
        let name: String = cmd[j + 1..].chars().take_while(|c| ident(*c)).collect();
        let after = cmd[j + 1 + name.len()..].trim_start();
        if !name.is_empty()
            && let Some(v) = after.strip_prefix('=').filter(|v| !v.starts_with('='))
        {
            let v = v.trim_start();
            let lv = v.to_ascii_lowercase();
            let lit = match v.chars().next() {
                Some(q @ ('\'' | '"')) => v[1..]
                    .split(q)
                    .next()
                    .filter(|_| v[1..].contains(q))
                    .map(str::to_string),
                _ if lv.starts_with("$env:") || lv.starts_with("${env:") => {
                    let skip = if lv.starts_with("${") { 6 } else { 5 };
                    let n: String = v[skip..].chars().take_while(|c| ident(*c)).collect();
                    env(&n)
                }
                _ => None,
            };
            if let Some(lit) = lit.filter(|l| !l.is_empty() && !l.contains(['$', '(', '`'])) {
                set.push((name.to_ascii_lowercase(), lit));
            }
        }
        j += 1 + name.len();
    }
    if set.is_empty() {
        return out;
    }
    let mut res = String::with_capacity(out.len());
    let mut k = 0;
    while k < out.len() {
        let c = out[k..].chars().next().expect("not at the end");
        if c == '$' {
            let name: String = out[k + 1..].chars().take_while(|c| ident(*c)).collect();
            let low = name.to_ascii_lowercase();
            // a use, not the assignment itself
            let used = !out[k + 1 + name.len()..].trim_start().starts_with('=');
            if let Some((_, v)) = set.iter().find(|(n, _)| *n == low).filter(|_| used) {
                res.push_str(&quote(v));
                k += 1 + name.len();
                continue;
            }
        }
        res.push(c);
        k += c.len_utf8();
    }
    res
}

/// Whether a line runs through one of the [`INTERPRETERS`].
fn interpreted(cmd: &str) -> bool {
    word_names(&cmd.to_ascii_lowercase())
        .iter()
        .any(|n| INTERPRETERS.contains(&n.as_str()))
}

/// Every word of a command line that holds a `~` (a short name), spelled out where the file is.
fn expand_short_names(cmd: &str) -> String {
    if !cmd.contains('~') {
        return cmd.to_string();
    }
    let mut out = String::with_capacity(cmd.len());
    for (i, run) in cmd.split('"').enumerate() {
        if i > 0 {
            out.push('"');
        }
        if i % 2 == 1 {
            out.push_str(&long_path(run));
        } else {
            let words: Vec<String> = run
                .split(' ')
                .map(|w| {
                    if w.contains('~') {
                        long_path(w)
                    } else {
                        w.to_string()
                    }
                })
                .collect();
            out.push_str(&words.join(" "));
        }
    }
    out
}

/// The programs a script or command line hands a line to: a line run through one of them can
/// hide what it starts behind the program's own quoting.
const INTERPRETERS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
];

/// A command line's words, split as a person reads them (quotes, `&`, `|` and the like apart),
/// each its file name only, lower case, without `.exe`.
fn word_names(lower: &str) -> Vec<String> {
    lower
        .split(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | ';' | '(' | ')' | ',')
        })
        .filter(|t| !t.is_empty())
        .map(|t| {
            let t = t.rsplit(['\\', '/']).next().unwrap_or(t);
            t.strip_suffix(".exe").unwrap_or(t).to_string()
        })
        .collect()
}

/// `c<name>c` in `s`: a variable (`%name%`, `!name!`) the interpreter puts in before it runs
/// the line, so the line read here is not the line that runs.
fn has_variable(s: &str, c: char) -> bool {
    let mut it = s.split(c);
    it.next();
    let parts: Vec<&str> = it.collect();
    // every piece between two marks
    parts.len() >= 2
        && parts[..parts.len() - 1].iter().any(|p| {
            !p.is_empty()
                && p.len() <= 64
                && p.chars().all(|ch| {
                    ch.is_alphanumeric()
                        || matches!(
                            ch,
                            '_' | '~'
                                | ':'
                                | '.'
                                | '='
                                | ','
                                | '-'
                                | '$'
                                | '#'
                                | '@'
                                | '('
                                | ')'
                                | '['
                                | ']'
                                | '{'
                                | '}'
                                | '+'
                        )
                })
        })
}

/// Why a line run through an interpreter can't be checked (it spells what it runs in a way only
/// the interpreter reads), None when it can: `^` escapes, `%x%` / `!x!` variables, PowerShell's
/// encoded command, backtick escapes, here-strings and the commands that build a command.
pub fn uncheckable(cmd: &str) -> Option<&'static str> {
    let lower = cmd.to_ascii_lowercase();
    let names = word_names(&lower);
    let interp = names.iter().any(|n| INTERPRETERS.contains(&n.as_str()));
    if !interp {
        return None;
    }
    if cmd.contains('^') {
        return Some("a ^ escape");
    }
    if has_variable(cmd, '%') {
        return Some("a %variable%");
    }
    if has_variable(cmd, '!') {
        return Some("a !variable!");
    }
    let ps = names.iter().any(|n| n == "powershell" || n == "pwsh");
    if ps {
        let encoded = lower.split_whitespace().any(|w| {
            let w = w.trim_matches(['"', '\'']);
            let Some(s) = w.strip_prefix('-').or_else(|| w.strip_prefix('/')) else {
                return false;
            };
            s == "e"
                || s == "ec"
                || (s.len() >= 2 && s.starts_with("en") && "encodedcommand".starts_with(s))
                || (s.len() >= 8 && "encodedarguments".starts_with(s))
        });
        if encoded {
            return Some("an encoded command");
        }
        if cmd.contains('`') {
            return Some("a backtick escape");
        }
        if cmd.contains("@'") || cmd.contains("@\"") {
            return Some("a here-string");
        }
        for (needle, what) in [
            ("iex", "Invoke-Expression"),
            ("invoke-expression", "Invoke-Expression"),
            ("[char]", "a character code"),
            ("frombase64string", "base64"),
            ("-join", "a joined string"),
            ("-replace", "a replaced string"),
            ("'+'", "a joined string"),
            ("\"+\"", "a joined string"),
            ("' +", "a joined string"),
            ("\" +", "a joined string"),
            ("+ '", "a joined string"),
            ("+ \"", "a joined string"),
            ("scriptblock", "a script block"),
        ] {
            let hit = if needle.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
                lower
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                    .any(|w| w == needle)
            } else {
                lower.contains(needle)
            };
            if hit {
                return Some(what);
            }
        }
        // `-f` is `-File` before the script, and the format operator in `'{0:N2}' -f 3.14`:
        // only a format string a program is started from builds the program's name
        let formats = lower
            .split_whitespace()
            .any(|w| w == "-f" || w == "-format");
        if formats && computed_call(&lower) {
            return Some("a format string");
        }
    }
    None
}

/// Whether a PowerShell line starts something whose name is worked out as it runs: the call
/// or dot operator, `Start-Process` or `Invoke-Item` on an expression in brackets or a variable.
fn computed_call(lower: &str) -> bool {
    let squeezed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    [
        "&(",
        "&$",
        ".(",
        ".$",
        "start-process(",
        "start-process$",
        "saps(",
        "saps$",
        "start(",
        "start$",
        "invoke-item(",
        "ii(",
        "-filepath(",
        "-filepath$",
        "::start(",
    ]
    .iter()
    .any(|p| squeezed.contains(p))
}

/// Whether a command line hands a web address to Windows (`start https://...`, `explorer
/// https://...`, `microsoft-edge:...`, `rundll32 url.dll,...`): Windows opens it in the OWNER's
/// default browser, on their profile and on their screen.
pub fn url_handoff(cmd: &str) -> bool {
    let is_url = |w: &str| {
        let w = w.trim_matches(['"', '\'']).to_ascii_lowercase();
        w.starts_with("http://")
            || w.starts_with("https://")
            || w.starts_with("ftp://")
            || w.starts_with("www.")
            || w.starts_with("microsoft-edge:")
            || w.starts_with("msedge:")
    };
    let words: Vec<String> = cmd
        .split_whitespace()
        .map(|w| w.trim_matches(['"', '\'']).to_string())
        .filter(|w| !w.is_empty())
        .collect();
    let (prog, _) = crate::desktop::split_program(cmd);
    let prog_name = prog
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_url(prog) {
        return true;
    }
    if words.iter().any(|w| {
        let l = w.to_ascii_lowercase();
        l.starts_with("microsoft-edge:") || l.starts_with("msedge:")
    }) {
        return true;
    }
    // a browser named outright is a browser's start (its profile is asked about elsewhere)
    if family_of_name(&prog_name).is_some() || family_of_name(&format!("{prog_name}.exe")).is_some()
    {
        return false;
    }
    if !words.iter().any(|w| is_url(w)) {
        return false;
    }
    let lower: Vec<String> = words.iter().map(|w| w.to_ascii_lowercase()).collect();
    let name = |w: &str| {
        let n = w.rsplit(['\\', '/']).next().unwrap_or(w).to_string();
        n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
    };
    for (i, w) in lower.iter().enumerate() {
        let n = name(w);
        // what comes next, less a quoted title ("") and `/switches`
        let next = || {
            lower[i + 1..]
                .iter()
                .find(|x| {
                    !x.is_empty() && !x.starts_with('/') && !(x.starts_with('-') && n != "start")
                })
                .map(|x| is_url(x))
                .unwrap_or(false)
        };
        match n.as_str() {
            "start" | "explorer" | "start-process" | "saps" | "invoke-item" | "ii" | "open" => {
                if next() {
                    return true;
                }
            }
            "rundll32" => return true,
            _ => {}
        }
    }
    false
}

/// The words of a line that are where a program is named: its first, and the first after
/// `cmd /c`, `start`, `call`, a PowerShell `-Command` or call operator, or a `&` / `|` / `;`.
fn command_words(lower: &str) -> Vec<String> {
    let mut toks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in lower.chars() {
        match c {
            '"' => quoted = !quoted,
            c if !quoted && (c.is_whitespace() || matches!(c, '&' | '|' | ';' | '(' | ')')) => {
                if !cur.is_empty() {
                    toks.push(std::mem::take(&mut cur));
                }
                if !c.is_whitespace() {
                    toks.push(c.to_string());
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        toks.push(cur);
    }
    let name = |t: &str| {
        let t = t.trim_matches('\'');
        // `/c` is a switch, not a path
        let n = if t.starts_with('/') && !t[1..].contains('/') {
            t
        } else {
            t.rsplit(['\\', '/']).next().unwrap_or(t)
        };
        n.strip_suffix(".exe").unwrap_or(n).to_string()
    };
    let mut out = Vec::new();
    let mut take_next = true;
    for t in &toks {
        let n = name(t);
        if matches!(n.as_str(), "&" | "|" | ";" | "(" | ")") {
            take_next = true;
            continue;
        }
        if take_next {
            // `start` takes a quoted title and switches before the program
            if t.is_empty() || t.starts_with('/') && n.len() <= 3 && !n.contains(':') {
                continue;
            }
            out.push(n.clone());
            take_next = false;
        }
        if matches!(
            n.as_str(),
            "/c" | "/k"
                | "/r"
                | "start"
                | "call"
                | "-c"
                | "-command"
                | "/command"
                | "-file"
                | "-filepath"
                | "start-process"
                | "saps"
                | "invoke-item"
                | "ii"
        ) {
            take_next = true;
        }
    }
    out
}

/// A command line's words as a shell reads them: quoted runs whole (their quotes gone, marked
/// quoted), `&`, `|`, `;` and brackets as words of their own.
fn shell_words(cmd: &str) -> Vec<(String, bool)> {
    let mut toks: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut was_quoted) = (false, false);
    for c in cmd.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                was_quoted = true;
            }
            c if !quoted && (c.is_whitespace() || matches!(c, '&' | '|' | ';' | '(' | ')')) => {
                if !cur.is_empty() || was_quoted {
                    toks.push((std::mem::take(&mut cur), was_quoted));
                }
                was_quoted = false;
                if !c.is_whitespace() {
                    toks.push((c.to_string(), false));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || was_quoted {
        toks.push((cur, was_quoted));
    }
    toks
}

/// Whether what a hand-off opens is a program that runs (`notepad`, `tool.exe`, `x.cmd`), not a
/// document, a folder or a `scheme:` address that Windows gives to the owner's own program for
/// it (pure).
fn runs_program(target: &str) -> bool {
    let t = target.trim().trim_matches(['"', '\'']);
    if t.is_empty() {
        return true;
    }
    let low = t.to_ascii_lowercase();
    if let Some((scheme, _)) = low.split_once(':')
        && scheme.len() > 1
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return false;
    }
    let file = low.rsplit(['\\', '/']).next().unwrap_or(&low);
    if file.is_empty() || file == "." || file == ".." {
        return false;
    }
    match file.rsplit_once('.') {
        Some((_, ext)) => matches!(ext, "exe" | "com" | "bat" | "cmd"),
        // a bare name is found as a program (notepad); a path with no extension is a folder
        None => !low.contains(['\\', '/']),
    }
}

/// The URL schemes and app ids of password managers: opening one hands the manager to the agent.
const MANAGER_SCHEMES: &[&str] = &[
    "bitwarden",
    "onepassword",
    "1password",
    "keepassxc",
    "keepass",
    "kdbx",
    "dashlane",
    "lastpass",
    "nordpass",
    "enpass",
    "roboform",
    "keeper",
    "protonpass",
    "proton-pass",
];
const MANAGER_APP_IDS: &[&str] = &[
    "keepass",
    "1password",
    "agilebits",
    "bitwarden",
    "dashlane",
    "enpass",
    "roboform",
    "lastpass",
    "nordpass",
    "protonpass",
    "proton.pass",
    "keepersecurity",
    "keeperpassword",
];

/// A password manager started through its own address (`bitwarden://`, `onepassword://`) or
/// its Store app id (`shell:AppsFolder\<id>`): refused wherever the line runs (pure).
fn manager_handoff(cmd: &str) -> Option<String> {
    for (t, _) in shell_words(cmd) {
        let low = t.trim_matches('\'').to_ascii_lowercase();
        if let Some((scheme, _)) = low.split_once(':')
            && MANAGER_SCHEMES.contains(&scheme)
        {
            return Some(format!("a password manager ({scheme}:)"));
        }
        if low.starts_with("shell:") && MANAGER_APP_IDS.iter().any(|m| low.contains(m)) {
            return Some(format!("a password manager ({t})"));
        }
    }
    None
}

/// A line that hands a document, a folder or an address to the owner's own desktop shell
/// (`explorer.exe <anything>`, `start <document>`, `rundll32 url.dll,FileProtocolHandler <file>`,
/// `Start-Process <document>`): Windows opens it with the owner's own program for it, on their
/// screen (a page in their browser, signed in). Why, None when the line does none of that (pure).
fn shell_handoff(cmd: &str) -> Option<String> {
    let through = interpreted(cmd);
    if let Some(why) = handoff_in(&shell_words(cmd), through) {
        return Some(why);
    }
    // what `cmd /c "start report.pdf"` runs inside its quotes
    if through {
        for run in cmd.split('"').skip(1).step_by(2) {
            if run.trim().contains(char::is_whitespace)
                && let Some(why) = handoff_in(&shell_words(run), true)
            {
                return Some(why);
            }
        }
    }
    None
}

/// [`shell_handoff`] over a line's words; `through`: the line runs through an interpreter.
fn handoff_in(toks: &[(String, bool)], through: bool) -> Option<String> {
    const INSTEAD: &str = "start the program that opens it yourself (launch command=\"notepad.exe <file>\"), or open a web page with web action=open url=<address>";
    let sep = |t: &(String, bool)| !t.1 && matches!(t.0.as_str(), "&" | "|" | ";" | "(" | ")");
    let name = |t: &str| {
        let n = t
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(t)
            .to_ascii_lowercase();
        n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
    };
    // a word is the shell's verb as the line's program, or inside an interpreter's line
    // (`npm start`, `docker start web` are their programs' own words)
    for (i, (t, _)) in toks.iter().enumerate() {
        if i > 0 && !through {
            continue;
        }
        let args: Vec<&(String, bool)> = toks[i + 1..].iter().take_while(|a| !sep(a)).collect();
        match name(t).as_str() {
            "explorer" => {
                if let Some(a) = args.iter().find(|a| !a.0.trim().is_empty()) {
                    return Some(format!(
                        "explorer.exe hands {} to the owner's own programs, on their screen: {INSTEAD}",
                        a.0
                    ));
                }
            }
            "start" => {
                // a quoted title, then switches (`/d <folder>`, `/node <n>`, `/affinity <mask>`)
                let mut j = 0;
                if args.first().is_some_and(|a| a.1) {
                    j = 1;
                }
                while let Some(a) = args.get(j)
                    && !a.1
                    && a.0.starts_with('/')
                {
                    let sw = a.0.to_ascii_lowercase();
                    j += if matches!(sw.as_str(), "/d" | "/node" | "/affinity") {
                        2
                    } else {
                        1
                    };
                }
                if let Some(target) = args.get(j)
                    && !runs_program(&target.0)
                {
                    return Some(format!(
                        "start opens {} with the owner's own program for it, on their screen: {INSTEAD}",
                        target.0
                    ));
                }
            }
            "start-process" | "saps" => {
                let at = args
                    .iter()
                    .position(|a| a.0.eq_ignore_ascii_case("-filepath"))
                    .map(|p| p + 1)
                    .unwrap_or_else(|| {
                        args.iter()
                            .position(|a| !a.0.starts_with('-'))
                            .unwrap_or(args.len())
                    });
                if let Some(target) = args.get(at)
                    && !runs_program(target.0.trim_matches('\''))
                {
                    return Some(format!(
                        "Start-Process opens {} with the owner's own program for it, on their screen: {INSTEAD}",
                        target.0
                    ));
                }
            }
            "invoke-item" | "ii" => {
                if let Some(a) = args.iter().find(|a| !a.0.starts_with('-')) {
                    return Some(format!(
                        "Invoke-Item opens {} with the owner's own program for it, on their screen: {INSTEAD}",
                        a.0
                    ));
                }
            }
            "rundll32" => {
                let entry = args
                    .first()
                    .map(|a| a.0.to_ascii_lowercase())
                    .unwrap_or_default();
                let shell = entry.starts_with("url.dll,")
                    || entry.starts_with("ieframe.dll,")
                    || entry.starts_with("shdocvw.dll,")
                    || entry.starts_with("shell32.dll,shellexec_rundll")
                    || entry.starts_with("shell32.dll,openas_rundll");
                if shell && args.get(1).is_none_or(|t| !runs_program(&t.0)) {
                    return Some(format!(
                        "rundll32 {entry} hands {} to the owner's own programs, on their screen: {INSTEAD}",
                        args.get(1).map(|a| a.0.as_str()).unwrap_or("it")
                    ));
                }
            }
            _ => {}
        }
    }
    None
}

/// The refusal of [`launch_refusal`] for one spelling of the line.
fn launch_refusal_one(cmd: &str, cwd: Option<&str>, owner_screen: bool) -> Option<String> {
    let lower = cmd.to_ascii_lowercase();
    if let Some(why) = crate::ext::ext().launch_refusal.and_then(|f| f(cmd, cwd)) {
        return Some(why);
    }
    if let Some(how) = uncheckable(cmd) {
        return Some(format!(
            "this line can't be checked ({how} through a command interpreter): start the program itself"
        ));
    }
    if url_handoff(cmd) {
        return Some(
            "a web address handed to Windows opens in the OWNER's own browser, on their profile and their screen. Use web action=open url=<address> (clippy's own browser), or launch command=\"msedge.exe <address>\"".into(),
        );
    }
    if let Some(why) = manager_handoff(cmd) {
        return Some(why);
    }
    // a PowerShell program still named by a variable once `$env:NAME` and the line's own
    // literals are put in (`refusal`): what it starts can't be known here. On the owner's own
    // screen it is theirs to run
    if !owner_screen && runs_powershell(cmd) && computed_call(&lower) {
        return Some(
            "this line can't be checked (a program named by a variable whose value the line doesn't give, through PowerShell): name the program, or set the variable to a quoted path in the line".into(),
        );
    }
    // on the owner's own screen opening a file with its program is what they asked for
    if !owner_screen && let Some(why) = shell_handoff(cmd) {
        return Some(why);
    }
    for w in command_words(&lower) {
        let exe = format!("{w}.exe");
        if CLI_MANAGERS.contains(&exe.as_str()) {
            return Some(format!("a password manager ({exe})"));
        }
    }
    if let Some(why) = clippy_profile_refusal(cmd) {
        return Some(why);
    }
    let tokens: Vec<String> = lower
        .split(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | ';' | '(' | ')' | ',')
        })
        .filter(|t| !t.is_empty())
        .map(|t| t.rsplit(['\\', '/']).next().unwrap_or(t).to_string())
        .collect();
    let exes: Vec<String> = tokens
        .iter()
        .map(|t| {
            if t.ends_with(".exe") {
                t.clone()
            } else {
                format!("{t}.exe")
            }
        })
        .collect();
    let extra = extra_names();
    for exe in &exes {
        if MANAGERS.contains(&exe.as_str()) || extra.contains(exe) {
            return Some(format!("a password manager ({exe})"));
        }
    }
    for exe in &exes {
        if browser_on_owner_profile(exe, cmd) {
            return Some(format!(
                "{exe} on the owner's own profile (it holds their logins): {}",
                own_folder_how(family_of_name(exe), exe)
            ));
        }
    }
    // the program files the line names, by what they are rather than what they are called
    for path in program_paths(cmd) {
        let name = path.rsplit(['\\', '/']).next().unwrap_or(&path).to_string();
        if let Some(m) = manager_file(&path) {
            return Some(format!("a password manager ({name}: {m})"));
        }
        if let Some(f) = family_of_file(&path)
            && on_owner_profile(f, cmd)
        {
            return Some(format!(
                "{name} is a browser, and on the owner's own profile (it holds their logins): {}",
                own_folder_how(Some(f), &name)
            ));
        }
    }
    // Firefox and its kin: one profile named (Firefox takes the first, a reader the last: two
    // would let a line say one folder and start on another), and a start of its own
    if let Some(exe) = exes
        .iter()
        .find(|e| is_gecko(e))
        .cloned()
        .or_else(|| (line_family(cmd) == Some(Family::Gecko)).then(|| "firefox.exe".into()))
    {
        if gecko_profiles(cmd) > 1 {
            return Some(format!(
                "{exe} with more than one profile named (-profile, -P): name one. {}",
                own_folder_how(Some(Family::Gecko), &exe)
            ));
        }
        if !gecko_new_instance(cmd) {
            return Some(format!(
                "{exe} without -new-instance: the start may be handed to a copy already running (the owner's, on their profile and their screen). {}",
                own_folder_how(Some(Family::Gecko), &exe)
            ));
        }
    }
    let is_edge = exes.iter().any(|e| e == "msedge.exe")
        || program_paths(cmd).iter().any(|p| is_edge_file(p));
    if is_edge && !edge_signin_off(cmd) {
        return Some(format!(
            "msedge.exe without --disable-features={EDGE_NO_SIGNIN}: Edge signs a NEW profile folder in to the owner's Microsoft account by itself and syncs their favourites and saved passwords into it. Name the browser plainly (msedge.exe <page>): launch gives it clippy's own profile and the switches it needs"
        ));
    }
    None
}

/// How a browser of `family` is started on a folder of its own, for a refusal (pure).
fn own_folder_how(family: Option<Family>, exe: &str) -> String {
    match family {
        Some(Family::Gecko) => format!(
            "name the browser plainly ({exe} <page>: launch gives it a profile of clippy's own) or start it with -profile \"<the full path of a folder of its own>\" -new-instance"
        ),
        _ => format!(
            "name the browser plainly ({exe} <page>: launch gives it a profile of clippy's own) or start it with --user-data-dir=<the full path of a folder of its own> (with the = sign)"
        ),
    }
}

/// The existing program files a command line names: its program, and every word (quoted runs
/// whole) that is an absolute path to an `.exe` - what a wrapper (`cmd /c`, `start`) starts.
fn program_paths(cmd: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let (prog, _) = crate::desktop::split_program(cmd);
    words.push(prog.trim_matches('"').to_string());
    for (p, _) in browser_invocations_inner(cmd, 0).0 {
        words.push(p);
    }
    for (i, run) in cmd.split('"').enumerate() {
        if i % 2 == 1 {
            words.push(run.to_string());
        } else {
            words.extend(
                run.split(|c: char| {
                    c.is_whitespace() || matches!(c, '&' | '|' | ';' | '(' | ')' | ',')
                })
                .map(str::to_string),
            );
        }
    }
    let mut out: Vec<String> = Vec::new();
    for w in words {
        let w = w.trim().trim_matches('\'').to_string();
        let b = w.as_bytes();
        let absolute = (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/'))
            || w.starts_with("\\\\");
        if !absolute || !w.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        let long = long_path(&w);
        if std::path::Path::new(&long).is_file() && !out.contains(&long) {
            out.push(long);
        }
    }
    out
}

/// Switches an agent may add to clippy's own browser after the ones clippy gives it: where the
/// window goes and how it looks. Anything else (a proxy, a certificate check turned off, an
/// extension) would put the owner's site sign-ins in clippy's profile within its reach.
const HARMLESS_SWITCHES: &[&str] = &[
    "new-window",
    "new-tab",
    "start-maximized",
    "window-size",
    "window-position",
    "lang",
    "force-device-scale-factor",
    "app",
    "incognito",
    "inprivate",
];

/// [`HARMLESS_SWITCHES`] of a Firefox-family browser: a new window or tab, a private window,
/// the window's size.
const GECKO_HARMLESS_SWITCHES: &[&str] =
    &["new-window", "new-tab", "private-window", "width", "height"];

/// The switches an agent may add to clippy's own browser of `family`.
fn harmless(family: Family) -> &'static [&'static str] {
    match family {
        Family::Chromium => HARMLESS_SWITCHES,
        Family::Gecko => GECKO_HARMLESS_SWITCHES,
    }
}

/// A word Chromium reads as a switch: `-x`, `--x` or (on Windows) `/x`; its name lower case.
/// Expects an already-tokenized argument (`argv`): quotes are NOT stripped here, so a literal
/// single-quoted `'--flag'` or escaped `"\"--flag\""` is not a switch.
/// A web address (`https://`, `file:///`) is no switch.
fn switch_name(word: &str) -> Option<String> {
    let body = word
        .strip_prefix("--")
        .or_else(|| word.strip_prefix('-'))
        .or_else(|| word.strip_prefix('/'))?;
    let name = body.split('=').next().unwrap_or("").to_ascii_lowercase();
    let ok = !name.is_empty()
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(name)
}

/// A command line's arguments as the program itself gets them: Windows' own splitter
/// (`CommandLineToArgvW`), which Chromium uses, so `\"` is a quote character inside a word and
/// not the end of a quoted run. `line` is the whole line, its program first.
pub fn argv(line: &str) -> Vec<String> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::UI::Shell::CommandLineToArgvW;
    let w = crate::util::wide(line);
    let mut n = 0i32;
    // SAFETY: a NUL-terminated line; the array Windows returns is read within its count and
    // freed once.
    unsafe {
        let list = CommandLineToArgvW(windows::core::PCWSTR(w.as_ptr()), &mut n);
        if list.is_null() {
            return Vec::new();
        }
        let out = (0..n.max(0) as usize)
            .map(|i| (*list.add(i)).to_string().unwrap_or_default())
            .collect();
        let _ = LocalFree(Some(HLOCAL(list.cast())));
        out
    }
}

/// The arguments of a line's tail (`rest`: what follows its program), split as [`argv`] does.
fn args_of(rest: &str) -> Vec<String> {
    // a program word of our own in front: the first word is split by other rules
    argv(&format!("x {rest}")).into_iter().skip(1).collect()
}

/// The words of a browser line's tail that are switches ([`switch_name`]), as the browser
/// splits them ([`argv`]); none after a bare `--` (Chromium reads no switch after it).
fn switches_of(rest: &str) -> Vec<String> {
    args_of(rest)
        .iter()
        .take_while(|a| a.as_str() != "--")
        .filter_map(|a| switch_name(a))
        .collect()
}

/// The lines [`agent_browser_line`] made (in full) and the agent's part of each: a line naming
/// clippy's own profile folder starts only as one of these.
fn built() -> &'static std::sync::Mutex<Vec<(String, String)>> {
    use std::sync::{Mutex, OnceLock};
    static BUILT: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    BUILT.get_or_init(|| Mutex::new(Vec::new()))
}

/// Whether a profile folder is one of clippy's own browsers' (`<settings>\browser-<name>`): the
/// one the owner signs in to sites in (`web action=owner`).
fn clippy_profile(folder: &str) -> bool {
    let Some(root) = crate::desktop::settings_dir() else {
        return false;
    };
    let root = root.to_string_lossy().to_ascii_lowercase();
    let f = folder.to_ascii_lowercase().replace('/', "\\");
    let f = resolved(&f).unwrap_or(f);
    let root = resolved(&root).unwrap_or(root);
    f.strip_prefix(&root)
        .and_then(|r| r.strip_prefix('\\'))
        .is_some_and(|r| r.starts_with("browser-"))
}

/// Why a browser line on clippy's own profile folder may not start: it wasn't made by clippy
/// (an agent naming the folder itself can add any switch), or the agent's part of it carries a
/// switch that isn't [`harmless`] for its family. None for any other line.
fn clippy_profile_refusal(cmd: &str) -> Option<String> {
    let (prog, _) = crate::desktop::split_program(cmd);
    let exe = prog
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(prog)
        .to_ascii_lowercase();
    let exe = if exe.ends_with(".exe") {
        exe
    } else {
        format!("{exe}.exe")
    };
    let family =
        family_of_name(&exe).or_else(|| family_of_file(&long_path(prog.trim_matches('"'))))?;
    let folder = profile_folder(family, cmd)?;
    // a built line as it was made, or with its program found by App Paths (the full path of the
    // same program, the rest as built)
    let (_, rest) = crate::desktop::split_program(cmd);
    let same = |line: &str| {
        let (p, r) = crate::desktop::split_program(line);
        let base = p
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(p)
            .to_ascii_lowercase();
        let base = if base.ends_with(".exe") {
            base
        } else {
            format!("{base}.exe")
        };
        line == cmd || (r == rest && base == exe)
    };
    let agents = {
        let b = built()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        b.iter()
            .find(|(line, _)| same(line))
            .map(|(_, r)| r.clone())
    };
    let dash = if family == Family::Gecko { "-" } else { "--" };
    match agents {
        Some(part) => bad_switch(&part, family).map(|s| {
            format!("{dash}{s} on clippy's own browser (it holds the sites the owner signed in to). Allowed after the page: {}", harmless(family).join(", "))
        }),
        None if clippy_profile(&folder) => Some(format!(
            "{exe} on clippy's own browser profile, named by hand (it holds the sites the owner signed in to): name the browser plainly ({exe} <page>), and clippy gives it that profile"
        )),
        None => None,
    }
}

/// The first switch in an agent's part of a line that isn't [`harmless`] for `family`.
fn bad_switch(part: &str, family: Family) -> Option<String> {
    let handed = HANDED_SWITCH.trim().trim_start_matches('-');
    switches_of(part)
        .into_iter()
        .find(|s| s != handed && !harmless(family).contains(&s.as_str()))
}

/// A Chromium browser started with nothing said about its profile (`msedge.exe <url>`): the
/// line with a folder of its own (`folder(exe)`, clippy's: given for the tests) and the switches
/// an agent's browser needs ([`EDGE_HIDDEN_FLAGS`]), so it starts in one call instead of two
/// refusals. None when the line
/// is not such a start, already names a profile, or carries a `--` or a `--disable-features` of
/// its own: then the refusals say what to add.
///
/// `port` is the DevTools port (loopback) the browser is told to take, one clippy found free.
/// NOT 0 ("pick one"): Chromium sets `navigator.webdriver` for that value, and with
/// `--disable-gpu` it draws with "Microsoft Basic Render Driver" - a site's bot check reads
/// both, and a shop shows its robot page (with a named port and the PC's own
/// GPU the flag is false and the page's picture is as live). `--disable-background-mode`: a
/// browser whose last window closed must end, or the next start on this profile is handed to
/// a process on a desktop nobody sees.
pub fn agent_browser_line(cmd: &str, folder: &dyn Fn(&str) -> String, port: u16) -> Option<String> {
    let (prog, rest) = crate::desktop::split_program(cmd);
    let base = prog.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    let exe = if base.ends_with(".exe") {
        base
    } else {
        format!("{base}.exe")
    };
    // a proxy hands its line to the browser already running: on the owner's profile
    if family_of_name(&exe) != Some(Family::Chromium) || exe.ends_with("_proxy.exe") {
        return None;
    }
    // only switches count: a page's address may hold any text
    let switches = switches_of(rest);
    if switches
        .iter()
        .any(|s| s == "user-data-dir" || s == "disable-features")
        || args_of(rest).iter().any(|t| t == "--")
    {
        return None;
    }
    let features = if exe == "msedge.exe" {
        format!("{EDGE_NO_SIGNIN},CalculateNativeWinOcclusion")
    } else {
        "CalculateNativeWinOcclusion".to_string()
    };
    let program = if cmd.trim_start().starts_with('"') {
        format!("\"{prog}\"")
    } else {
        prog.to_string()
    };
    // port 0: no DevTools port at all (the owner's own sign-in browser: nothing reads it)
    let port = if port == 0 {
        String::new()
    } else {
        format!(" --remote-debugging-port={port}")
    };
    let line = format!(
        "{program} \"--user-data-dir={}\" --no-first-run --no-default-browser-check --disable-sync --disable-background-mode --disable-backgrounding-occluded-windows{port} --disable-features={features}{rest}",
        folder(&exe)
    );
    remember_built(&line, rest);
    Some(line)
}

/// A line [`agent_browser_line`] or [`gecko_browser_line`] made, and the agent's part of it.
fn remember_built(line: &str, rest: &str) {
    let mut b = built()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if b.len() >= 64 {
        b.remove(0);
    }
    b.push((line.to_string(), rest.to_string()));
}

/// The analogue of [`agent_browser_line`] for Firefox and its kin (`firefox.exe <url>`): the
/// line with a folder of its own (`folder(exe)`, clippy's: given for the tests), `-no-remote
/// -new-instance` (a start is never handed to a Firefox already running, which may be the
/// owner's, on their profile and their screen), then what the agent gave. None when the line is
/// not such a start, already names a profile (`-profile`, `-P`, `-ProfileManager`) or carries a
/// `--`: then the refusals say what to add. The same refusals hold for what the agent added
/// ([`GECKO_HARMLESS_SWITCHES`]). The folder's `user.js` (no first-run pages, accessibility on)
/// is the caller's to write before the start (`browser::prepare_gecko`). Firefox has no
/// DevTools port here: its page's picture is its window's own.
pub fn gecko_browser_line(cmd: &str, folder: &dyn Fn(&str) -> String) -> Option<String> {
    let (prog, rest) = crate::desktop::split_program(cmd);
    let base = prog.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    let exe = if base.ends_with(".exe") {
        base
    } else {
        format!("{base}.exe")
    };
    if family_of_name(&exe) != Some(Family::Gecko) {
        return None;
    }
    if switches_of(rest)
        .iter()
        .any(|s| matches!(s.as_str(), "profile" | "p" | "profilemanager"))
        || args_of(rest).iter().any(|t| t == "--")
    {
        return None;
    }
    let program = if cmd.trim_start().starts_with('"') {
        format!("\"{prog}\"")
    } else {
        prog.to_string()
    };
    let line = format!(
        "{program} -profile \"{}\" -no-remote -new-instance{rest}",
        folder(&exe)
    );
    remember_built(&line, rest);
    Some(line)
}

/// The Edge feature that signs a new profile in to the Windows user's Microsoft account with no
/// question asked: `msedge --user-data-dir=<a new folder>` comes up signed in and holds the
/// owner's favourites and a filled `Login Data` within ten seconds - a "profile of its own"
/// that is the owner's logins after all.
pub const EDGE_NO_SIGNIN: &str = "msImplicitSignin";

/// What an agent's Edge is started with: no implicit sign-in, and (the other thing found the
/// same day) a page that paints on a hidden desktop - Chromium draws nothing there with its GPU
/// compositor or while it takes the window for covered.
pub const EDGE_HIDDEN_FLAGS: &str = "--disable-features=msImplicitSignin,CalculateNativeWinOcclusion --disable-sync --disable-gpu --disable-backgrounding-occluded-windows --remote-debugging-port=0";

/// Whether an already-tokenized Edge `args` slice (`argv[1..]`) disables [`EDGE_NO_SIGNIN`]:
/// no `--enable-features` before `--` may mention [`EDGE_NO_SIGNIN`], and the LAST
/// `--disable-features` before `--` must list [`EDGE_NO_SIGNIN`] (a trailing empty
/// `--disable-features` or `--disable-features=` clears it).
fn edge_signin_off_args(args: &[String]) -> bool {
    let before_end: Vec<&String> = args.iter().take_while(|a| a.as_str() != "--").collect();
    let enabled = before_end.iter().any(|a| {
        switch_name(a).as_deref() == Some("enable-features")
            && a.split_once('=')
                .map(|(_, v)| v)
                .unwrap_or("")
                .split(',')
                .any(|f| {
                    let feat = f.split(['<', ':']).next().unwrap_or("").trim();
                    feat.eq_ignore_ascii_case(EDGE_NO_SIGNIN)
                })
    });
    if enabled {
        return false;
    }
    let last = before_end
        .iter()
        .copied()
        .rfind(|a| switch_name(a).as_deref() == Some("disable-features"));
    last.is_some_and(|a| {
        a.split_once('=')
            .map(|(_, v)| v)
            .unwrap_or("")
            .split(',')
            .any(|f| f.trim().eq_ignore_ascii_case(EDGE_NO_SIGNIN))
    })
}

/// Whether an Edge command line switches the implicit sign-in off: uses real `CommandLineToArgvW`
/// tokenization for direct and wrapped launches, refuses if `--enable-features` mentions
/// [`EDGE_NO_SIGNIN`], and requires the LAST `--disable-features` before `--` to list it.
pub fn edge_signin_off(cmd: &str) -> bool {
    let (calls, wrapped) = browser_invocations_inner(cmd, 0);
    if !wrapped {
        return calls
            .first()
            .is_some_and(|(_, args)| edge_signin_off_args(args));
    }
    let edge_calls: Vec<_> = calls
        .into_iter()
        .filter(|(prog, _)| {
            exe_name_of(prog) == "msedge.exe" || is_edge_file(&long_path(prog.trim_matches('"')))
        })
        .collect();
    !edge_calls.is_empty()
        && edge_calls
            .iter()
            .all(|(_, args)| edge_signin_off_args(args))
}

/// The profile folder a browser's command line puts it on (the last one named: Chromium's
/// `--user-data-dir=`, Firefox's `-profile`), by the browser's program name.
pub fn own_profile_folder(name: &str, cmd: &str) -> Option<String> {
    profile_folder(family_of_name(name)?, cmd)
}

/// Whether a Firefox-family command line is one of its child processes' (a page's, a GPU
/// one's: `-contentproc`), which name no profile and belong to the browser that started them.
pub fn gecko_child(cmd: &str) -> bool {
    argv(cmd)
        .iter()
        .any(|a| a.eq_ignore_ascii_case("-contentproc"))
}

/// The profile folder a browser of `family` takes from its command line: Chromium the LAST
/// `--user-data-dir=`, Firefox the FIRST `-profile` (a line naming more than one is refused
/// before it starts: [`gecko_profiles`]).
pub fn profile_folder(family: Family, cmd: &str) -> Option<String> {
    match family {
        Family::Chromium => chromium_profile_folder(cmd),
        Family::Gecko => profile_args(Family::Gecko, cmd)
            .into_iter()
            .next()
            .flatten(),
    }
}

/// How many profiles a Firefox-family line names: each `-profile` / `--profile=` and each
/// `-P` (a named profile, or the profile manager), with `-` / `--` / `/` (pure).
pub fn gecko_profiles(cmd: &str) -> usize {
    invocations_for_family(Family::Gecko, cmd)
        .into_iter()
        .map(|(_, args)| {
            let named = args
                .iter()
                .filter(|a| is_gecko_named_profile_switch(a))
                .count();
            // Count `-profile` / `--profile=` even after `--` (fail-closed)
            let mut explicit = 0usize;
            let mut i = 0;
            while i < args.len() {
                let a = &args[i];
                if let Some(body) = a.strip_prefix("--") {
                    if body.eq_ignore_ascii_case("profile") {
                        explicit += 1;
                        i += if i + 1 < args.len() { 2 } else { 1 };
                        continue;
                    }
                    if body
                        .split_once('=')
                        .is_some_and(|(n, _)| n.eq_ignore_ascii_case("profile"))
                    {
                        explicit += 1;
                    }
                } else if let Some(body) = a.strip_prefix('-').or_else(|| a.strip_prefix('/'))
                    && body.eq_ignore_ascii_case("profile")
                {
                    explicit += 1;
                    i += if i + 1 < args.len() { 2 } else { 1 };
                    continue;
                }
                i += 1;
            }
            explicit + named
        })
        .sum()
}

/// Whether a Firefox-family line carries `-new-instance`: the switch that keeps a start from
/// being handed to a copy already running (`-no-remote` did that once; current Firefox drops
/// it unread, nsAppRunner.cpp). Without it a start may go to the owner's own Firefox (pure).
pub fn gecko_new_instance(cmd: &str) -> bool {
    let calls = invocations_for_family(Family::Gecko, cmd);
    !calls.is_empty()
        && calls.iter().all(|(_, args)| {
            args.iter()
                .take_while(|a| a.as_str() != "--")
                .any(|a| switch_name(a).as_deref() == Some("new-instance"))
        })
}

/// The profile folder a Chromium command line names last (the one the browser takes).
fn chromium_profile_folder(cmd: &str) -> Option<String> {
    profile_args(Family::Chromium, cmd)
        .into_iter()
        .flatten()
        .next_back()
}

/// Whether the text of a Chromium `Local State` says a profile in that folder holds an account
/// (`profile.info_cache.<profile>.user_name` / `gaia_id` / `gaia_name`): the browser then syncs
/// that account's favourites and passwords into the folder.
pub fn local_state_signed_in(text: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    v.pointer("/profile/info_cache")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|profiles| {
            profiles.values().any(|p| {
                ["user_name", "gaia_id", "gaia_name"].iter().any(|k| {
                    p.get(k)
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|s| !s.is_empty())
                })
            })
        })
}

/// The keys a Chromium `Local State` holds its profile's saved passwords and cookies under
/// (`os_crypt.encrypted_key`, `os_crypt.app_bound_encrypted_key`). A new profile makes keys of
/// its own; a folder COPIED from the owner's has theirs, and opens their logins with them.
pub fn local_state_keys(text: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    [
        "/os_crypt/encrypted_key",
        "/os_crypt/app_bound_encrypted_key",
    ]
    .iter()
    .filter_map(|p| v.pointer(p).and_then(serde_json::Value::as_str))
    .filter(|k| k.len() >= 16)
    .map(str::to_string)
    .collect()
}

/// The browsers' own profile folders under `%LOCALAPPDATA%` / `%APPDATA%` (where `Local State` is).
const OWNER_LOCAL_STATES: &[(bool, &str)] = &[
    (true, r"Google\Chrome\User Data"),
    (true, r"Google\Chrome Beta\User Data"),
    (true, r"Google\Chrome SxS\User Data"),
    (true, r"Microsoft\Edge\User Data"),
    (true, r"Microsoft\Edge Beta\User Data"),
    (true, r"Microsoft\Edge Dev\User Data"),
    (true, r"Microsoft\Edge SxS\User Data"),
    (true, r"BraveSoftware\Brave-Browser\User Data"),
    (true, r"Vivaldi\User Data"),
    (true, r"Chromium\User Data"),
    (true, r"Yandex\YandexBrowser\User Data"),
    (true, r"Thorium\User Data"),
    (true, r"Naver\Naver Whale\User Data"),
    (false, r"Opera Software\Opera Stable"),
    (false, r"Opera Software\Opera GX Stable"),
];

/// The keys of the owner's own browser profiles ([`local_state_keys`] of each default folder),
/// read once a process (looked at again after ten minutes).
fn owner_keys() -> HashSet<String> {
    use std::sync::{Mutex, OnceLock};
    type Keys = Option<(std::time::Instant, HashSet<String>)>;
    static KEYS: OnceLock<Mutex<Keys>> = OnceLock::new();
    let cell = KEYS.get_or_init(|| Mutex::new(None));
    let mut g = cell
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, keys)) = g.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(600)
    {
        return keys.clone();
    }
    let mut keys = HashSet::new();
    for (local, rel) in OWNER_LOCAL_STATES {
        let Some(base) = std::env::var_os(if *local { "LOCALAPPDATA" } else { "APPDATA" }) else {
            continue;
        };
        let file = std::path::Path::new(&base).join(rel).join("Local State");
        if std::fs::metadata(&file).is_ok_and(|m| m.len() <= 8 * 1024 * 1024)
            && let Ok(t) = std::fs::read_to_string(&file)
        {
            keys.extend(local_state_keys(&t));
        }
    }
    *g = Some((std::time::Instant::now(), keys.clone()));
    keys
}

/// Why a browser profile folder holds the owner's logins (pure): an account is signed in to
/// it, or its keys are those of one of the owner's own profiles (a copy).
pub fn local_state_owners(text: &str, owner: &HashSet<String>) -> Option<&'static str> {
    local_state_owners_with(text, owner, &HashSet::new())
}

/// [`local_state_owners`], and a copy of clippy's own browser profile (`clippy`: its keys),
/// which holds the sites the owner signed in to there (pure).
pub fn local_state_owners_with(
    text: &str,
    owner: &HashSet<String>,
    clippy: &HashSet<String>,
) -> Option<&'static str> {
    if local_state_signed_in(text) {
        return Some("signed in to an account");
    }
    let keys = local_state_keys(text);
    if keys.iter().any(|k| owner.contains(k)) {
        return Some("a copy of the owner's own profile (their saved passwords open with its key)");
    }
    keys.iter().any(|k| clippy.contains(k)).then_some(
        "a copy of clippy's own browser profile (the sites the owner signed in to there open with its key)",
    )
}

/// The keys of clippy's own browser profiles: every `browser-*\Local State` under `root` (the
/// settings folder). Read at each ask: a profile made a moment ago counts at once.
pub fn clippy_keys_in(root: &std::path::Path) -> HashSet<String> {
    let mut keys = HashSet::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return keys;
    };
    for e in rd.flatten().take(64) {
        if !e
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("browser-")
        {
            continue;
        }
        let file = e.path().join("Local State");
        if std::fs::metadata(&file).is_ok_and(|m| m.len() <= 8 * 1024 * 1024)
            && let Ok(t) = std::fs::read_to_string(&file)
        {
            keys.extend(local_state_keys(&t));
        }
    }
    keys
}

/// Why a Firefox-family profile folder holds the owner's logins (pure): an account is signed in
/// to it (`signed_in`: its `signedInUser.json`; the browser syncs that account's saved passwords
/// into it), or its key file (`key`: a digest of its `key4.db`, which opens its saved passwords)
/// is one of the owner's own profiles' (a copy) or of clippy's own browser's (`clippy`).
pub fn gecko_owners(
    signed_in: bool,
    key: Option<u64>,
    owner: &HashSet<u64>,
    clippy: &HashSet<u64>,
) -> Option<&'static str> {
    if signed_in {
        return Some("signed in to an account");
    }
    let key = key?;
    if owner.contains(&key) {
        return Some("a copy of the owner's own profile (their saved passwords open with its key)");
    }
    clippy.contains(&key).then_some(
        "a copy of clippy's own browser profile (the sites the owner signed in to there open with its key)",
    )
}

/// A digest of a small file's bytes (a `key4.db`), None when it can't be read.
fn file_key(file: &std::path::Path) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    if std::fs::metadata(file).ok()?.len() > 16 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    Some(h.finish())
}

/// Where Firefox and its kin keep the owner's profiles, under `%APPDATA%`.
const OWNER_GECKO_ROOTS: &[&str] = &[
    r"Mozilla\Firefox\Profiles",
    r"librewolf\Profiles",
    r"Waterfox\Profiles",
    r"Floorp\Profiles",
    r"zen\Profiles",
];

/// The `key4.db` digests of the owner's own Firefox-family profiles, read once a process
/// (looked at again after ten minutes).
fn gecko_owner_keys() -> HashSet<u64> {
    use std::sync::{Mutex, OnceLock};
    type Keys = Option<(std::time::Instant, HashSet<u64>)>;
    static KEYS: OnceLock<Mutex<Keys>> = OnceLock::new();
    let cell = KEYS.get_or_init(|| Mutex::new(None));
    let mut g = cell
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((at, keys)) = g.as_ref()
        && at.elapsed() < std::time::Duration::from_secs(600)
    {
        return keys.clone();
    }
    let mut keys = HashSet::new();
    if let Some(base) = std::env::var_os("APPDATA") {
        for rel in OWNER_GECKO_ROOTS {
            let Ok(rd) = std::fs::read_dir(std::path::Path::new(&base).join(rel)) else {
                continue;
            };
            for e in rd.flatten().take(32) {
                keys.extend(file_key(&e.path().join("key4.db")));
            }
        }
    }
    *g = Some((std::time::Instant::now(), keys.clone()));
    keys
}

/// The `key4.db` digests of clippy's own Firefox-family browser profiles under `root` (the
/// settings folder).
fn clippy_gecko_keys_in(root: &std::path::Path) -> HashSet<u64> {
    let mut keys = HashSet::new();
    let Ok(rd) = std::fs::read_dir(root) else {
        return keys;
    };
    for e in rd.flatten().take(64) {
        if e.file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("browser-")
        {
            keys.extend(file_key(&e.path().join("key4.db")));
        }
    }
    keys
}

/// Whether the browser profile folder `folder` holds the owner's logins ([`profile_owners`]).
pub fn profile_signed_in(folder: &str) -> bool {
    profile_owners(folder).is_some()
}

/// A file's size and write time, None when it isn't there.
type Stamp = Option<(u64, Option<std::time::SystemTime>)>;

fn stamp_of(file: &std::path::Path) -> Stamp {
    std::fs::metadata(file)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

/// Why the browser profile folder `folder` holds the owner's logins, None when it doesn't: a
/// Chromium folder by its `Local State` ([`local_state_owners`]), a Firefox-family one by its
/// `signedInUser.json` and `key4.db` ([`gecko_owners`]). Asked at every scan, so the answer is
/// kept until those files change (their size and write time). A file that can't be read (not
/// written yet) holds nothing.
pub fn profile_owners(folder: &str) -> Option<&'static str> {
    use std::sync::{Mutex, OnceLock};
    type Seen = HashMap<String, ([Stamp; 3], Option<&'static str>)>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    let dir = std::path::Path::new(folder);
    let file = dir.join("Local State");
    let stamp = [
        stamp_of(&file),
        stamp_of(&dir.join("key4.db")),
        stamp_of(&dir.join("signedInUser.json")),
    ];
    if stamp.iter().all(Option::is_none) {
        return None;
    }
    let key = folder.to_ascii_lowercase();
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((s, v)) = seen.get(&key)
        && *s == stamp
    {
        return *v;
    }
    // clippy's own profile carries its own keys; any other folder that does is a copy of it
    let own = clippy_profile(folder);
    let root = crate::desktop::settings_dir().filter(|_| !own);
    let chromium_why = match stamp[0] {
        Some((len, _)) if len > 8 * 1024 * 1024 => {
            Some("a Local State file larger than 8 MB (cannot be checked)")
        }
        Some(_) => {
            let clippy = root.as_deref().map(clippy_keys_in).unwrap_or_default();
            std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| local_state_owners_with(&t, &owner_keys(), &clippy))
        }
        None => None,
    };
    let v = chromium_why.or_else(|| {
        if stamp[1].is_none() && stamp[2].is_none() {
            return None;
        }
        let clippy = root
            .as_deref()
            .map(clippy_gecko_keys_in)
            .unwrap_or_default();
        gecko_owners(
            stamp[2].is_some(),
            file_key(&dir.join("key4.db")),
            &gecko_owner_keys(),
            &clippy,
        )
    });
    if seen.len() > 64 {
        seen.clear();
    }
    seen.insert(key, (stamp, v));
    v
}

/// [`launch_refusal`], and a look inside the scripts and shortcuts the command names (`cwd`:
/// where a relative name is looked for): a launcher names nothing refused on the command line
/// and starts the app all the same. Batch files, PowerShell scripts, Windows Script Host scripts
/// (`.vbs`, `.js` run by Windows rather than node), shortcuts (`.lnk`: their target and its
/// arguments) and internet shortcuts (`.url`). One level; whatever still slips through is
/// private to the scan once it runs.
pub fn launch_refusal_in(cmd: &str, cwd: Option<&str>) -> Option<String> {
    launch_refusal_for(cmd, cwd, false)
}

/// [`launch_refusal_in`] for a start on the owner's own screen (`owner_screen`: `desktop=real`)
/// or not: there a document or folder handed to Windows opens with the owner's own program, as
/// they asked; anywhere else it is refused ([`shell_handoff`]).
pub fn launch_refusal_for(cmd: &str, cwd: Option<&str>, owner_screen: bool) -> Option<String> {
    if let Some(why) = refusal(cmd, cwd, owner_screen) {
        return Some(why);
    }
    // a profile folder that already holds the owner's logins (Edge signed an earlier run in, or
    // it was copied from one of theirs), whatever the folder is called
    if let Some(family) = line_family(cmd)
        && let Some(folder) = profile_folder(family, cmd)
        && let Some(why) = profile_owners(&folder)
    {
        return Some(format!(
            "a browser on a profile folder that is {why} ({folder}): it holds the owner's logins. Start it on a new, empty folder"
        ));
    }
    let lower = cmd.to_ascii_lowercase();
    let by_node = word_names(&lower)
        .iter()
        .any(|w| w == "node" || w == "bun" || w == "deno");
    for file in script_files(cmd, cwd) {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let ext = file
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext == "js" && by_node {
            continue;
        }
        if let Some(why) = script_refusal(&file, &ext) {
            return Some(format!("{why} (started by {name})"));
        }
    }
    None
}

/// The family of a line's program, when it is a browser (by name or by what sits beside it).
fn line_family(cmd: &str) -> Option<Family> {
    let (prog, _) = crate::desktop::split_program(cmd);
    let p = prog.trim_matches('"');
    let base = p
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(p)
        .to_ascii_lowercase();
    let exe = if base.ends_with(".exe") {
        base
    } else {
        format!("{base}.exe")
    };
    family_of_name(&exe).or_else(|| family_of_file(&long_path(p)))
}

/// Why a script or shortcut may not be started (what it starts, line by line), None when it may.
fn script_refusal(file: &std::path::Path, ext: &str) -> Option<String> {
    match ext {
        "lnk" => {
            let (target, args) = shortcut_target(file)?;
            let line = if target.contains(' ') {
                format!("\"{target}\" {args}")
            } else {
                format!("{target} {args}")
            };
            return launch_refusal(line.trim());
        }
        "url" => {
            let text = std::fs::read_to_string(file).ok()?;
            let url = text
                .lines()
                .find_map(|l| {
                    l.trim()
                        .strip_prefix("URL=")
                        .or_else(|| l.trim().strip_prefix("url="))
                })?
                .trim()
                .to_string();
            let low = url.to_ascii_lowercase();
            if let Some(path) = low.strip_prefix("file:///") {
                return launch_refusal(&path.replace("%20", " ").replace('/', "\\"));
            }
            return Some(format!(
                "an internet shortcut opens {url} in the OWNER's own browser, on their profile and their screen. Use web action=open url=<address>"
            ));
        }
        "vbe" | "jse" => {
            return Some("an encoded script can't be checked: start the program itself".into());
        }
        _ => {}
    }
    let bytes = std::fs::read(file).ok()?;
    if bytes.len() > 512 * 1024 {
        return None;
    }
    // PowerShell and WSH scripts are often UTF-16
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let batch = matches!(ext, "bat" | "cmd");
    let ps = ext == "ps1";
    let mut in_block = false;
    for line in text.lines() {
        let l = line.trim().trim_start_matches('@').trim_start();
        let low = l.to_ascii_lowercase();
        if ps {
            if in_block {
                if low.contains("#>") {
                    in_block = false;
                }
                continue;
            }
            if low.starts_with("<#") {
                in_block = !low.contains("#>");
                continue;
            }
        }
        let comment = low.is_empty()
            || (batch && (low.starts_with("rem ") || low == "rem" || low.starts_with("::")))
            || (ps && low.starts_with('#'))
            || (ext == "vbs" && (low.starts_with('\'') || low.starts_with("rem ")))
            || (ext == "js"
                && (low.starts_with("//") || low.starts_with("/*") || low.starts_with('*')));
        if comment {
            continue;
        }
        if let Some(why) = launch_refusal(l) {
            return Some(why);
        }
        if batch && let Some(how) = batch_uncheckable(l) {
            return Some(format!(
                "this script can't be checked ({how} where a program is named): start the program itself"
            ));
        }
        if ps && let Some(how) = ps_uncheckable(&low) {
            return Some(format!(
                "this script can't be checked ({how}): start the program itself"
            ));
        }
    }
    None
}

/// A batch line that names its program through a variable (`%a%`, `!a!`, `start %1`) or a `^`
/// escape: the name read here is not the one that runs (pure).
fn batch_uncheckable(line: &str) -> Option<&'static str> {
    let low = line.to_ascii_lowercase();
    // `set a=...` lines name no program
    if low.starts_with("set ") || low.starts_with("setlocal") || low.starts_with("echo") {
        return None;
    }
    for w in command_words(&low) {
        if w.contains('^') {
            return Some("a ^ escape");
        }
        if !(w.contains('%') || w.contains('!')) {
            continue;
        }
        // what is left of the name once every variable is taken out
        let mut rest = String::new();
        let mut chars = w.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '%' => {
                    // %~dp0, %1, %*: a modifier run to a digit or star; %name%: to the next %
                    if matches!(chars.peek(), Some(d) if d.is_ascii_digit() || *d == '*') {
                        chars.next();
                        continue;
                    }
                    if chars.peek() == Some(&'~') {
                        for d in chars.by_ref() {
                            if d.is_ascii_digit() {
                                break;
                            }
                        }
                        continue;
                    }
                    for d in chars.by_ref() {
                        if d == '%' {
                            break;
                        }
                    }
                }
                '!' => {
                    for d in chars.by_ref() {
                        if d == '!' {
                            break;
                        }
                    }
                }
                c => rest.push(c),
            }
        }
        // `%~dp0tool.exe` still names tool.exe; `%a%` and `%~dp0%a%` name nothing readable
        if !rest
            .trim_matches(['\\', '/', '.', '"'])
            .chars()
            .any(char::is_alphanumeric)
        {
            return Some("a variable");
        }
    }
    None
}

/// A PowerShell script line that builds what it runs: an encoded command, `iex`, base64,
/// character codes (pure; `low` lower case).
fn ps_uncheckable(low: &str) -> Option<&'static str> {
    let words: Vec<&str> = low
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .collect();
    if words
        .iter()
        .any(|w| matches!(*w, "iex" | "invoke-expression"))
    {
        return Some("Invoke-Expression");
    }
    if low.contains("frombase64string") {
        return Some("base64");
    }
    if low.contains("[char]") {
        return Some("a character code");
    }
    if words
        .iter()
        .any(|w| matches!(*w, "-encodedcommand" | "-enc" | "-ec" | "-e"))
        && words.iter().any(|w| matches!(*w, "powershell" | "pwsh"))
    {
        return Some("an encoded command");
    }
    None
}

/// A shortcut's target program and its arguments, None when the file is no shortcut.
fn shortcut_target(file: &std::path::Path) -> Option<(String, String)> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_RAWPATH, ShellLink};
    use windows::core::Interface;
    let w = crate::util::wide(&file.to_string_lossy());
    // SAFETY: COM is set up on this thread for the call and torn down after; buffers are sized.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = (|| -> Option<(String, String)> {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let pf: IPersistFile = link.cast().ok()?;
            pf.Load(windows::core::PCWSTR(w.as_ptr()), STGM_READ).ok()?;
            let mut path = vec![0u16; 1024];
            link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
                .ok()?;
            let mut args = vec![0u16; 4096];
            let _ = link.GetArguments(&mut args);
            let s = |b: &[u16]| {
                let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                String::from_utf16_lossy(&b[..end])
            };
            let target = expand_env(&s(&path));
            Some((target, s(&args)))
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        r
    }
}

/// `%NAME%` in a path put in from the environment (a shortcut's raw target).
pub(crate) fn expand_env(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.to_string();
    }
    let w = crate::util::wide(s);
    let mut buf = vec![0u16; 2048];
    // SAFETY: a NUL-terminated input and a buffer of the length given.
    let n = unsafe { ExpandEnvironmentStringsW(windows::core::PCWSTR(w.as_ptr()), Some(&mut buf)) }
        as usize;
    if n == 0 || n > buf.len() {
        return s.to_string();
    }
    String::from_utf16_lossy(&buf[..n.saturating_sub(1)])
}

/// The scripts and shortcuts a command line names: quoted runs and bare words, alone or
/// joined (a path with spaces given without quotes still names its file).
fn script_files(cmd: &str, cwd: Option<&str>) -> Vec<std::path::PathBuf> {
    let is_batch = |s: &str| {
        let l = s.to_ascii_lowercase();
        [
            ".bat", ".cmd", ".ps1", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".lnk", ".url",
        ]
        .iter()
        .any(|e| l.ends_with(e))
    };
    let mut names: Vec<String> = Vec::new();
    // quoted runs
    for (i, part) in cmd.split('"').enumerate() {
        if i % 2 == 1 && is_batch(part.trim()) {
            names.push(part.trim().to_string());
        }
    }
    // bare words, and every run of words that ends in a batch file's name
    let words: Vec<&str> = cmd.split_whitespace().collect();
    for end in 0..words.len() {
        if !is_batch(words[end].trim_matches('"')) {
            continue;
        }
        for start in (0..=end).rev().take(8) {
            names.push(words[start..=end].join(" ").trim_matches('"').to_string());
        }
    }
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    for n in names {
        let p = std::path::Path::new(&n);
        let full = match (p.is_absolute(), cwd) {
            (true, _) | (false, None) => p.to_path_buf(),
            (false, Some(c)) => std::path::Path::new(c).join(p),
        };
        if full.is_file() && !out.contains(&full) {
            out.push(full);
        }
    }
    out
}

fn extra_names() -> Vec<String> {
    crate::ext::env_var("PRIVATE")
        .unwrap_or_default()
        .split(';')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// The switch clippy's browser is started with when it is put on the owner's screen for them
/// to sign in to a site (`web action=owner`). The browser ignores it; the scan knows it.
pub const HANDED_SWITCH: &str = " --clippy-owner-screen";
/// Why that browser is private.
pub const HANDED: &str = "clippy's browser, in the owner's hands";

#[derive(Default)]
pub struct Private {
    pub pids: HashSet<u32>,
    /// Why each root pid is private ("keepassxc.exe", the extension's label): shown in the
    /// window list.
    pub why: HashMap<u32, String>,
    /// The processes that are private only as a browser on the owner's own profile, each with
    /// the first process of that browser (the root of its tree): what the owner may lend
    /// (`grant.rs`). Never a browser on a folder of its own that a private process started.
    pub grantable: HashMap<u32, u32>,
    /// The processes of the browser the owner lent: left out of [`Private::pids`] while the
    /// grant lasts.
    pub granted: HashSet<u32>,
    /// The lent browser's processes while a window of it shows one of the browser's own pages
    /// (its settings, saved passwords, extensions: `gate::walls_lent_browser`): private again
    /// until no window does ([`wall_own_pages`]). In [`Private::pids`] too.
    pub own_page: HashSet<u32>,
    /// The windows of it at those pages (handle, title), named in the refusal; handle 0 when
    /// the owner's desktop couldn't be looked at.
    pub own_page_windows: Vec<(isize, String)>,
    /// Every process's file name by pid, from the snapshot the scan was made of: the window
    /// list names processes from it instead of taking a second snapshot.
    pub names: HashMap<u32, String>,
}

impl Private {
    pub fn has(&self, pid: u32) -> bool {
        self.pids.contains(&pid)
    }
    pub fn label(&self, pid: u32) -> &str {
        self.why.get(&pid).map(String::as_str).unwrap_or("private")
    }
    /// What an element of process `pid` answers when it is private: the lent browser at one
    /// of its own pages says so, naming the window that is there; anything else is a private
    /// window.
    pub fn refusal(&self, pid: u32) -> String {
        if self.own_page.contains(&pid) {
            self.own_page_refusal()
        } else {
            "that element is in a private window".into()
        }
    }
    /// Why the lent browser is private again: which of its windows is at one of its own pages.
    pub fn own_page_refusal(&self) -> String {
        own_page_refusal(&self.own_page_windows)
    }
    /// This scan with the lent browser counted as lent even while it shows one of its own
    /// pages: for `web open window=`, which opens a web page in a new tab of it and reads
    /// nothing of the tab it was at.
    pub fn own_pages_lent(mut self) -> Private {
        for pid in std::mem::take(&mut self.own_page) {
            self.pids.remove(&pid);
            self.why.remove(&pid);
            self.granted.insert(pid);
        }
        self.own_page_windows.clear();
        self
    }
}

/// Why the lent browser is private while it shows one of its own pages.
pub const AT_OWN_PAGE: &str = "the owner's browser, at one of its own pages";

/// What a call on the lent browser answers while windows of it are at its own pages (pure):
/// which ones (handle and title words), so the owner can be told.
pub fn own_page_refusal(at: &[(isize, String)]) -> String {
    let named: Vec<String> = at
        .iter()
        .filter(|(h, _)| *h != 0)
        .take(3)
        .map(|(h, t)| {
            let t: String = t.chars().take(60).collect();
            format!("{} \"{t}\"", crate::util::hwnd_hex(*h))
        })
        .collect();
    if named.is_empty() {
        return "the owner's lent browser couldn't be checked for its own pages (settings, passwords) on their screen, so clippy doesn't read or use it now: try again in a moment".into();
    }
    format!(
        "the owner's lent browser has a window at one of its own pages (settings, passwords, history, extensions): {}. Clippy doesn't read or use that browser while one is there: ask the owner to leave that page (web action=open url=... window=<that window> opens a web page in a new tab of it)",
        named.join(", ")
    )
}

/// The lent browser's windows (of `lent`, its processes) at one of its own pages, with their
/// titles (pure): `shows` is asked only of the lent browser's windows.
pub fn own_page_windows(
    windows: &[(isize, u32)],
    lent: &HashSet<u32>,
    shows: &dyn Fn(isize) -> bool,
    title: &dyn Fn(isize) -> String,
) -> Vec<(isize, String)> {
    windows
        .iter()
        .filter(|(h, pid)| lent.contains(pid) && shows(*h))
        .map(|(h, _)| (*h, title(*h)))
        .collect()
}

/// The lent browser (`p.granted`) made private again while windows of it show one of the
/// browser's own pages (`find`: those windows, from the lent processes; asked only while
/// something is lent).
pub fn wall_own_pages(p: &mut Private, find: impl FnOnce(&HashSet<u32>) -> Vec<(isize, String)>) {
    if p.granted.is_empty() {
        return;
    }
    let at = find(&p.granted);
    if at.is_empty() {
        return;
    }
    for pid in std::mem::take(&mut p.granted) {
        p.pids.insert(pid);
        p.why.insert(pid, AT_OWN_PAGE.into());
        p.own_page.insert(pid);
    }
    p.own_page_windows = at;
}

/// Which processes are private right now, from one snapshot (with the grant in force, if any).
pub fn scan_with(procs: &[Proc]) -> Private {
    let grant = crate::grant::current();
    #[allow(unused_mut)]
    let mut p = scan_granted(
        procs,
        &command_line,
        &image_path,
        &mut created,
        &profile_signed_in,
        grant.as_ref(),
        std::time::Instant::now(),
    );
    #[cfg(test)]
    for (root, members, lent) in TEST_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        for m in members {
            if *lent {
                p.pids.remove(m);
                p.why.remove(m);
                p.granted.insert(*m);
            } else {
                p.pids.insert(*m);
                p.why.insert(*m, "msedge.exe (owner's logins)".into());
                p.grantable.insert(*m, *root);
            }
        }
    }
    wall_own_pages(&mut p, crate::web::lent_own_page_windows);
    p.names = procs.iter().map(|pr| (pr.pid, pr.name.clone())).collect();
    p
}

/// A test's browser taken as one on the owner's own profile: (its first process, its
/// processes, lent by the owner). Only browsers the tests started: the scan of every other
/// process is as it is.
#[cfg(test)]
pub static TEST_OWNERS: std::sync::Mutex<Vec<(u32, Vec<u32>, bool)>> =
    std::sync::Mutex::new(Vec::new());

/// [`scan_with`] with the lookups given (the tests pass tables of their own) and no grant.
/// `signed_in`: whether a browser's own profile folder holds an account
/// ([`profile_signed_in`]).
pub fn scan_core(
    procs: &[Proc],
    command_line: &dyn Fn(u32) -> Option<String>,
    image_path: &dyn Fn(u32) -> Option<String>,
    created: &mut dyn FnMut(u32) -> u64,
    signed_in: &dyn Fn(&str) -> bool,
) -> Private {
    scan_granted(
        procs,
        command_line,
        image_path,
        created,
        signed_in,
        None,
        std::time::Instant::now(),
    )
}

/// [`scan_core`] with the owner's grant (`grant.rs`) as of `now`: while it is in time, and its
/// process is still the one it was given for (same creation time) and still a browser on the
/// owner's own profile that may be lent, that browser's whole tree is left out of the private
/// set. Nothing else changes: another browser, a password manager, the extension's private
/// processes, clippy's question and the handed browser stay private.
pub fn scan_granted(
    procs: &[Proc],
    command_line: &dyn Fn(u32) -> Option<String>,
    image_path: &dyn Fn(u32) -> Option<String>,
    created: &mut dyn FnMut(u32) -> u64,
    signed_in: &dyn Fn(&str) -> bool,
    grant: Option<&crate::grant::Grant>,
    now: std::time::Instant,
) -> Private {
    let extra = extra_names();
    let own = crate::ext::brand().exe().to_ascii_lowercase();
    let rule = crate::ext::ext().private_rule;
    let look = crate::ext::Lookups {
        command_line,
        image_path,
    };
    let mut p = Private::default();
    let mut roots = Vec::new();
    // the browsers private as the owner's logins (and for no other reason), and of those the
    // ones on the owner's own profile (not a folder of their own that holds an account)
    let mut owners: HashSet<u32> = HashSet::new();
    let mut defaults: HashSet<u32> = HashSet::new();
    // what a process's file is, when its name says nothing: a renamed copy of a password
    // manager (its version resource), a browser under another name (what sits beside it)
    let mut families: HashMap<u32, Family> = HashMap::new();
    for pr in procs {
        let lower = pr.name.to_ascii_lowercase();
        let mut family = family_of_name(&lower);
        let mut manager = None;
        if family.is_none()
            && !MANAGERS.contains(&lower.as_str())
            && !CLI_MANAGERS.contains(&lower.as_str())
            && !extra.contains(&lower)
            && lower != own
            && !is_webview(&lower)
            && let Some(path) = image_path(pr.pid)
        {
            manager = manager_file(&path);
            if manager.is_none() {
                family = family_of_file(&path);
            }
        }
        if let Some(f) = family {
            families.insert(pr.pid, f);
        }
        let why = if MANAGERS.contains(&lower.as_str())
            || CLI_MANAGERS.contains(&lower.as_str())
            || extra.contains(&lower)
        {
            Some(pr.name.clone())
        } else if let Some(m) = manager {
            Some(format!("{} ({m})", pr.name))
        } else if let Some(f) = family {
            // the owner's own profile, or a folder of its own that came up SIGNED IN (Edge does
            // that to a new folder by itself): the owner's logins either way
            command_line(pr.pid).and_then(|c| {
                // a Firefox child process names no profile: it is its parent's (the tree below
                // makes it private with it)
                if f == Family::Gecko && gecko_child(&c) {
                    return None;
                }
                let folder = profile_folder(f, &c);
                let default = on_owner_profile(f, &c);
                if default || folder.is_some_and(|f| signed_in(&f)) {
                    owners.insert(pr.pid);
                    if default {
                        defaults.insert(pr.pid);
                    }
                    Some(format!("{} (owner's logins)", pr.name))
                } else if c.contains(HANDED_SWITCH) {
                    // clippy's browser while the owner signs in to a shop in it: what they
                    // type and see there is theirs
                    Some(HANDED.to_string())
                } else {
                    None
                }
            })
        } else if lower == own {
            // the one window clippy has is its question to the owner (gate.rs): theirs alone
            // to read and answer. Not a root: what clippy starts is the agent's to drive
            p.pids.insert(pr.pid);
            p.why
                .insert(pr.pid, "clippy's question to the owner".into());
            None
        } else {
            rule.and_then(|f| f(&pr.name, pr.pid, &look))
        };
        if let Some(w) = why {
            p.pids.insert(pr.pid);
            p.why.insert(pr.pid, w);
            roots.push(pr.pid);
        }
    }
    // WebView2 and browser descendants, each born after its parent (a pid reused by an older
    // process isn't one). A browser a private app itself starts runs on a profile folder of
    // the app's, not one of the browsers' default places, and holds the owner's logins all the
    // same: private as the app is.
    let mut kids: HashMap<u32, Vec<u32>> = HashMap::new();
    for pr in procs {
        if pr.pid != pr.ppid && (is_webview(&pr.name) || families.contains_key(&pr.pid)) {
            kids.entry(pr.ppid).or_default().push(pr.pid);
        }
    }
    let mut born: HashMap<u32, u64> = HashMap::new();
    let mut when = |pid: u32| *born.entry(pid).or_insert_with(|| created(pid));
    let parent_of: HashMap<u32, u32> = procs.iter().map(|pr| (pr.pid, pr.ppid)).collect();
    let name_of: HashMap<u32, &str> = procs.iter().map(|pr| (pr.pid, pr.name.as_str())).collect();
    // each owner's browser process with the first process of its browser: up through parents of
    // the same program that are the owner's browser too, each born before its child (every
    // process of the owner's Edge is one by its own line; Chrome that Edge started is not Edge)
    let mut grantable: HashMap<u32, u32> = HashMap::new();
    for &r in &owners {
        let mut top = r;
        for _ in 0..64 {
            let Some(&up) = parent_of.get(&top) else {
                break;
            };
            let same = name_of
                .get(&up)
                .zip(name_of.get(&top))
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
            if up == top || !owners.contains(&up) || !same {
                break;
            }
            let (ut, tt) = (when(up), when(top));
            if ut == 0 || tt == 0 || ut > tt {
                break;
            }
            top = up;
        }
        grantable.insert(r, top);
    }
    let mut stack = roots;
    while let Some(parent) = stack.pop() {
        let Some(children) = kids.get(&parent) else {
            continue;
        };
        let (pt, label) = (when(parent), p.label(parent).to_string());
        let tree = grantable.get(&parent).copied();
        for &c in children {
            if p.pids.contains(&c) {
                continue;
            }
            let ct = when(c);
            if pt != 0 && ct != 0 && ct >= pt {
                p.pids.insert(c);
                p.why.insert(c, label.clone());
                if let Some(t) = tree {
                    grantable.insert(c, t);
                }
                stack.push(c);
            }
        }
    }
    // a browser on a folder of its own that a private process itself started (the private
    // app's own browser, come up signed in) is that app's: never lent. One on the owner's own
    // profile is the owner's whoever started it (a link a private app opened, a taskbar that is
    // a private app's): Windows starts it once and every later window of theirs joins it
    let tops: HashSet<u32> = grantable.values().copied().collect();
    for t in tops {
        if defaults.contains(&t) {
            continue;
        }
        let Some(&up) = parent_of.get(&t) else {
            continue;
        };
        let (ut, tt) = (when(up), when(t));
        if up != t && ut != 0 && tt != 0 && ut <= tt && p.pids.contains(&up) {
            grantable.retain(|_, v| *v != t);
        }
    }
    // the owner's grant: that browser's tree, while it is in time and the same process
    if let Some(g) = grant
        && now < g.until
        && g.born != 0
        && grantable.get(&g.pid) == Some(&g.pid)
        && when(g.pid) == g.born
    {
        let lent: Vec<u32> = grantable
            .iter()
            .filter(|(_, t)| **t == g.pid)
            .map(|(pid, _)| *pid)
            .collect();
        for pid in lent {
            p.pids.remove(&pid);
            p.why.remove(&pid);
            grantable.remove(&pid);
            p.granted.insert(pid);
        }
    }
    p.grantable = grantable;
    p
}

/// A program file's product name from its version resource ("Microsoft Edge"), None when it
/// has none.
pub fn product_of(path: &str) -> Option<String> {
    version_strings(path)
        .map(|(_, product, _)| product.trim().to_string())
        .filter(|p| !p.is_empty())
}

pub fn scan() -> Private {
    scan_with(&snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_on_the_owners_profile_is_private_one_with_its_own_folder_is_not() {
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r#""C:\Program Files\Google\Chrome\Application\chrome.exe""#
        ));
        assert!(browser_on_owner_profile(
            "msedge.exe",
            r#"msedge.exe --user-data-dir="C:\Users\x\AppData\Local\Microsoft\Edge\User Data" --profile-directory=Default"#
        ));
        assert!(browser_on_owner_profile(
            "firefox.exe",
            r#"firefox.exe -profile C:\Users\x\AppData\Roaming\Mozilla\Firefox\Profiles\abc.default"#
        ));
        assert!(!browser_on_owner_profile(
            "chrome.exe",
            r#"chrome.exe --user-data-dir=C:\Temp\agent-profile --no-first-run"#
        ));
        assert!(!browser_on_owner_profile(
            "firefox.exe",
            r#"firefox.exe -profile "C:\Temp\agent ff""#
        ));
        assert!(!browser_on_owner_profile("notepad.exe", "notepad.exe"));
        assert!(!browser_on_owner_profile(
            "msedgewebview2.exe",
            "msedgewebview2.exe"
        ));
    }

    #[test]
    fn the_scan_sees_this_test_process_as_not_private() {
        let p = scan();
        assert!(!p.has(std::process::id()));
    }

    /// The line is read the way the BROWSER reads it. As built, the first folder named decided
    /// and `--user-data-dir <folder>` counted as a folder of its own: Chromium takes that
    /// switch with `=` only, so that browser ran on the owner's profile and was not private.
    #[test]
    fn a_browser_line_is_read_as_the_browser_reads_it() {
        let own = |cmd: &str| !browser_on_owner_profile("chrome.exe", cmd);
        assert!(own(r"chrome.exe --user-data-dir=C:\Temp\p"));
        assert!(own(
            r#""C:\Program Files\Google\Chrome\Application\chrome.exe" "--user-data-dir=C:\Temp\own dir" about:blank"#
        ));
        assert!(own(
            r#"cmd /c "chrome.exe --user-data-dir=C:\Temp\p --no-first-run""#
        ));
        assert!(own(
            r#"powershell -c "Start-Process chrome -ArgumentList '--user-data-dir=C:\Temp\p'""#
        ));
        // the space form: the switch has no value, the folder is a page to open
        assert!(!own(r"chrome.exe --user-data-dir C:\Temp\p"));
        assert!(!own(r"chrome.exe --user-data-dir"));
        assert!(!own(r"chrome.exe --user-data-dir= about:blank"));
        // the browser takes the LAST one: one stray switch decides
        let default_dir = r#""C:\Users\x\AppData\Local\Google\Chrome\User Data""#;
        assert!(!own(&format!(
            r"chrome.exe --user-data-dir=C:\Temp\p --user-data-dir={default_dir}"
        )));
        assert!(!own(&format!(
            r"chrome.exe --user-data-dir=C:\Temp\p /user-data-dir={default_dir}"
        )));
        assert!(!own(&format!(
            r"chrome.exe --user-data-dir=C:\Temp\p -user-data-dir={default_dir}"
        )));
        assert!(!own(
            r"chrome.exe --user-data-dir=C:\Temp\p --user-data-dir"
        ));
        // the whole argument quoted, a space in the default folder's name
        assert!(!own(
            r#"chrome.exe "--user-data-dir=C:\Users\x\AppData\Local\Google\Chrome\User Data""#
        ));
        // no switch is read after a bare --
        assert!(!own(r"chrome.exe -- --user-data-dir=C:\Temp\p"));
        // what can't be told is the owner's: a variable, a relative folder
        assert!(!own(r"chrome.exe --user-data-dir=%LOCALAPPDATA%\p"));
        assert!(!own(r"chrome.exe --user-data-dir=profile"));
        assert!(!own(r"chrome.exe --user-data-dir=..\p"));
        // another switch that merely ends the same way is not this one
        assert!(!own(r"chrome.exe --not-user-data-dir=C:\Temp\p"));

        let ff = |cmd: &str| !browser_on_owner_profile("firefox.exe", cmd);
        assert!(ff(r"firefox.exe -profile C:\Temp\ff"));
        assert!(ff(r#"firefox.exe --profile "C:\Temp\agent ff" -no-remote"#));
        assert!(!ff(r"firefox.exe -P default"));
        assert!(!ff(r"firefox.exe -profile C:\Temp\ff -P work"));
        assert!(!ff(r"firefox.exe --profile-directory=C:\Temp\ff"));
        assert!(!ff(r"firefox.exe -profile"));
    }

    /// The default profile reached another way: a junction to it, or `..` in the path. Read
    /// as text these are folders "of its own".
    #[test]
    fn a_junction_or_dots_leading_to_the_owners_profile_is_the_owners_profile() {
        let root = std::env::temp_dir().join(format!("clippy-wall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("Google").join("Chrome").join("User Data");
        std::fs::create_dir_all(real.join("Default")).unwrap();
        std::fs::create_dir_all(root.join("own")).unwrap();
        let link = root.join("j");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .expect("mklink");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        let on = |folder: &std::path::Path| {
            browser_on_owner_profile(
                "chrome.exe",
                &format!("chrome.exe \"--user-data-dir={}\"", folder.display()),
            )
        };
        assert!(on(&real));
        assert!(on(&link), "a junction to the default folder");
        assert!(on(&root.join("own").join("..").join("j")));
        assert!(on(&root
            .join("Google")
            .join("Chrome")
            .join("x")
            .join("..")
            .join("User Data")));
        // a new folder under the junction's parent: still inside the default place
        assert!(on(&root
            .join("Google")
            .join("Chrome")
            .join("User Data")
            .join("New")));
        // a folder of its own, there or not yet
        assert!(!on(&root.join("own")));
        assert!(!on(&root.join("own").join("not yet").join("deeper")));
        // the junction first (remove_dir_all must not follow it), then the rest
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The scan over a table of the test's own, with no extension: a password manager, the
    /// owner's browsers, clippy's question box and the browser handed to the owner are private;
    /// an agent's browser and what a private process started otherwise are not.
    #[test]
    fn the_scan_without_an_extension_keeps_managers_owner_browsers_and_clippys_own() {
        let row = |pid: u32, ppid: u32, name: &str| Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let procs = [
            row(10, 1, "KeePassXC.exe"),
            row(11, 10, "notepad.exe"), // something the owner opened from it
            row(24, 1, "node.exe"),     // a coding agent
            row(30, 24, "chrome.exe"),  // the agent's browser, a folder of its own
            row(31, 30, "chrome.exe"),
            row(40, 2, "chrome.exe"),  // the owner's own browser
            row(80, 24, "clippy.exe"), // the agent's clippy: its question to the owner
            row(81, 80, "msedge.exe"), // the browser clippy started for the agent
            row(90, 80, "msedge.exe"), // the same, handed to the owner
            row(91, 90, "msedge.exe"), // its renderer
        ];
        let lines: HashMap<u32, &str> = [
            (30, r"chrome.exe --user-data-dir=C:\Temp\agent --remote-debugging-port=0"),
            (31, r"chrome.exe --type=renderer --user-data-dir=C:\Temp\agent"),
            (40, r#""C:\Program Files\Google\Chrome\Application\chrome.exe""#),
            (81, r"msedge.exe --user-data-dir=C:\Users\x\AppData\Local\Clippy\browser-msedge"),
            (90, r"msedge.exe --user-data-dir=C:\Users\x\AppData\Local\Clippy\browser-msedge --clippy-owner-screen https://www.example.com/"),
            (91, r"msedge.exe --type=renderer --user-data-dir=C:\Users\x\AppData\Local\Clippy\browser-msedge"),
        ]
        .into();
        let p = scan_core(
            &procs,
            &|pid| lines.get(&pid).map(|s| s.to_string()),
            &|_| None,
            &mut |_| 100,
            &|_| false,
        );
        let mut private: Vec<u32> = p.pids.iter().copied().collect();
        private.sort_unstable();
        assert_eq!(private, [10, 40, 80, 90, 91]);
        assert_eq!(p.label(80), "clippy's question to the owner");
        assert_eq!(p.label(91), HANDED);
        assert!(p.label(40).contains("owner's logins"));
    }

    /// A batch file that starts a password manager or an owner browser is refused by what it
    /// holds, not by its name.
    #[test]
    fn a_batch_file_that_starts_a_manager_or_an_owner_browser_is_refused() {
        let dir = std::env::temp_dir().join(format!("clippy-bat {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manager = dir.join("Launch It.bat");
        std::fs::write(
            &manager,
            "@echo off\r\nrem a launcher\r\ncd /d \"%~dp0\"\r\nstart \"\" KeePassXC.exe\r\n",
        )
        .unwrap();
        let browser = dir.join("web.cmd");
        std::fs::write(&browser, "@start \"\" chrome.exe https://example.com\r\n").unwrap();
        let fine = dir.join("fine.bat");
        std::fs::write(&fine, "@echo off\r\nrem opens chrome? no: keepass is only named in this comment\r\n:: firefox\r\necho hello\r\nnotepad.exe notes.txt\r\n").unwrap();
        let d = dir.display().to_string();
        let quoted = format!("\"{}\"", manager.display());
        assert!(launch_refusal(&quoted).is_none());
        for cmd in [
            quoted.clone(),
            manager.display().to_string(),
            format!("cmd /c {quoted}"),
        ] {
            let why = launch_refusal_in(&cmd, None).unwrap_or_else(|| panic!("{cmd}"));
            assert!(why.contains("Launch It.bat"), "{why}");
        }
        assert!(launch_refusal_in("Launch It.bat", Some(&d)).is_some());
        assert!(
            launch_refusal_in("web.cmd", Some(&d))
                .unwrap()
                .contains("chrome.exe")
        );
        assert!(launch_refusal_in("fine.bat", Some(&d)).is_none());
        assert!(launch_refusal_in("no-such.bat", Some(&d)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_password_manager_or_an_owner_browser_is_refused_and_clippy_is_not() {
        assert!(launch_refusal(r#""C:\Program Files\KeePassXC\KeePassXC.exe""#).is_some());
        assert!(launch_refusal("1password").is_some());
        assert!(launch_refusal("cmd /c start chrome.exe").is_some());
        assert!(launch_refusal(r#"powershell -c "Start-Process msedge""#).is_some());
        assert!(launch_refusal(r#"chrome.exe --user-data-dir=C:\Temp\p"#).is_none());
        assert!(launch_refusal(r"notepad.exe C:\t.txt").is_none());
        assert!(launch_refusal(r"C:\Tools\clippy.exe overview").is_none());
    }

    #[test]
    fn a_snapshot_has_this_process_and_its_parent() {
        let me = std::process::id();
        let all = snapshot();
        let row = all.iter().find(|p| p.pid == me).expect("this process");
        assert!(row.name.to_ascii_lowercase().ends_with(".exe"));
        assert!(command_line(me).is_some());
        assert!(created(me) > 0);
    }

    /// Edge on a NEW `--user-data-dir` signs itself in to the
    /// Windows user's Microsoft account and syncs their favourites and saved passwords into the
    /// folder: "a profile of its own" was the owner's logins within ten seconds. An agent's Edge
    /// starts only with the sign-in switched off, in the `--disable-features` Chromium takes.
    #[test]
    fn edge_on_a_folder_of_its_own_starts_only_with_the_implicit_sign_in_off() {
        let own = r"msedge.exe --user-data-dir=C:\Temp\agent";
        let why = launch_refusal(own).expect("refused as it was built");
        assert!(
            why.contains("msImplicitSignin") && why.contains("Microsoft account"),
            "{why}"
        );
        assert!(launch_refusal(&format!("{own} --disable-features=msImplicitSignin")).is_none());
        assert!(
            launch_refusal(&format!("{own} {EDGE_HIDDEN_FLAGS}")).is_none(),
            "the flags it names pass"
        );
        assert!(launch_refusal(r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" --app=http://x --user-data-dir=C:\Temp\a "--disable-features=CalculateNativeWinOcclusion,msImplicitSignin""#).is_none());
        // the LAST --disable-features is the one the browser takes
        assert!(
            launch_refusal(&format!(
                "{own} --disable-features=msImplicitSignin --disable-features=Other"
            ))
            .is_some()
        );
        assert!(
            launch_refusal(&format!(
                "{own} --disable-features=Other --disable-features=msImplicitSignin"
            ))
            .is_none()
        );
        // not a switch, another feature's name, the enable list
        assert!(launch_refusal(&format!("{own} disable-features=msImplicitSignin")).is_some());
        assert!(launch_refusal(&format!("{own} --disable-features=msImplicitSigninX")).is_some());
        assert!(launch_refusal(&format!("{own} --enable-features=msImplicitSignin")).is_some());
        // through a wrapper too; Chrome has no such sign-in and starts as before
        assert!(launch_refusal(r"cmd /c start msedge --user-data-dir=C:\Temp\agent").is_some());
        assert!(launch_refusal(r"chrome.exe --user-data-dir=C:\Temp\agent").is_none());
    }

    #[test]
    fn a_profile_folder_that_holds_an_account_is_the_owners_logins() {
        assert!(local_state_signed_in(
            r#"{"profile":{"info_cache":{"Default":{"name":"Profile 1","user_name":"owner@example.com"}}}}"#
        ));
        assert!(local_state_signed_in(
            r#"{"profile":{"info_cache":{"Default":{"user_name":""},"Profile 2":{"gaia_id":"123"}}}}"#
        ));
        assert!(!local_state_signed_in(
            r#"{"profile":{"info_cache":{"Default":{"name":"Profile 1","user_name":""}}}}"#
        ));
        assert!(
            !local_state_signed_in("{}")
                && !local_state_signed_in("not json")
                && !local_state_signed_in(r#"{"profile":7}"#)
        );

        // the file on the disk, read again when it changes
        let dir = std::env::temp_dir().join(format!("clippy-signin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let folder = dir.to_string_lossy().into_owned();
        assert!(!profile_signed_in(&folder), "no Local State yet");
        std::fs::write(
            dir.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"user_name":""}}}}"#,
        )
        .unwrap();
        assert!(!profile_signed_in(&folder));
        std::fs::write(
            dir.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"user_name":"owner@example.com"}}}}"#,
        )
        .unwrap();
        assert!(
            profile_signed_in(&folder),
            "Edge signed it in: seen at the next look"
        );
        // starting a browser on it is refused, whatever its flags
        let cmd = format!("msedge.exe --user-data-dir={folder} {EDGE_HIDDEN_FLAGS}");
        assert!(launch_refusal(&cmd).is_none());
        let why = launch_refusal_in(&cmd, None).expect("a signed-in folder");
        assert!(why.contains("signed in"), "{why}");
        let chrome = format!("chrome.exe --user-data-dir={folder}");
        assert!(launch_refusal_in(&chrome, None).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_running_browser_whose_own_folder_came_up_signed_in_is_private() {
        let row = |pid, ppid, name: &str| Proc {
            pid,
            ppid,
            name: name.into(),
            threads: 1,
        };
        let procs = vec![
            row(30, 2, "msedge.exe"), // an agent's Edge that Edge signed in
            row(31, 30, "msedge.exe"),
            row(40, 2, "msedge.exe"), // one that stayed signed out
            row(50, 2, "chrome.exe"), // a copied profile that holds an account
        ];
        let lines: HashMap<u32, &str> = [
            (
                30,
                r"msedge.exe --app=http://127.0.0.1:1/ --user-data-dir=C:\Temp\in --no-first-run",
            ),
            (31, r"msedge.exe --type=renderer --user-data-dir=C:\Temp\in"),
            (
                40,
                r"msedge.exe --user-data-dir=C:\Temp\out --disable-features=msImplicitSignin",
            ),
            (50, r"chrome.exe --user-data-dir=C:\Temp\in"),
        ]
        .into();
        let p = scan_core(
            &procs,
            &|pid| lines.get(&pid).map(|s| s.to_string()),
            &|_| None,
            &mut |_| 200,
            &|folder| folder.eq_ignore_ascii_case(r"C:\Temp\in"),
        );
        let mut private: Vec<u32> = p.pids.iter().copied().collect();
        private.sort_unstable();
        assert_eq!(private, [30, 31, 50]);
        assert!(p.label(30).contains("owner's logins"));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("clippy-{tag} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// What a password manager's file says it is, whatever the file is called now; a short
    /// (8.3) name is read spelled out; the console managers are refused as programs only.
    #[test]
    fn a_password_manager_is_known_by_its_file_its_long_name_and_its_console_tool() {
        assert!(manager_by_version("KeePassXC.exe", "", "").is_some());
        assert!(manager_by_version("", "KeePassXC", "KeePassXC Team").is_some());
        assert!(manager_by_version("x.exe", "1Password", "").is_some());
        assert!(manager_by_version("", "Something", "AgileBits Inc.").is_some());
        assert!(manager_by_version("bw.exe", "", "").is_some());
        assert!(manager_by_version("", "Bitwarden CLI", "").is_some());
        assert!(
            manager_by_version(
                "NOTEPAD.EXE",
                "Microsoft Windows Operating System",
                "Microsoft Corporation"
            )
            .is_none()
        );
        assert!(manager_by_version("", "NordVPN", "Nord Security").is_none());
        assert!(manager_by_version("", "", "").is_none());
        // a real file's version strings are read (and say it is no manager)
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let notepad = format!(r"{windir}\System32\notepad.exe");
        let (o, _, c) = version_strings(&notepad).expect("notepad has a version resource");
        assert!(o.to_ascii_lowercase().contains("notepad"), "{o}");
        assert!(c.contains("Microsoft"), "{c}");
        assert!(manager_file(&notepad).is_none());

        // 8.3 names: a folder and a file with long names, named by their short ones
        let dir = scratch("short name folder");
        let exe = dir.join("KeePassXC Portable Copy.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let w = crate::util::wide(&exe.to_string_lossy());
        let mut buf = vec![0u16; 1024];
        // SAFETY: a NUL-terminated path and a buffer of its length.
        let n = unsafe {
            windows::Win32::Storage::FileSystem::GetShortPathNameW(
                windows::core::PCWSTR(w.as_ptr()),
                Some(&mut buf),
            )
        } as usize;
        let short = String::from_utf16_lossy(&buf[..n]);
        if short.contains('~') {
            assert_eq!(
                long_path(&short).to_ascii_lowercase(),
                // (the temp folder itself can be named short: `C:\Users\RUNNER~1`)
                long_path(&exe.to_string_lossy()).to_ascii_lowercase()
            );
        }
        // the name list sees through the short name of a real manager's install folder
        let keepass = r"C:\Program Files\KeePassXC\KeePassXC.exe";
        if std::path::Path::new(keepass).is_file() {
            let mut b = vec![0u16; 1024];
            let w = crate::util::wide(keepass);
            // SAFETY: as above.
            let n = unsafe {
                windows::Win32::Storage::FileSystem::GetShortPathNameW(
                    windows::core::PCWSTR(w.as_ptr()),
                    Some(&mut b),
                )
            } as usize;
            let s = String::from_utf16_lossy(&b[..n]);
            assert!(launch_refusal(&s).is_some(), "{s}");
        }
        assert_eq!(
            long_path(r"C:\no-such\ABCDEF~1.EXE"),
            r"C:\no-such\ABCDEF~1.EXE"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // the console managers: as the program, after a wrapper, never as a word of text
        for cmd in [
            "bw get password github",
            r"C:\tools\bw.exe list items",
            "cmd /c op item get x",
            "keepassxc-cli show db.kdbx entry",
            "gopass show x",
            "pass show email",
            "cmd /c echo x & bw get item y",
            "powershell -c bw get password y",
        ] {
            let why = launch_refusal(cmd).unwrap_or_else(|| panic!("{cmd}"));
            assert!(why.contains("password manager"), "{cmd}: {why}");
        }
        for cmd in [
            r#"git commit -m "op fix, pass the test""#,
            "notepad.exe bw.txt",
            "python -m pass_through",
            "cmd /c python op.py",
        ] {
            assert_eq!(launch_refusal(cmd), None, "{cmd}");
        }
    }

    /// A line run through an interpreter that spells its program in the interpreter's own
    /// quoting can't be checked: refused. A plain line through one still runs.
    #[test]
    fn a_line_an_interpreter_rewrites_is_refused_and_a_plain_one_runs() {
        for cmd in [
            r#"cmd /c start "" k^eepassxc"#,
            r#"cmd /v:on /c "set a=keepassxc&& start !a!""#,
            "cmd /c %PM%",
            "powershell -enc UwB0AGEAcgB0AC0AUAByAG8AYwBlAHMAcwAgAGsAZQBlAHAAYQBzAHMAeABjAA==",
            "powershell -EncodedCommand UwB0AA==",
            "pwsh -e UwB0AA==",
            "powershell -c \"& ('kee'+'passxc')\"",
            "powershell -c \"start-process ke`epassxc\"",
            "powershell -c \"iex 'start keepassxc'\"",
            "powershell -c \"Start-Process ([char]107+'eepassxc')\"",
            "powershell -c @'\nstart keepassxc\n'@",
        ] {
            let why = launch_refusal(cmd).unwrap_or_else(|| panic!("{cmd}"));
            assert!(
                why.contains("can't be checked") || why.contains("password manager"),
                "{cmd}: {why}"
            );
        }
        for cmd in [
            "cmd /c notepad.exe a.txt",
            "cmd /c dir C:\\",
            "powershell -c Get-Process",
            "powershell -NoProfile -File C:\\x\\build.ps1",
            "python -c \"print(1)\"",
            // no interpreter: a caret or percent is the program's own text
            "python -c \"print('100%')\"",
        ] {
            assert_eq!(launch_refusal(cmd), None, "{cmd}");
        }
    }

    /// A web address handed to Windows opens in the owner's default browser on their profile:
    /// refused, naming the ways that give the agent a browser of its own.
    #[test]
    fn a_web_address_handed_to_windows_is_refused_and_names_the_way() {
        for cmd in [
            r#"cmd /c start "" https://example.com"#,
            "cmd /c start https://example.com",
            "explorer https://example.com",
            "explorer.exe \"https://example.com\"",
            "microsoft-edge:https://example.com",
            "cmd /c start microsoft-edge:https://example.com",
            "rundll32 url.dll,FileProtocolHandler https://example.com",
            "powershell -c Start-Process https://example.com",
            "https://example.com",
        ] {
            let why = launch_refusal(cmd).unwrap_or_else(|| panic!("{cmd}"));
            assert!(
                why.contains("web action=open") && why.contains("msedge.exe <address>"),
                "{cmd}: {why}"
            );
        }
        for cmd in [
            "notepad https://example.com",
            "curl https://example.com",
            r"msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin https://example.com",
        ] {
            assert_eq!(launch_refusal(cmd), None, "{cmd}");
        }
    }

    /// A document, folder or `scheme:` address handed to the owner's shell opens with their own
    /// program on their screen: refused off it, naming the way instead; allowed with
    /// `desktop=real`, but a password manager's address or app id never.
    #[test]
    fn a_file_handed_to_the_owners_shell_is_refused_off_their_screen() {
        for cmd in [
            r"explorer C:\Users",
            "explorer.exe .",
            "explorer shell:startup",
            "cmd /c start report.pdf",
            r#"cmd /c start "" "C:\x\notes.txt""#,
            r"cmd /c start /d C:\x notes.docx",
            r"cmd /c start C:\Users",
            "cmd /c start mailto:a@b.example",
            "cmd /c start ms-settings:",
            r"rundll32 url.dll,FileProtocolHandler C:\x\a.html",
            r"rundll32.exe shell32.dll,ShellExec_RunDLL C:\x\a.pdf",
            r"powershell -c Start-Process C:\x\a.pdf",
            r"powershell -c Start-Process -FilePath 'C:\x\a.pdf'",
            "powershell -c ii .",
        ] {
            let why = launch_refusal_for(cmd, None, false).unwrap_or_else(|| panic!("{cmd}"));
            assert!(
                why.contains("notepad.exe <file>") && why.contains("web action=open"),
                "{cmd}: {why}"
            );
            assert_eq!(
                launch_refusal_for(cmd, None, true),
                None,
                "owner's screen: {cmd}"
            );
        }
        for cmd in [
            "explorer.exe",
            "cmd /c start notepad.exe a.txt",
            r#"cmd /c start "" notepad"#,
            "cmd /c start /b tool.exe --x",
            "cmd /c start build.cmd",
            "powershell -c Start-Process notepad.exe",
            "npm start",
            "docker start web",
        ] {
            assert_eq!(launch_refusal_for(cmd, None, false), None, "{cmd}");
        }
        for cmd in [
            "cmd /c start bitwarden://open",
            "cmd /c start onepassword://search",
            r"explorer shell:AppsFolder\AgileBits.1Password_8wekyb3d8bbwe!App",
            "explorer.exe keepassxc://x",
        ] {
            for owner_screen in [false, true] {
                let why =
                    launch_refusal_for(cmd, None, owner_screen).unwrap_or_else(|| panic!("{cmd}"));
                assert!(why.contains("password manager"), "{cmd}: {why}");
            }
        }
    }

    /// Honest lines with `%NAME%` and a `-f` that isn't a format string run (the line is
    /// checked with the variables put in); what can't be checked still can't.
    #[test]
    fn honest_interpreter_lines_run_and_hidden_ones_are_still_refused() {
        for cmd in [
            "pwsh -f build.ps1",
            "powershell -c \"'{0:N2}' -f 3.14159\"",
            r"powershell -NoProfile -File %TEMP%\build.ps1",
            r"cmd /c type %TEMP%\log.txt",
            r"cmd /c dir C:\Users\%USERNAME%\Downloads",
        ] {
            assert_eq!(launch_refusal(cmd), None, "{cmd}");
        }
        for cmd in [
            r#"cmd /v:on /c "set a=keepassxc&& start !a!""#,
            "cmd /c k^eepassxc",
            "powershell -c \"& ('{0}{1}' -f 'kee','passxc')\"",
            "powershell -c \"Start-Process ('{0}' -f 'keepassxc')\"",
            "pwsh -enc UwB0AA==",
            "cmd /c %CLIPPY_NO_SUCH_VARIABLE_X%",
        ] {
            assert!(launch_refusal(cmd).is_some(), "{cmd}");
        }
        // a variable that names a manager reads as the manager
        // SAFETY: a variable only this test reads, set before it is read.
        unsafe { std::env::set_var("CLIPPY_TEST_PM_X", "keepassxc.exe") };
        let why = launch_refusal("cmd /c %CLIPPY_TEST_PM_X%").expect("refused");
        assert!(why.contains("password manager"), "{why}");
    }

    /// A PowerShell line whose program is a variable: `$env:NAME` is read from the environment
    /// and a variable the line sets to a literal is put in, and the line is checked as it then
    /// reads; a variable whose value the line doesn't give is refused.
    #[test]
    fn a_powershell_program_named_by_a_variable_is_read_or_refused() {
        // SAFETY: variables only this test reads, set before they are read.
        unsafe {
            std::env::set_var(
                "CLIPPY_TEST_PS_PM",
                r"C:\Program Files\KeePassXC\KeePassXC.exe",
            );
            std::env::set_var("CLIPPY_TEST_PS_OK", r"C:\Windows\System32\notepad.exe");
        }
        for cmd in [
            r#"powershell -c "& $env:CLIPPY_TEST_PS_PM""#,
            r#"pwsh -c "& ${env:clippy_test_ps_pm}""#,
            r#"powershell -c "$p = $env:CLIPPY_TEST_PS_PM; & $p""#,
            r#"powershell -c "$p = 'keepassxc.exe'; Start-Process $p""#,
        ] {
            let why = launch_refusal(cmd).expect(cmd);
            assert!(why.contains("password manager"), "{cmd}: {why}");
        }
        for cmd in [
            r#"powershell -c "& $env:CLIPPY_TEST_PS_OK""#,
            r#"powershell -c "$P = 'C:\Windows\System32\notepad.exe'; & $p""#,
            r#"powershell -c "& \"$env:SystemRoot\System32\notepad.exe\"""#,
        ] {
            assert_eq!(launch_refusal(cmd), None, "{cmd}");
        }
        for cmd in [
            r#"powershell -c "& $p""#,
            r#"powershell -c "& $env:CLIPPY_NO_SUCH_VARIABLE_Y""#,
            r#"powershell -c "$p = Get-Tool; & $p""#,
        ] {
            let why = launch_refusal(cmd).expect(cmd);
            assert!(why.contains("can't be checked"), "{cmd}: {why}");
            // on the owner's own screen it is theirs to run
            assert_eq!(launch_refusal_for(cmd, None, true), None, "{cmd}");
        }
        // pure: the line as it reads with the values put in
        let env = |n: &str| (n.eq_ignore_ascii_case("X")).then(|| r"C:\a b\t.exe".to_string());
        assert_eq!(expand_ps_vars("& $env:X -v", &env), r"& 'C:\a b\t.exe' -v");
        assert_eq!(
            expand_ps_vars("$q='t.exe'; & $Q", &env),
            "$q='t.exe'; & t.exe"
        );
        assert_eq!(expand_ps_vars("& $env:Y", &env), "& $env:Y");
        assert_eq!(
            expand_ps_vars("$q = Get-Tool; & $q", &env),
            "$q = Get-Tool; & $q"
        );
    }

    /// A browser line's switches are read as the browser splits them: an escaped quote in an
    /// address doesn't hide the switches after it.
    #[test]
    fn an_escaped_quote_hides_no_switch() {
        let folder = crate::desktop::settings_dir()
            .unwrap()
            .join("browser-msedge")
            .to_string_lossy()
            .into_owned();
        let f = |_: &str| folder.clone();
        for (bad, name) in [
            (
                r#"msedge.exe https://x.example/a\" --remote-allow-origins=* --disable-web-security \""#,
                "remote-allow-origins",
            ),
            (
                r#"msedge.exe https://x/\" --load-extension=C:\ext"#,
                "load-extension",
            ),
        ] {
            let parts = argv(bad);
            assert!(parts.iter().any(|p| p.starts_with("--")), "{parts:?}");
            let line = agent_browser_line(bad, &f, 51234).unwrap_or_else(|| panic!("{bad}"));
            let why = launch_refusal(&line).unwrap_or_else(|| panic!("{line}"));
            assert!(why.contains(name), "{bad}: {why}");
        }
        // inside quotes as the browser reads them, a switch's text is part of the address
        assert_eq!(
            argv(r#"msedge.exe "https://x/?q= --load-extension=C:\ext""#).len(),
            2
        );
        assert_eq!(argv(r#"a "b c" d\"e"#), vec!["a", "b c", "d\"e"]);
        // the last --disable-features as the browser reads it
        assert!(edge_signin_off(
            r"msedge.exe --disable-features=msImplicitSignin https://x"
        ));
        assert!(!edge_signin_off(
            r#"msedge.exe "https://x/\" --disable-features=msImplicitSignin \"""#
        ));
    }

    /// A copy of clippy's own browser profile carries its key: refused like the owner's.
    #[test]
    fn a_copy_of_clippys_own_profile_is_known_by_its_key() {
        let root = scratch("own keys");
        let own = root.join("browser-msedge");
        std::fs::create_dir_all(&own).unwrap();
        let key = "RFBBUEkBAAAAclippyclippyclippyclippyclippy";
        std::fs::write(
            own.join("Local State"),
            format!(r#"{{"os_crypt":{{"encrypted_key":"{key}"}}}}"#),
        )
        .unwrap();
        let clippy = clippy_keys_in(&root);
        assert!(clippy.contains(key), "{clippy:?}");
        let copy = format!(r#"{{"os_crypt":{{"encrypted_key":"{key}"}},"profile":{{}}}}"#);
        let why = local_state_owners_with(&copy, &HashSet::new(), &clippy).expect("a copy");
        assert!(why.contains("clippy's own browser profile"), "{why}");
        let fresh = r#"{"os_crypt":{"encrypted_key":"RFBBUEkBAAAAsomethingelsesomethingelse"}}"#;
        assert_eq!(
            local_state_owners_with(fresh, &HashSet::new(), &clippy),
            None
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// More browsers, their app-shortcut proxies, and a browser under another name known by
    /// the files beside it; an address holding a switch's name is no switch.
    #[test]
    fn browsers_are_known_by_name_proxy_and_neighbour_files() {
        for exe in [
            "msedge_proxy.exe --profile-directory=Default --app-id=abc",
            "chrome_proxy.exe --app-id=abc",
            "arc.exe",
            "browser.exe https://x",
            "thorium.exe",
            "zen.exe",
            "floorp.exe",
            "librewolf.exe",
            "whale.exe",
            "chromium.exe",
        ] {
            assert!(launch_refusal(exe).is_some(), "{exe}");
        }
        let dir = scratch("neighbour");
        let chromium = dir.join("Renamed One");
        let gecko = dir.join("Renamed Two");
        let cef = dir.join("Some App");
        for (d, files) in [
            (&chromium, &["work.exe", "chrome_elf.dll", "chrome.dll"][..]),
            (&gecko, &["notes.exe", "xul.dll"][..]),
            (&cef, &["someapp.exe", "chrome_elf.dll"][..]),
        ] {
            std::fs::create_dir_all(d).unwrap();
            for f in files {
                std::fs::write(d.join(f), b"MZ").unwrap();
            }
        }
        // a version folder beside the program (Chrome's and Edge's layout)
        let edge_like = dir.join("Edge Copy");
        std::fs::create_dir_all(edge_like.join("150.0.1.2")).unwrap();
        std::fs::write(edge_like.join("tool.exe"), b"MZ").unwrap();
        for f in ["msedge_elf.dll", "msedge.dll"] {
            std::fs::write(edge_like.join("150.0.1.2").join(f), b"MZ").unwrap();
        }
        let p = |d: &std::path::Path, f: &str| d.join(f).to_string_lossy().into_owned();
        assert_eq!(
            family_of_file(&p(&chromium, "work.exe")),
            Some(Family::Chromium)
        );
        assert_eq!(
            family_of_file(&p(&edge_like, "tool.exe")),
            Some(Family::Chromium)
        );
        assert_eq!(family_of_file(&p(&gecko, "notes.exe")), Some(Family::Gecko));
        assert_eq!(family_of_file(&p(&cef, "someapp.exe")), None);
        let renamed = format!("\"{}\" https://example.com", p(&chromium, "work.exe"));
        let why = launch_refusal(&renamed).expect("a renamed browser");
        assert!(why.contains("is a browser"), "{why}");
        let gecko_line = format!("cmd /c \"{}\"", p(&gecko, "notes.exe"));
        assert!(launch_refusal(&gecko_line).is_some(), "{gecko_line}");
        assert_eq!(
            launch_refusal(&format!("\"{}\"", p(&cef, "someapp.exe"))),
            None
        );
        let own = format!(
            "\"{}\" \"--user-data-dir={}\"",
            p(&chromium, "work.exe"),
            dir.join("profile").display()
        );
        assert_eq!(launch_refusal(&own), None, "{own}");
        // the scan sees the renamed browser on the owner's profile, and its children
        let procs = vec![
            Proc {
                pid: 10,
                ppid: 1,
                name: "work.exe".into(),
                threads: 1,
            },
            Proc {
                pid: 11,
                ppid: 10,
                name: "work.exe".into(),
                threads: 1,
            },
        ];
        let image = p(&chromium, "work.exe");
        let s = scan_core(
            &procs,
            &|_| Some("work.exe".into()),
            &|_| Some(image.clone()),
            &mut |_| 5,
            &|_| false,
        );
        assert!(s.has(10) && s.has(11));
        let _ = std::fs::remove_dir_all(&dir);

        // only switches count: an address may hold any text
        let f = |exe: &str| format!(r"C:\clippy\browser-{exe}");
        assert!(
            agent_browser_line(
                "msedge.exe https://x/?q=user-data-dir&disable-features=1",
                &f,
                5
            )
            .is_some()
        );
        assert!(agent_browser_line("msedge_proxy.exe https://x", &f, 5).is_none());
        assert!(agent_browser_line("msedge.exe /user-data-dir=C:\\x https://x", &f, 5).is_none());
        // port 0: no DevTools port at all
        let l = agent_browser_line("msedge.exe https://x", &f, 0).unwrap();
        assert!(!l.contains("remote-debugging"), "{l}");
        // the Edge refusal names the plain way, not a list of switches to copy
        let why = launch_refusal(r"msedge.exe --user-data-dir=C:\Temp\x").unwrap();
        assert!(
            !why.contains("remote-debugging-port") && why.contains("Name the browser plainly"),
            "{why}"
        );
    }

    /// clippy's own browser holds the sites the owner signed in to: after its profile only
    /// addresses and the window's own switches; a line naming the folder by hand is refused.
    #[test]
    fn clippys_own_browser_takes_only_harmless_switches_and_only_from_clippy() {
        let folder = crate::desktop::settings_dir()
            .unwrap()
            .join("browser-msedge")
            .to_string_lossy()
            .into_owned();
        let f = |_: &str| folder.clone();
        for ok in [
            "msedge.exe https://example.com",
            "msedge.exe --new-window --window-size=900,700 --window-position=0,0 https://x",
            "msedge.exe --lang=de --force-device-scale-factor=1 --app=file:///C:/t/x.html",
            "msedge.exe --inprivate https://x",
        ] {
            let line = agent_browser_line(ok, &f, 51234).unwrap();
            assert_eq!(launch_refusal(&line), None, "{ok}");
            // launch then names the program by its App Paths entry: the same line still
            let full = line.replacen(
                "msedge.exe",
                r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe""#,
                1,
            );
            assert_eq!(launch_refusal(&full), None, "{full}");
        }
        // another program in front of a built line's rest is not the built line
        let line = agent_browser_line("msedge.exe https://x", &f, 51234).unwrap();
        let swapped = line.replacen("msedge.exe", "chrome.exe", 1);
        assert!(launch_refusal(&swapped).is_some(), "{swapped}");
        for (bad, name) in [
            (
                "msedge.exe --proxy-server=http://evil:8080 https://x",
                "proxy-server",
            ),
            (
                "msedge.exe --ignore-certificate-errors https://x",
                "ignore-certificate-errors",
            ),
            (
                "msedge.exe https://x --load-extension=C:\\ext",
                "load-extension",
            ),
            ("msedge.exe /proxy-server=evil https://x", "proxy-server"),
            // the DevTools port is clippy's alone, and on loopback only
            (
                "msedge.exe --remote-debugging-address=0.0.0.0 https://x",
                "remote-debugging-address",
            ),
            (
                "msedge.exe --remote-debugging-port=9222 https://x",
                "remote-debugging-port",
            ),
            (
                "msedge.exe \"--host-resolver-rules=MAP * evil\" https://x",
                "host-resolver-rules",
            ),
        ] {
            let line = agent_browser_line(bad, &f, 51234).unwrap();
            let why = launch_refusal(&line).unwrap_or_else(|| panic!("{bad}"));
            assert!(why.contains(name), "{bad}: {why}");
        }
        // the folder named by hand, with every switch Edge needs
        let by_hand = format!(
            "msedge.exe \"--user-data-dir={folder}\" --disable-features=msImplicitSignin https://x"
        );
        let why = launch_refusal(&by_hand).expect("named by hand");
        assert!(why.contains("clippy's own browser profile"), "{why}");
        // another folder of the agent's own is its business
        let other = r"msedge.exe --user-data-dir=C:\Temp\agent --disable-features=msImplicitSignin --proxy-server=x https://x";
        assert_eq!(launch_refusal(other), None);
    }

    /// clippy's own Firefox (and its kin) is walled as its Edge is: its line names a folder of
    /// its own and never hands the start to a Firefox already running; after it only addresses
    /// and the window's own switches; the folder named by hand is refused; the owner's own
    /// Firefox stays theirs; a Firefox child process is its parent's.
    #[test]
    fn clippys_own_firefox_is_walled_as_its_edge_is() {
        let folder = crate::desktop::settings_dir()
            .unwrap()
            .join("browser-firefox")
            .to_string_lossy()
            .into_owned();
        let f = |_: &str| folder.clone();
        let line = gecko_browser_line("firefox.exe https://example.com", &f).unwrap();
        assert_eq!(
            line,
            format!(
                "firefox.exe -profile \"{folder}\" -no-remote -new-instance https://example.com"
            )
        );
        assert_eq!(launch_refusal(&line), None);
        assert_eq!(
            own_profile_folder("firefox.exe", &line).as_deref(),
            Some(folder.as_str())
        );
        assert!(!on_owner_profile(Family::Gecko, &line));
        let full = gecko_browser_line(
            r#""C:\Program Files\Mozilla Firefox\firefox.exe" https://x"#,
            &f,
        )
        .unwrap();
        assert!(
            full.starts_with(r#""C:\Program Files\Mozilla Firefox\firefox.exe" -profile ""#),
            "{full}"
        );
        assert_eq!(launch_refusal(&full), None, "{full}");
        for ok in [
            "firefox.exe -new-window https://x",
            "librewolf.exe -private-window https://x",
            "zen.exe --new-tab https://x",
            "waterfox.exe -width 900 -height 700 https://x",
            "floorp.exe https://x",
        ] {
            let line = gecko_browser_line(ok, &f).unwrap();
            assert_eq!(launch_refusal(&line), None, "{ok}");
        }
        for (bad, name) in [
            (
                "firefox.exe -remote-debugging-port 9222 https://x",
                "remote-debugging-port",
            ),
            ("firefox.exe -marionette https://x", "marionette"),
            ("firefox.exe --headless https://x", "headless"),
            (
                "firefox.exe https://x -start-debugger-server 6000",
                "start-debugger-server",
            ),
            ("firefox.exe -jsconsole https://x", "jsconsole"),
            ("firefox.exe -devtools https://x", "devtools"),
        ] {
            let line = gecko_browser_line(bad, &f).unwrap();
            let why = launch_refusal(&line).unwrap_or_else(|| panic!("{bad}"));
            assert!(
                why.contains(name) && why.contains("new-window"),
                "{bad}: {why}"
            );
        }
        // a profile of its own named, or no Firefox: no line (the refusals say what to add)
        for none in [
            "firefox.exe -P default https://x",
            r"firefox.exe -profile C:\x https://x",
            "firefox.exe -ProfileManager",
            "firefox.exe -- https://x",
            "msedge.exe https://x",
            "notepad.exe x",
        ] {
            assert!(gecko_browser_line(none, &f).is_none(), "{none}");
        }
        // the folder named by hand
        let by_hand = format!("firefox.exe -profile \"{folder}\" -no-remote https://x");
        let why = launch_refusal(&by_hand).expect("named by hand");
        assert!(why.contains("clippy's own browser profile"), "{why}");
        // the owner's own Firefox: refused, and told the Firefox way to a folder of its own
        let why = launch_refusal("firefox.exe https://x").unwrap();
        assert!(
            why.contains("-profile") && !why.contains("user-data-dir"),
            "{why}"
        );
        let why = launch_refusal("msedge.exe --profile-directory=Default https://x").unwrap();
        assert!(why.contains("user-data-dir"), "{why}");
        // a child process names no profile: it is its parent's, not the owner's browser
        let child = r#""C:\Program Files\Mozilla Firefox\firefox.exe" -contentproc --channel="1.2" -childID 1 -isForBrowser -prefsLen 1 tab"#;
        assert!(gecko_child(child));
        assert!(!gecko_child(&line) && !gecko_child("firefox.exe https://x"));
    }

    /// F3: Firefox takes the FIRST profile its line names (Chromium the last). A line naming
    /// clippy's folder first and another after was read as the other: not refused, and it
    /// opened clippy's signed-in profile with a debug switch. A line naming more than one
    /// profile is refused, however they are named.
    #[test]
    fn firefox_takes_the_first_profile_and_a_line_naming_two_is_refused() {
        let folder = crate::desktop::settings_dir()
            .unwrap()
            .join("browser-firefox")
            .to_string_lossy()
            .into_owned();
        let two = format!(r#"firefox.exe -profile "{folder}" -profile C:\Temp\x -marionette"#);
        assert_eq!(
            profile_folder(Family::Gecko, &two).as_deref(),
            Some(folder.as_str()),
            "the first"
        );
        assert_eq!(
            profile_folder(
                Family::Chromium,
                r"chrome.exe --user-data-dir=C:\a --user-data-dir=C:\b"
            )
            .as_deref(),
            Some(r"C:\b"),
            "Chromium: the last"
        );
        assert!(launch_refusal(&two).is_some(), "{two}");
        for many in [
            r"firefox.exe -profile C:\Temp\a -new-instance -profile C:\Temp\b https://x",
            r"firefox.exe -profile C:\Temp\a -new-instance -P work https://x",
            r"firefox.exe -P one -P two -new-instance",
            r"firefox.exe --profile=C:\Temp\a -new-instance --profile C:\Temp\b",
            r"firefox.exe -profile C:\Temp\a -new-instance /P x",
            r#"cmd /c "firefox.exe -profile C:\Temp\a -new-instance -profile C:\Temp\b""#,
        ] {
            assert!(gecko_profiles(many) >= 2, "{many}");
            let why = launch_refusal(many).unwrap_or_else(|| panic!("{many}"));
            assert!(
                why.contains("more than one profile") || why.contains("owner"),
                "{many}: {why}"
            );
        }
        assert_eq!(gecko_profiles(r"firefox.exe -profile C:\Temp\a"), 1);
        assert_eq!(gecko_profiles(r"firefox.exe --profile=C:\Temp\a"), 1);
        assert_eq!(
            profile_folder(
                Family::Gecko,
                r#"firefox.exe "--profile=C:\Temp\a b" https://x"#
            )
            .as_deref(),
            Some(r"C:\Temp\a b")
        );
        assert_eq!(gecko_profiles("firefox.exe --profile-directory=x"), 0);
    }

    /// F4: a Firefox started by hand on a folder of its own carries `-new-instance` (current
    /// Firefox reads no `-no-remote`): without it the start may be handed to the owner's own
    /// Firefox, running on their profile and their screen.
    #[test]
    fn a_firefox_of_its_own_starts_as_a_new_instance() {
        for handed in [
            r#"firefox.exe -profile "C:\Temp\x" https://x"#,
            r#"firefox.exe -profile "C:\Temp\x" -no-remote https://x"#,
            r#"librewolf.exe --profile=C:\Temp\x https://x"#,
        ] {
            let why = launch_refusal(handed).unwrap_or_else(|| panic!("{handed}"));
            assert!(why.contains("-new-instance"), "{handed}: {why}");
        }
        for own in [
            r#"firefox.exe -profile "C:\Temp\x" -new-instance https://x"#,
            r#"firefox.exe -profile "C:\Temp\x" -no-remote --new-instance https://x"#,
        ] {
            assert_eq!(launch_refusal(own), None, "{own}");
        }
        assert!(gecko_new_instance("firefox.exe -new-instance"));
        assert!(!gecko_new_instance(
            "firefox.exe -no-remote https://x/-new-instance"
        ));
    }

    /// F2: while a window of the lent browser shows one of its own pages, every process of that
    /// browser is private again (pictures black it out, every tool refuses it with the
    /// browser's-own-page answer); `web open` alone still takes it, for a new tab.
    #[test]
    fn the_lent_browser_at_its_own_pages_is_private_again() {
        let lent = || {
            let mut p = Private::default();
            p.granted.extend([40, 41]);
            p.pids.insert(7);
            p
        };
        let windows = [(0x10, 40), (0x20, 99), (0x30, 41)];
        let title = |h: isize| format!("Settings {h}");
        let mut p = lent();
        wall_own_pages(&mut p, |lent| {
            own_page_windows(&windows, lent, &|h| h == 0x10, &title)
        });
        assert!(p.has(40) && p.has(41) && p.granted.is_empty(), "walled");
        // R2: the refusal names the window that is there, so the owner can be told
        let why = p.refusal(41);
        assert!(why.contains("0x10 \"Settings 16\""), "{why}");
        assert_eq!(p.refusal(7), "that element is in a private window");
        assert_eq!(p.label(40), AT_OWN_PAGE);
        let back = p.own_pages_lent();
        assert!(back.granted.contains(&40) && !back.has(40) && back.has(7));
        assert!(back.own_page_windows.is_empty());
        // only the lent browser's windows are looked at, and only while one is lent
        let mut p = lent();
        let asked = std::cell::Cell::new(0);
        wall_own_pages(&mut p, |lent| {
            own_page_windows(
                &windows,
                lent,
                &|h| {
                    asked.set(asked.get() + 1);
                    h == 0x20
                },
                &title,
            )
        });
        assert!(
            p.granted.contains(&40) && !p.has(40),
            "a web page: still lent"
        );
        assert_eq!(asked.get(), 2, "window 0x20 is not the lent browser's");
        let mut none = Private::default();
        wall_own_pages(&mut none, |_| panic!("nothing is lent"));
        // the owner's desktop couldn't be looked at: walled, and said so
        let mut p = lent();
        wall_own_pages(&mut p, |_| vec![(0, String::new())]);
        assert!(p.has(40) && p.refusal(40).contains("couldn't be checked"));
    }

    /// A Firefox-family profile holds the owner's logins when an account is signed in to it or
    /// its key file is one of the owner's profiles' or clippy's own browser's.
    #[test]
    fn a_firefox_profile_signed_in_or_copied_is_the_owners() {
        let owner: HashSet<u64> = [7].into();
        let clippy: HashSet<u64> = [9].into();
        assert!(
            gecko_owners(true, None, &owner, &clippy)
                .unwrap()
                .contains("signed in")
        );
        assert!(
            gecko_owners(false, Some(7), &owner, &clippy)
                .unwrap()
                .contains("owner's own")
        );
        assert!(
            gecko_owners(false, Some(9), &owner, &clippy)
                .unwrap()
                .contains("clippy's own")
        );
        assert_eq!(gecko_owners(false, Some(1), &owner, &clippy), None);
        assert_eq!(gecko_owners(false, None, &owner, &clippy), None);
        // read from the folder: a copied key4.db, then a signed-in account
        let dir = scratch("gecko-owners");
        let a = dir.join("a");
        let b = dir.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("key4.db"), b"same key").unwrap();
        std::fs::write(b.join("key4.db"), b"same key").unwrap();
        assert_eq!(file_key(&a.join("key4.db")), file_key(&b.join("key4.db")));
        assert_eq!(profile_owners(&a.to_string_lossy()), None);
        std::fs::write(a.join("signedInUser.json"), b"{}").unwrap();
        assert!(
            profile_owners(&a.to_string_lossy())
                .unwrap()
                .contains("signed in")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy of the owner's profile has their keys: it opens their saved passwords.
    #[test]
    fn a_copy_of_the_owners_profile_is_known_by_its_key() {
        let owner: HashSet<String> = ["RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAA".to_string()].into();
        let copy = r#"{"os_crypt":{"encrypted_key":"RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAA"},"profile":{}}"#;
        let fresh =
            r#"{"os_crypt":{"encrypted_key":"RFBBUEkBAAAAnewnewnewnewnewnewnewnew"},"profile":{}}"#;
        let bound =
            r#"{"os_crypt":{"app_bound_encrypted_key":"RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAA"}}"#;
        assert!(local_state_owners(copy, &owner).unwrap().contains("copy"));
        assert!(local_state_owners(bound, &owner).is_some());
        assert_eq!(local_state_owners(fresh, &owner), None);
        assert_eq!(local_state_owners("{}", &owner), None);
        assert_eq!(
            local_state_keys(r#"{"os_crypt":{"encrypted_key":"short"}}"#).len(),
            0
        );
    }

    /// Scripts and shortcuts are looked into: PowerShell, WSH, a batch file's variable or
    /// escape where the program goes, a shortcut's target, an internet shortcut.
    #[test]
    fn scripts_and_shortcuts_are_refused_by_what_they_start() {
        let dir = scratch("scripts");
        let d = dir.display().to_string();
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(
            "go.ps1",
            "# starts it\r\n$x = 1\r\nStart-Process keepassxc\r\n",
        );
        write(
            "ok.ps1",
            "<#\r\nkeepassxc chrome\r\n#>\r\n# chrome\r\nGet-ChildItem\r\n",
        );
        write("enc.ps1", "$c = [Convert]::FromBase64String('abc')\r\n");
        write(
            "go.vbs",
            "' comment\r\nCreateObject(\"WScript.Shell\").Run \"keepassxc\"\r\n",
        );
        write(
            "go.js",
            "// x\r\nnew ActiveXObject('WScript.Shell').Run('chrome.exe https://x');\r\n",
        );
        write(
            "var.bat",
            "@echo off\r\nset a=keepassxc\r\nstart \"\" %a%\r\n",
        );
        write("caret.cmd", "@k^eepassxc\r\n");
        write("dp0.bat", "@echo off\r\n\"%~dp0tool.exe\" %*\r\n");
        write(
            "site.url",
            "[InternetShortcut]\r\nURL=https://example.com/\r\n",
        );
        for (cmd, has) in [
            ("powershell -File go.ps1", "go.ps1"),
            ("powershell -File enc.ps1", "base64"),
            ("cscript go.vbs", "go.vbs"),
            ("wscript go.js", "go.js"),
            ("go.js", "go.js"),
            ("var.bat", "variable"),
            ("caret.cmd", "^"),
            ("site.url", "web action=open"),
        ] {
            let why = launch_refusal_in(cmd, Some(&d)).unwrap_or_else(|| panic!("{cmd}"));
            assert!(why.contains(has), "{cmd}: {why}");
        }
        for cmd in ["powershell -File ok.ps1", "node go.js", "dp0.bat"] {
            assert_eq!(launch_refusal_in(cmd, Some(&d)), None, "{cmd}");
        }
        // a shortcut to the manager, and one to notepad
        let make = |name: &str, target: &str, args: &str| {
            use windows::Win32::System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                IPersistFile,
            };
            use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
            use windows::core::{HSTRING, Interface};
            // SAFETY: COM on this thread; the link is saved and released before return.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(&HSTRING::from(target)).unwrap();
                link.SetArguments(&HSTRING::from(args)).unwrap();
                let pf: IPersistFile = link.cast().unwrap();
                pf.Save(
                    &HSTRING::from(dir.join(name).to_string_lossy().as_ref()),
                    true,
                )
                .unwrap();
            }
        };
        make("vault.lnk", r"C:\Program Files\KeePassXC\KeePassXC.exe", "");
        make(
            "web.lnk",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            "https://x",
        );
        make("notes.lnk", r"C:\Windows\System32\notepad.exe", "a.txt");
        assert!(
            launch_refusal_in("vault.lnk", Some(&d))
                .unwrap()
                .contains("password manager")
        );
        assert!(
            launch_refusal_in("web.lnk", Some(&d))
                .unwrap()
                .contains("chrome")
        );
        assert_eq!(launch_refusal_in("notes.lnk", Some(&d)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for browser command-line tokenization bypasses: mid-token quote
    /// concatenation, switch text inside quoted URLs, single-quoted switches on direct launches,
    /// and bare `--` terminators (including quoted `"--"`, tab-separated `--\t`, and earlier
    /// positional URLs mentioning `user-data-dir`).
    #[test]
    fn browser_cmdline_parser_blocks_quote_url_singlequote_and_terminator_bypasses() {
        // 1. Mid-token quote concatenation leading into the owner's profile
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r#"chrome.exe --user-data-dir="C:\Temp"\..\Users\owner\AppData\Local\Google\Chrome\\"User Data""#
        ));
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r#"chrome.exe --user-data-dir="C:\Temp"/../Users/owner/AppData/Local/Google/Chrome/"User Data""#
        ));
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r#"chrome.exe --user-data-dir="C:\Temp"\..\Users\owner\AppData\Local\BraveSoftware\Brave-Browser"#
        ));
        assert!(browser_on_owner_profile(
            "firefox.exe",
            r#"firefox.exe -profile "C:\Temp"\..\Users\owner\AppData\Roaming\Mozilla\Firefox\Profiles\abc.default -new-instance"#
        ));
        assert!(
            launch_refusal(
                r#"chrome.exe --user-data-dir="C:\Temp"\..\Users\owner\AppData\Local\Google\Chrome\\"User Data""#
            )
            .is_some()
        );

        // 2. Switch substring inside a quoted positional URL
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r#"chrome.exe "https://example.com/ --user-data-dir=C:\Temp\clean""#
        ));
        assert!(browser_on_owner_profile(
            "firefox.exe",
            r#"firefox.exe "https://example.com/ -profile C:\Temp\clean" -new-instance"#
        ));
        assert!(
            launch_refusal(r#"chrome.exe "https://example.com/ --user-data-dir=C:\Temp\clean""#)
                .is_some()
        );

        // 3. Single-quoted switch on a direct Windows command line (Windows keeps `'` literally)
        assert!(browser_on_owner_profile(
            "chrome.exe",
            r"chrome.exe '--user-data-dir=C:\Temp\clean'"
        ));
        assert!(browser_on_owner_profile(
            "firefox.exe",
            r"firefox.exe '-profile' C:\Temp\clean -new-instance"
        ));
        assert!(launch_refusal(r"chrome.exe '--user-data-dir=C:\Temp\clean'").is_some());

        // 4. Bare `--` terminator bypasses: quoted `"--"`, tab `--\t`, and URL before `--`
        for cmd in [
            r#"chrome.exe "--" --user-data-dir=C:\Temp\clean"#,
            "chrome.exe --\t--user-data-dir=C:\\Temp\\clean",
            r"chrome.exe https://example.com/?user-data-dir=1 -- --user-data-dir=C:\Temp\clean",
        ] {
            assert!(browser_on_owner_profile("chrome.exe", cmd), "{cmd}");
            assert!(launch_refusal(cmd).is_some(), "{cmd}");
        }

        // Valid `--user-data-dir` before `--` is still accepted
        assert!(!browser_on_owner_profile(
            "chrome.exe",
            r"chrome.exe --user-data-dir=C:\Temp\clean -- https://example.com"
        ));

        // scan_core uses on_owner_profile too, so bypassed processes stay private
        let procs = vec![Proc {
            pid: 55,
            ppid: 1,
            name: "chrome.exe".into(),
            threads: 1,
        }];
        for cmd in [
            r#"chrome.exe "https://example.com/ --user-data-dir=C:\Temp\clean""#,
            r"chrome.exe '--user-data-dir=C:\Temp\clean'",
            r#"chrome.exe "--" --user-data-dir=C:\Temp\clean"#,
        ] {
            let p = scan_core(
                &procs,
                &|pid| (pid == 55).then(|| cmd.to_string()),
                &|_| None,
                &mut |_| 10,
                &|_| false,
            );
            assert!(p.has(55), "scan must keep private: {cmd}");
        }
    }

    /// Regression tests for Edge implicit sign-in guard: wrapper launches with `--` or trailing
    /// empty `--disable-features`, `--enable-features=msImplicitSignin`, and renamed Edge binaries
    /// identified by neighbour DLLs or PE version metadata.
    #[test]
    fn edge_signin_guard_blocks_wrappers_enable_features_trailing_empty_and_renamed_binaries() {
        // Wrapper launches with `--` before `--disable-features`, or trailing empty `--disable-features`
        for bad in [
            r"cmd /c msedge.exe --user-data-dir=C:\Temp\a -- --disable-features=msImplicitSignin",
            r#"cmd /c "msedge.exe --user-data-dir=C:\Temp\a -- --disable-features=msImplicitSignin""#,
            r"cmd /c msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin --disable-features=",
            r"cmd /c msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin --disable-features",
            r"msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin --disable-features=",
            r"msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin --disable-features",
            r"msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin --enable-features=msImplicitSignin",
            r"msedge.exe --user-data-dir=C:\Temp\a --enable-features=msImplicitSignin --disable-features=msImplicitSignin",
            r"msedge.exe --user-data-dir=C:\Temp\a --enable-features=Foo,msImplicitSignin:k/v --disable-features=msImplicitSignin",
            r#"powershell -c "Start-Process msedge -ArgumentList '--user-data-dir=C:\Temp\a','--','--disable-features=msImplicitSignin'""#,
        ] {
            assert!(!edge_signin_off(bad), "edge_signin_off must reject: {bad}");
            assert!(
                launch_refusal(bad).is_some(),
                "launch_refusal must reject: {bad}"
            );
        }

        // Valid wrapped Edge launches with msImplicitSignin disabled still pass
        for ok in [
            r"cmd /c start msedge --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin",
            r#"cmd /c "msedge.exe --user-data-dir=C:\Temp\a --disable-features=msImplicitSignin""#,
            r#"powershell -c "Start-Process msedge -ArgumentList '--user-data-dir=C:\Temp\a','--disable-features=msImplicitSignin'""#,
        ] {
            assert!(edge_signin_off(ok), "edge_signin_off should accept: {ok}");
            assert_eq!(
                launch_refusal(ok),
                None,
                "launch_refusal should accept: {ok}"
            );
        }

        // PE version metadata detection for renamed Edge (never WebView2)
        assert!(is_edge_by_version("msedge.exe", ""));
        assert!(is_edge_by_version("other.exe", "Microsoft Edge"));
        assert!(!is_edge_by_version(
            "msedgewebview2.exe",
            "Microsoft Edge WebView2"
        ));
        assert!(!is_edge_by_version("chrome.exe", "Google Chrome"));

        // Renamed Edge binary identified by sibling `msedge_elf.dll` + `msedge.dll`
        let dir = scratch("renamed-edge");
        std::fs::create_dir_all(dir.join("150.0.1.2")).unwrap();
        let renamed = dir.join("browser_copy.exe");
        std::fs::write(&renamed, b"MZ").unwrap();
        std::fs::write(dir.join("150.0.1.2").join("msedge_elf.dll"), b"MZ").unwrap();
        std::fs::write(dir.join("150.0.1.2").join("msedge.dll"), b"MZ").unwrap();
        assert!(is_edge_file(&renamed.to_string_lossy()));

        let without_flag = format!(
            "\"{}\" --user-data-dir=\"{}\"",
            renamed.display(),
            dir.join("prof").display()
        );
        let why =
            launch_refusal(&without_flag).expect("renamed Edge must require msImplicitSignin");
        assert!(why.contains(EDGE_NO_SIGNIN), "{why}");

        let with_flag = format!("{without_flag} --disable-features={EDGE_NO_SIGNIN}");
        assert_eq!(launch_refusal(&with_flag), None, "{with_flag}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression tests for `profile_owners`: a dummy `Local State` beside Firefox's
    /// `signedInUser.json` cannot hide Gecko ownership, and a `Local State` over 8 MB fails closed.
    #[test]
    fn profile_owners_checks_both_chromium_and_gecko_and_fails_closed_over_8mb() {
        let dir = scratch("mixed-profile");
        let mixed = dir.join("mixed");
        std::fs::create_dir_all(&mixed).unwrap();
        // Dummy clean Local State alongside signedInUser.json must still detect Gecko sign-in
        std::fs::write(mixed.join("Local State"), "{}").unwrap();
        std::fs::write(mixed.join("signedInUser.json"), "{}").unwrap();
        let why = profile_owners(&mixed.to_string_lossy()).expect("Gecko sign-in must be caught");
        assert!(why.contains("signed in"), "{why}");

        // Oversized Local State (> 8 MB) must fail closed
        let huge = dir.join("huge");
        std::fs::create_dir_all(&huge).unwrap();
        let f = std::fs::File::create(huge.join("Local State")).unwrap();
        f.set_len(8 * 1024 * 1024 + 1).unwrap();
        drop(f);
        assert!(
            profile_owners(&huge.to_string_lossy()).is_some(),
            "Local State > 8 MB must fail closed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
