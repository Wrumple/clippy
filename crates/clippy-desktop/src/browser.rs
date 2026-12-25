//! Which browser `web` runs. Every supported browser found on this PC, the owner's choice
//! (`<program> browser <name|path|auto>`, `settings.json` `"browser"`) and the one a call names
//! (`web action=open browser=<name>`). Finding one reads the registry and looks for files: no
//! process is started and nothing goes on the network.
//!
//! `auto` (the default): the PC's default browser for https when it is a supported one, else
//! Edge, else the first supported one found. Each browser has a profile folder of its own
//! (`<settings folder>\browser-<key>`), so a sign-in made in one stays in that one; a program
//! chosen by its path that is not the installed copy (a portable build, a test build) gets one
//! of its own too, as two versions of a browser can't share a profile.

use crate::private::Family;
use std::path::{Path, PathBuf};

/// A browser `web` can run.
pub struct Kind {
    /// Its name in the setting and in `browser=`.
    pub name: &'static str,
    /// What it is called.
    pub label: &'static str,
    /// The file names its program has; the first is the one App Paths knows it by.
    pub exes: &'static [&'static str],
    pub family: Family,
    /// Its profile folder's name after `browser-` (Edge's stays `msedge`, as it always was).
    pub key: &'static str,
    /// Where its installer puts it, under Program Files, Program Files (x86) and LocalAppData.
    pub places: &'static [&'static str],
    /// Words of its program file's product name (lower case): what tells two browsers with one
    /// file name apart (Chrome and a Chromium build are both `chrome.exe`).
    pub product: &'static [&'static str],
}

const C: Family = Family::Chromium;
const G: Family = Family::Gecko;

/// Every browser `web` runs, in the order `browser` lists them.
pub static KINDS: &[Kind] = &[
    Kind {
        name: "edge",
        label: "Microsoft Edge",
        exes: &["msedge.exe"],
        family: C,
        key: "msedge",
        places: &[r"Microsoft\Edge\Application\msedge.exe"],
        product: &["microsoft edge"],
    },
    Kind {
        name: "chrome",
        label: "Google Chrome",
        exes: &["chrome.exe"],
        family: C,
        key: "chrome",
        places: &[r"Google\Chrome\Application\chrome.exe"],
        product: &["google chrome"],
    },
    Kind {
        name: "brave",
        label: "Brave",
        exes: &["brave.exe"],
        family: C,
        key: "brave",
        places: &[r"BraveSoftware\Brave-Browser\Application\brave.exe"],
        product: &["brave"],
    },
    Kind {
        name: "vivaldi",
        label: "Vivaldi",
        exes: &["vivaldi.exe"],
        family: C,
        key: "vivaldi",
        places: &[r"Vivaldi\Application\vivaldi.exe"],
        product: &["vivaldi"],
    },
    Kind {
        name: "opera",
        label: "Opera",
        exes: &["opera.exe"],
        family: C,
        key: "opera",
        places: &[r"Programs\Opera\opera.exe", r"Opera\opera.exe"],
        product: &["opera"],
    },
    Kind {
        name: "opera-gx",
        label: "Opera GX",
        exes: &["opera_gx.exe", "opera.exe"],
        family: C,
        key: "opera_gx",
        places: &[
            r"Programs\Opera GX\opera.exe",
            r"Programs\Opera GX\opera_gx.exe",
        ],
        product: &["opera gx"],
    },
    Kind {
        name: "chromium",
        label: "Chromium",
        exes: &["chromium.exe", "chrome.exe"],
        family: C,
        key: "chromium",
        places: &[r"Chromium\Application\chrome.exe"],
        product: &["chromium", "chrome for testing"],
    },
    Kind {
        name: "arc",
        label: "Arc",
        exes: &["arc.exe"],
        family: C,
        key: "arc",
        places: &[r"Microsoft\WindowsApps\Arc.exe"],
        product: &["arc"],
    },
    Kind {
        name: "yandex",
        label: "Yandex Browser",
        exes: &["browser.exe"],
        family: C,
        key: "yandex",
        places: &[r"Yandex\YandexBrowser\Application\browser.exe"],
        product: &["yandex"],
    },
    Kind {
        name: "thorium",
        label: "Thorium",
        exes: &["thorium.exe"],
        family: C,
        key: "thorium",
        places: &[r"Thorium\Application\thorium.exe"],
        product: &["thorium"],
    },
    Kind {
        name: "whale",
        label: "Naver Whale",
        exes: &["whale.exe"],
        family: C,
        key: "whale",
        places: &[r"Naver\Naver Whale\Application\whale.exe"],
        product: &["whale"],
    },
    Kind {
        name: "firefox",
        label: "Firefox",
        exes: &["firefox.exe"],
        family: G,
        key: "firefox",
        places: &[
            r"Mozilla Firefox\firefox.exe",
            r"Firefox Developer Edition\firefox.exe",
            r"Firefox Nightly\firefox.exe",
        ],
        product: &["firefox"],
    },
    Kind {
        name: "librewolf",
        label: "LibreWolf",
        exes: &["librewolf.exe"],
        family: G,
        key: "librewolf",
        places: &[r"LibreWolf\librewolf.exe"],
        product: &["librewolf"],
    },
    Kind {
        name: "waterfox",
        label: "Waterfox",
        exes: &["waterfox.exe"],
        family: G,
        key: "waterfox",
        places: &[r"Waterfox\waterfox.exe"],
        product: &["waterfox"],
    },
    Kind {
        name: "zen",
        label: "Zen",
        exes: &["zen.exe"],
        family: G,
        key: "zen",
        places: &[r"Zen Browser\zen.exe", r"Zen\zen.exe"],
        product: &["zen"],
    },
    Kind {
        name: "floorp",
        label: "Floorp",
        exes: &["floorp.exe"],
        family: G,
        key: "floorp",
        places: &[r"Ablaze Floorp\floorp.exe", r"Floorp\floorp.exe"],
        product: &["floorp"],
    },
];

/// The names `browser` and `browser=` take, for answers.
pub fn names() -> String {
    KINDS.iter().map(|k| k.name).collect::<Vec<_>>().join(", ")
}

/// A kind by its name (any case; `opera_gx`, `operagx`, `msedge` and the like too) (pure).
pub fn by_name(word: &str) -> Option<&'static Kind> {
    let w: String = word
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let w = match w.as_str() {
        "msedge" | "microsoftedge" => "edge",
        "googlechrome" => "chrome",
        "mozillafirefox" => "firefox",
        "yandexbrowser" => "yandex",
        "naverwhale" => "whale",
        "zenbrowser" => "zen",
        other => other,
    };
    KINDS.iter().find(|k| k.name.replace('-', "") == w)
}

/// A kind by its profile key (`msedge`, `chrome`) (pure).
pub fn by_key(key: &str) -> Option<&'static Kind> {
    let base = key.split(['-', '@']).next().unwrap_or(key);
    KINDS.iter().find(|k| k.key.eq_ignore_ascii_case(base))
}

/// The kind of a program file by its file name and its product name (pure): None when the file
/// name is no supported browser's. Of several browsers with that file name, the one whose
/// product words match most closely; with no product name, the one whose first name it is.
pub fn identify(file_name: &str, product: Option<&str>) -> Option<&'static Kind> {
    let f = file_name.to_ascii_lowercase();
    let cands: Vec<&'static Kind> = KINDS
        .iter()
        .filter(|k| k.exes.contains(&f.as_str()))
        .collect();
    if cands.is_empty() {
        return None;
    }
    let p = product.unwrap_or("").to_ascii_lowercase();
    let by_product = cands
        .iter()
        .filter_map(|k| {
            k.product
                .iter()
                .filter(|w| !p.is_empty() && p.contains(*w))
                .map(|w| w.len())
                .max()
                .map(|n| (n, *k))
        })
        .max_by_key(|(n, _)| *n)
        .map(|(_, k)| k);
    by_product.or_else(|| {
        // a product name that names another program (a browser's file name on something else;
        // `browser.exe` is too common a name to go by alone)
        if !p.is_empty() && (f == "browser.exe" || cands.iter().all(|k| k.exes[0] != f)) {
            return None;
        }
        cands.into_iter().find(|k| k.exes[0] == f)
    })
}

/// The kind of the program file at `path`, read from the file.
#[cfg(windows)]
pub fn kind_of_file(path: &Path) -> Option<&'static Kind> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let product = crate::private::product_of(&path.to_string_lossy());
    identify(&name, product.as_deref())
}

/// A browser found on this PC, or chosen.
#[derive(Clone)]
pub struct Choice {
    pub kind: &'static Kind,
    pub path: PathBuf,
    /// Its profile folder's name after `browser-`.
    pub key: String,
}

impl Choice {
    /// What answers call it: its name, and its file when that is not the installed copy.
    pub fn label(&self) -> String {
        if self.key == self.kind.key {
            self.kind.label.to_string()
        } else {
            format!("{} ({})", self.kind.label, self.path.display())
        }
    }
}

/// The profile key of a program chosen by its path (pure): the kind's own for the installed
/// copy (`installed`), else one of its own for that file (`chrome-1a2b3c4d`).
pub fn key_for(kind: &Kind, path: &Path, installed: Option<&Path>) -> String {
    let same = |a: &Path, b: &Path| {
        a.to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy())
    };
    if installed.is_some_and(|i| same(i, path)) {
        return kind.key.to_string();
    }
    // FNV-1a of the lower-case path: the same file always gets the same folder
    let mut h: u32 = 0x811c_9dc5;
    for b in path.to_string_lossy().to_ascii_lowercase().bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{}-{h:08x}", kind.key)
}

#[cfg(windows)]
mod find {
    use super::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_ROUTINE_FLAGS,
        RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegOpenKeyExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    /// A string value of a registry key (`None` name: its default value).
    pub fn reg_string(root: HKEY, sub: &str, name: Option<&str>, wow: bool) -> Option<String> {
        let sub_w = crate::util::wide(sub);
        let name_w = name.map(crate::util::wide);
        let view = if wow {
            RRF_SUBKEY_WOW6432KEY
        } else {
            REG_ROUTINE_FLAGS(0)
        };
        let mut buf = vec![0u16; 2048];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: NUL-terminated names, a buffer and its size in bytes.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub_w.as_ptr()),
                name_w
                    .as_ref()
                    .map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr())),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | view,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]);
        (!s.trim().is_empty()).then_some(s)
    }

    /// The names of a registry key's subkeys (64 at most).
    pub fn subkeys(root: HKEY, sub: &str, wow: bool) -> Vec<String> {
        use windows::Win32::System::Registry::KEY_WOW64_32KEY;
        let sub_w = crate::util::wide(sub);
        let mut key = HKEY::default();
        let access = if wow {
            KEY_READ | KEY_WOW64_32KEY
        } else {
            KEY_READ
        };
        // SAFETY: a NUL-terminated name and an out-handle closed below.
        if unsafe { RegOpenKeyExW(root, PCWSTR(sub_w.as_ptr()), None, access, &mut key) }
            != ERROR_SUCCESS
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        for i in 0..64u32 {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: a buffer and its length in characters, on the key opened above.
            let r = unsafe {
                RegEnumKeyExW(
                    key,
                    i,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if r != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        // SAFETY: the key opened above, closed once.
        let _ = unsafe { RegCloseKey(key) };
        out
    }

    /// The program of a registered command (`"C:\x\y.exe" --single-argument %1`), with its
    /// variables put in.
    pub fn program_of(command: &str) -> Option<PathBuf> {
        let (prog, _) = crate::desktop::split_program(command);
        let prog = prog.trim().trim_matches('"');
        if prog.is_empty() {
            return None;
        }
        Some(PathBuf::from(crate::private::expand_env(prog)))
    }

    /// Where Windows' App Paths says `exe` is (this user's entry, then the machine's).
    pub fn app_path(exe: &str) -> Option<PathBuf> {
        let sub = format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{exe}");
        [
            (HKEY_CURRENT_USER, false),
            (HKEY_LOCAL_MACHINE, false),
            (HKEY_LOCAL_MACHINE, true),
        ]
        .into_iter()
        .find_map(|(root, wow)| reg_string(root, &sub, None, wow))
        .and_then(|s| program_of(&format!("\"{}\"", s.trim().trim_matches('"'))))
    }

    /// Every browser the `StartMenuInternet` registrations name (this user's and the machine's).
    pub fn registered() -> Vec<PathBuf> {
        let mut out = Vec::new();
        for (root, wow) in [
            (HKEY_CURRENT_USER, false),
            (HKEY_LOCAL_MACHINE, false),
            (HKEY_LOCAL_MACHINE, true),
        ] {
            let base = r"Software\Clients\StartMenuInternet";
            for name in subkeys(root, base, wow) {
                let cmd = reg_string(
                    root,
                    &format!(r"{base}\{name}\shell\open\command"),
                    None,
                    wow,
                );
                if let Some(p) = cmd.as_deref().and_then(program_of) {
                    out.push(p);
                }
            }
        }
        out
    }

    /// The program the PC opens https addresses with: the user's choice's ProgId and its open
    /// command. None when none is set.
    pub fn default_https() -> Option<PathBuf> {
        let assoc = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https";
        let prog_id = ["UserChoiceLatest", "UserChoice"].iter().find_map(|k| {
            reg_string(
                HKEY_CURRENT_USER,
                &format!(r"{assoc}\{k}"),
                Some("ProgId"),
                false,
            )
        })?;
        let sub = format!(r"Software\Classes\{prog_id}\shell\open\command");
        let cmd = reg_string(HKEY_CURRENT_USER, &sub, None, false)
            .or_else(|| reg_string(HKEY_LOCAL_MACHINE, &sub, None, false))?;
        program_of(&cmd)
    }

    /// The folders browsers are installed under.
    pub fn roots() -> Vec<PathBuf> {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect()
    }
}

/// Every supported browser on this PC, one path each, in [`KINDS`] order: App Paths, the
/// `StartMenuInternet` registrations, then the usual install folders.
#[cfg(windows)]
pub fn found() -> Vec<Choice> {
    let mut by_kind: Vec<(&'static Kind, PathBuf)> = Vec::new();
    let mut take = |p: PathBuf| {
        if !p.is_file() {
            return;
        }
        if let Some(k) = kind_of_file(&p)
            && !by_kind.iter().any(|(x, _)| std::ptr::eq(*x, k))
        {
            by_kind.push((k, p));
        }
    };
    // this crate's tests: a Firefox that is not installed (an unpacked copy), named by
    // CLIPPY_TEST_FIREFOX, is found as Firefox (the live tests drive it as `browser=firefox`)
    #[cfg(test)]
    if let Some(p) = std::env::var_os("CLIPPY_TEST_FIREFOX") {
        take(PathBuf::from(p));
    }
    for k in KINDS {
        for exe in k.exes {
            if let Some(p) = find::app_path(exe) {
                take(p);
            }
        }
    }
    for p in find::registered() {
        take(p);
    }
    let roots = find::roots();
    for k in KINDS {
        for place in k.places {
            for r in &roots {
                take(r.join(place));
            }
        }
    }
    KINDS
        .iter()
        .filter_map(|k| {
            by_kind
                .iter()
                .find(|(x, _)| std::ptr::eq(*x, k))
                .map(|(_, p)| Choice {
                    kind: k,
                    path: p.clone(),
                    key: k.key.to_string(),
                })
        })
        .collect()
}

/// The PC's default browser for https, when it is a supported one that is there.
#[cfg(windows)]
pub fn default_choice() -> Option<Choice> {
    let p = find::default_https()?;
    let k = kind_of_file(&p)?;
    p.is_file().then(|| Choice {
        kind: k,
        key: k.key.to_string(),
        path: p,
    })
}

/// `auto` among `found` (pure): Edge while `keep_edge` (the owner has chosen nothing and
/// clippy's Edge profile is there: the sites they signed in to live in it, and a new default
/// browser must not leave them behind); else the PC's default for https when it is one of
/// them, Firefox and its kin too (every web action is tried live on Firefox as on Chrome);
/// else Edge, else the first Chromium one, else the first.
pub fn auto_of(found: &[Choice], default: Option<&Choice>, keep_edge: bool) -> Option<Choice> {
    let edge = found.iter().find(|f| f.kind.name == "edge");
    if keep_edge && let Some(e) = edge {
        return Some(e.clone());
    }
    if let Some(d) = default
        && let Some(f) = found.iter().find(|f| std::ptr::eq(f.kind, d.kind))
    {
        return Some(f.clone());
    }
    edge.or_else(|| found.iter().find(|f| f.kind.family == Family::Chromium))
        .or_else(|| found.first())
        .cloned()
}

/// What `auto` answers when it finds nothing to use.
#[cfg(windows)]
fn none_found() -> String {
    format!(
        "no supported browser was found on this PC ({}): install one, or give the path to one's program",
        names()
    )
}

/// `auto` on this PC: [`auto_of`], keeping Edge when `unset` (the owner has never chosen) and
/// clippy's Edge profile folder is there.
#[cfg(windows)]
fn auto(unset: bool) -> Result<Choice, String> {
    let found = found();
    let keep_edge = unset && std::path::Path::new(&crate::web::profile_of_key(EDGE_KEY)).is_dir();
    auto_of(&found, default_choice().as_ref(), keep_edge).ok_or_else(none_found)
}

/// Edge's profile key (its folder is `browser-msedge`, from before the other browsers).
const EDGE_KEY: &str = "msedge";

/// The browser a word names: `auto`, a name, or a path to a supported browser's program.
#[cfg(windows)]
pub fn parse(word: &str) -> Result<Choice, String> {
    let w = word.trim().trim_matches('"');
    if w.is_empty() || w.eq_ignore_ascii_case("auto") {
        return auto(false);
    }
    let found = found();
    if w.contains(['\\', '/']) || w.to_ascii_lowercase().ends_with(".exe") {
        let p = PathBuf::from(w);
        let b = w.as_bytes();
        let absolute = b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/');
        if !absolute {
            return Err(format!(
                "{w}: give the full path to the browser's program (C:\\...\\chrome.exe), or one of: {}",
                names()
            ));
        }
        if !p.is_file() {
            return Err(format!("{w}: no such file"));
        }
        let k = kind_of_file(&p).ok_or_else(|| {
            format!(
                "{w}: not a supported browser's program. Supported: {}",
                names()
            )
        })?;
        let installed = found
            .iter()
            .find(|f| std::ptr::eq(f.kind, k))
            .map(|f| f.path.clone());
        return Ok(Choice {
            kind: k,
            key: key_for(k, &p, installed.as_deref()),
            path: p,
        });
    }
    let k = by_name(w).ok_or_else(|| {
        format!(
            "browser {w:?}: one of {}, a full path to one of their programs, or auto",
            names()
        )
    })?;
    found
        .into_iter()
        .find(|f| std::ptr::eq(f.kind, k))
        .ok_or_else(|| {
            let here = found_names();
            format!(
                "{} is not installed on this PC (found: {}). A portable copy is the owner's to choose: {} browser <path to its program>",
                k.label,
                if here.is_empty() { "none".into() } else { here },
                crate::ext::brand().program
            )
        })
}

#[cfg(windows)]
fn found_names() -> String {
    found()
        .iter()
        .map(|f| f.kind.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The browser running as process `pid` on clippy's profile folder `browser-<key>`: started
/// again, it is the same program on the same folder.
#[cfg(windows)]
pub fn running(pid: u32, key: &str) -> Option<Choice> {
    let path = PathBuf::from(crate::private::image_path(pid)?);
    let kind = by_key(key).or_else(|| kind_of_file(&path))?;
    Some(Choice {
        kind,
        path,
        key: key.to_string(),
    })
}

/// The profile key `launch` gives a browser a command line names (`prog`: its program as
/// written; `exe`: its file name, lower case): the one `web` gives the same program, so one
/// browser has one folder: its kind's key for the installed copy, one of its own for another
/// copy. The file name's stem when the program can't be found or isn't a supported one.
#[cfg(windows)]
pub fn launch_key(prog: &str, exe: &str) -> String {
    let stem = || exe.trim_end_matches(".exe").to_string();
    let p = prog.trim().trim_matches('"');
    let b = p.as_bytes();
    let absolute = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':';
    let found = found();
    let named = |f: &&Choice| {
        f.path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(exe))
    };
    let path = if absolute {
        Some(PathBuf::from(p))
    } else {
        found
            .iter()
            .find(named)
            .map(|f| f.path.clone())
            .or_else(|| find::app_path(exe))
    };
    let Some(path) = path.filter(|p| p.is_file()) else {
        return stem();
    };
    let Some(kind) = kind_of_file(&path) else {
        return stem();
    };
    let installed = found
        .iter()
        .find(|f| std::ptr::eq(f.kind, kind))
        .map(|f| f.path.clone());
    key_for(kind, &path, installed.as_deref())
}

/// The browser a `web` call's `browser=` names: a name only (a path is the owner's to choose,
/// with `<program> browser <path>`). None for `auto` or nothing: the owner's setting.
#[cfg(windows)]
pub fn asked(word: &str) -> Result<Option<Choice>, String> {
    let w = word.trim().trim_matches('"');
    if w.is_empty() || w.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    if w.contains(['\\', '/', ':']) {
        return Err(format!(
            "browser=: a name ({}); a browser by its path is the owner's choice: {} browser <path>",
            names(),
            crate::ext::brand().program
        ));
    }
    let name = w.strip_suffix(".exe").unwrap_or(w);
    if by_name(name).is_none() {
        return Err(format!("browser={w}: one of {}", names()));
    }
    parse(name).map(Some)
}

/// The owner's setting as written (`auto` when it isn't set).
#[cfg(windows)]
pub fn setting() -> String {
    setting_from(crate::desktop::own_settings().as_deref())
}

/// [`setting`] for a settings file's text (pure).
pub fn setting_from(own: Option<&str>) -> String {
    stored_from(own).unwrap_or_else(|| "auto".into())
}

/// The setting as the owner wrote it, None when they never have (pure).
pub fn stored_from(own: Option<&str>) -> Option<String> {
    own.and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
        .and_then(|v| {
            v.get("browser")
                .and_then(|b| b.as_str().map(str::to_string))
        })
        .filter(|s| !s.trim().is_empty())
}

/// The browser `web` starts when a call names none: the owner's setting ([`auto`] when they
/// never chose).
#[cfg(windows)]
pub fn chosen() -> Result<Choice, String> {
    let Some(s) = stored_from(crate::desktop::own_settings().as_deref()) else {
        return auto(true);
    };
    parse(&s).map_err(|e| {
        if s.eq_ignore_ascii_case("auto") {
            e
        } else {
            let p = crate::ext::brand().program;
            format!("the browser setting ({s}): {e}. `{p} browser auto` picks one that is there")
        }
    })
}

/// Write the owner's setting: `auto` always (it is looked for at each start), a name or a path
/// once it names a browser that is there. The browser it gives now, None when `auto` finds none.
#[cfg(windows)]
pub fn set(word: &str) -> Result<Option<Choice>, String> {
    let w = word.trim().trim_matches('"');
    if w.is_empty() || w.eq_ignore_ascii_case("auto") {
        crate::desktop::set_own_value("browser", serde_json::Value::String("auto".into()))?;
        return Ok(auto(false).ok());
    }
    let c = parse(word)?;
    let stored = match by_name(w) {
        Some(k) => k.name.to_string(),
        None => c.path.display().to_string(),
    };
    crate::desktop::set_own_value("browser", serde_json::Value::String(stored))?;
    Ok(Some(c))
}

/// What `<program> browser` prints: which browser `web` uses and every supported one found.
#[cfg(windows)]
pub fn report() -> String {
    let s = setting();
    let found = found();
    let default = default_choice();
    let mut out = match chosen() {
        Ok(c) => format!(
            "web uses {}: {} (setting: {s})\n",
            c.label(),
            c.path.display()
        ),
        Err(e) => format!("web has no browser: {e}\n"),
    };
    if found.is_empty() {
        out.push_str("No supported browser found on this PC\n");
    } else {
        out.push_str("Supported browsers on this PC:\n");
        for f in &found {
            let tag = if default
                .as_ref()
                .is_some_and(|d| std::ptr::eq(d.kind, f.kind))
            {
                "  (default for https)"
            } else {
                ""
            };
            out.push_str(&format!("  {:<9} {}{tag}\n", f.kind.name, f.path.display()));
        }
    }
    out.push_str(&format!(
        "Set: {} browser <name|path|auto>. Names: {}",
        crate::ext::brand().program,
        names()
    ));
    out
}

/// The preferences clippy's Firefox (and its kin) start with, in `user.js` of its profile
/// folder: no first-run, welcome, what's-new or privacy-notice pages, no default-browser
/// question, no telemetry or data reporting, no studies, no account (sync) sign-in prompt, no
/// session restore, no quit or close warnings, no new-tab feeds (stories, sponsored sites,
/// weather), accessibility on (UI Automation reads the page through it), the developer tools
/// off (what is typed there runs in the page, signed in) and drawn without the graphics card:
/// on a hidden desktop Firefox's GPU process crashes at each start (Firefox 162: four crash
/// reports, then it draws without it) and a picture it draws with the card is black; drawn in
/// software the window's picture is live there.
pub const GECKO_USER_JS: &str = r#"// written by clippy before each start of its own browser
user_pref("accessibility.force_disabled", 0);
user_pref("app.normandy.api_url", "");
user_pref("app.normandy.enabled", false);
user_pref("app.shield.optoutstudies.enabled", false);
user_pref("breakpad.reportURL", "");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.crashReports.unsubmittedCheck.autoSubmit2", false);
user_pref("browser.disableResetPrompt", true);
user_pref("browser.discovery.enabled", false);
user_pref("browser.messaging-system.whatsNewPanel.enabled", false);
user_pref("browser.newtabpage.activity-stream.feeds.section.topstories", false);
user_pref("browser.newtabpage.activity-stream.feeds.telemetry", false);
user_pref("browser.newtabpage.activity-stream.feeds.topsites", false);
user_pref("browser.newtabpage.activity-stream.feeds.weatherfeed", false);
user_pref("browser.newtabpage.activity-stream.showSponsored", false);
user_pref("browser.newtabpage.activity-stream.showSponsoredTopSites", false);
user_pref("browser.newtabpage.activity-stream.showWeather", false);
user_pref("browser.newtabpage.activity-stream.telemetry", false);
user_pref("browser.newtabpage.enabled", false);
user_pref("browser.ping-centre.telemetry", false);
user_pref("browser.rights.3.shown", true);
user_pref("browser.sessionstore.max_resumed_crashes", 0);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.shell.didSkipDefaultBrowserCheckOnFirstRun", true);
user_pref("browser.shell.skipDefaultBrowserCheckOnFirstRun", true);
user_pref("browser.startup.firstrunSkipsHomepage", true);
user_pref("browser.startup.homepage", "about:blank");
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.startup.page", 0);
user_pref("browser.startup.upgradeDialog.enabled", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.tabs.warnOnCloseOtherTabs", false);
user_pref("browser.topsites.contile.enabled", false);
user_pref("browser.translations.automaticallyPopup", false);
user_pref("browser.uitour.enabled", false);
user_pref("browser.urlbar.autoFill", false);
user_pref("browser.warnOnQuit", false);
user_pref("browser.warnOnQuitShortcut", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("datareporting.policy.firstRunURL", "");
user_pref("default-browser-agent.enabled", false);
user_pref("devtools.chrome.enabled", false);
user_pref("devtools.debugger.remote-enabled", false);
user_pref("devtools.policy.disabled", true);
user_pref("extensions.pocket.enabled", false);
user_pref("gfx.webrender.software", true);
user_pref("identity.fxaccounts.enabled", false);
user_pref("identity.fxaccounts.toolbar.enabled", false);
user_pref("layers.acceleration.disabled", true);
user_pref("layers.gpu-process.enabled", false);
user_pref("messaging-system.rsexperimentloader.enabled", false);
user_pref("startup.homepage_override_url", "");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("termsofuse.bypassNotification", true);
user_pref("toolkit.coverage.endpoint.base", "");
user_pref("toolkit.coverage.opt-out", true);
user_pref("toolkit.startup.max_resumed_crashes", -1);
user_pref("toolkit.telemetry.archive.enabled", false);
user_pref("toolkit.telemetry.bhrPing.enabled", false);
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.firstShutdownPing.enabled", false);
user_pref("toolkit.telemetry.newProfilePing.enabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("toolkit.telemetry.shutdownPingSender.enabled", false);
user_pref("toolkit.telemetry.unified", false);
user_pref("toolkit.telemetry.updatePing.enabled", false);
user_pref("trailhead.firstrun.didSeeAboutWelcome", true);
"#;

/// Make a Gecko browser's profile folder ready for a start: the folder, and [`GECKO_USER_JS`]
/// as its `user.js` (written again when it differs: the browser reads it at every start).
pub fn prepare_gecko(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let f = folder.join("user.js");
    if std::fs::read_to_string(&f).is_ok_and(|t| t == GECKO_USER_JS) {
        return Ok(());
    }
    std::fs::write(&f, GECKO_USER_JS).map_err(|e| format!("{}: {e}", f.display()))
}

/// A Chromium browser's `Preferences` text with what clippy's own browser needs set (pure):
/// None when nothing is to change, or when the text is no JSON object (it is left as it is).
/// - `translate.enabled` false: the browser's "Translate this page?" bubble opened as a window
///   of its own on every page in another language (a shop abroad, a page in two languages), was
///   reported after each press with its controls, and reading it cost an act 3.5 s.
/// - `profile.exit_type` "Normal" (and `exited_cleanly`): a browser clippy had to end came back
///   with a "Restore pages" bubble, a window of its own that held up its next close past the
///   time a close is given, so it was ended again, and so on.
pub fn chromium_prefs(text: Option<&str>) -> Option<String> {
    use serde_json::{Value, json};
    let mut v: Value = match text {
        None => json!({}),
        Some(t) => serde_json::from_str(t).ok()?,
    };
    let want: [(&str, &str, Value); 3] = [
        ("translate", "enabled", json!(false)),
        ("profile", "exit_type", json!("Normal")),
        ("profile", "exited_cleanly", json!(true)),
    ];
    let mut changed = false;
    let o = v.as_object_mut()?;
    for (group, key, value) in want {
        let g = o.entry(group).or_insert_with(|| json!({}));
        let g = g.as_object_mut()?;
        if g.get(key) != Some(&value) {
            g.insert(key.into(), value);
            changed = true;
        }
    }
    changed.then(|| v.to_string())
}

/// Make clippy's own Chromium profile folder ready for a start ([`chromium_prefs`] into
/// `Default\Preferences`, by a whole new file put in place). Only while no browser runs on it:
/// a running one owns the file and writes over it.
pub fn prepare_chromium(folder: &Path) -> Result<(), String> {
    let dir = folder.join("Default");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let f = dir.join("Preferences");
    let had = std::fs::read_to_string(&f).ok();
    let Some(new) = chromium_prefs(had.as_deref()) else {
        return Ok(());
    };
    let tmp = dir.join("Preferences.clippy");
    std::fs::write(&tmp, new).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &f).map_err(|e| format!("{}: {e}", f.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clippy's Chromium browser starts with its Translate and Restore pages bubbles off; the
    /// rest of the browser's own preferences are kept, and text that is no JSON is left alone.
    #[test]
    fn clippys_chromium_profile_has_translate_off_and_keeps_the_rest() {
        let fresh = chromium_prefs(None).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&fresh).unwrap(),
            serde_json::json!({"profile": {"exit_type": "Normal", "exited_cleanly": true},
                "translate": {"enabled": false}})
        );
        let had = r#"{"profile":{"name":"Profile 1","exit_type":"Crashed"},"translate":{"enabled":true,"x":1}}"#;
        let v: serde_json::Value =
            serde_json::from_str(&chromium_prefs(Some(had)).unwrap()).unwrap();
        assert_eq!(v["translate"]["enabled"], false);
        assert_eq!(v["translate"]["x"], 1);
        assert_eq!(v["profile"]["name"], "Profile 1");
        assert_eq!(
            v["profile"]["exit_type"], "Normal",
            "no Restore pages bubble"
        );
        assert_eq!(
            chromium_prefs(Some(&fresh)),
            None,
            "already off: not written"
        );
        assert_eq!(chromium_prefs(Some("not json")), None);
        assert_eq!(chromium_prefs(Some("[1]")), None);
        assert_eq!(chromium_prefs(Some(r#"{"translate":7}"#)), None);
        let dir = std::env::temp_dir().join(format!("clippy-prefs-{}", std::process::id()));
        prepare_chromium(&dir).unwrap();
        let on_disk = std::fs::read_to_string(dir.join("Default").join("Preferences")).unwrap();
        assert_eq!(on_disk, fresh);
        prepare_chromium(&dir).unwrap();
        assert!(!dir.join("Default").join("Preferences.clippy").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every name the setting takes is one kind; a file is known by its name and its product,
    /// and Chrome for Testing (Playwright's) is not Chrome.
    #[test]
    fn a_browser_is_known_by_its_name_its_file_and_its_product() {
        for k in KINDS {
            assert!(std::ptr::eq(by_name(k.name).unwrap(), k), "{}", k.name);
            assert!(std::ptr::eq(by_key(k.key).unwrap(), k), "{}", k.key);
            // every program file of a kind is one the private wall knows as a browser
            for e in k.exes {
                assert_eq!(crate::private::family_of_name(e), Some(k.family), "{e}");
            }
        }
        for (w, want) in [
            ("Edge", "edge"),
            ("msedge", "edge"),
            ("Google Chrome", "chrome"),
            ("opera_gx", "opera-gx"),
            ("OperaGX", "opera-gx"),
            ("FIREFOX", "firefox"),
        ] {
            assert_eq!(by_name(w).map(|k| k.name), Some(want), "{w}");
        }
        assert!(by_name("safari").is_none() && by_name("").is_none());
        assert_eq!(by_key("chrome-1a2b3c4d").map(|k| k.name), Some("chrome"));
        let id = |f: &str, p: Option<&str>| identify(f, p).map(|k| k.name);
        assert_eq!(id("chrome.exe", Some("Google Chrome")), Some("chrome"));
        assert_eq!(
            id("chrome.exe", Some("Google Chrome for Testing")),
            Some("chromium")
        );
        assert_eq!(id("chrome.exe", Some("Chromium")), Some("chromium"));
        assert_eq!(id("chrome.exe", None), Some("chrome"));
        assert_eq!(id("CHROME.EXE", Some("Google Chrome")), Some("chrome"));
        assert_eq!(id("msedge.exe", Some("Microsoft Edge")), Some("edge"));
        assert_eq!(
            id("opera.exe", Some("Opera GX Internet Browser")),
            Some("opera-gx")
        );
        assert_eq!(
            id("opera.exe", Some("Opera Internet Browser")),
            Some("opera")
        );
        assert_eq!(
            id("firefox.exe", Some("Firefox Developer Edition")),
            Some("firefox")
        );
        assert_eq!(id("browser.exe", Some("Yandex")), Some("yandex"));
        // a file named as a browser that is something else
        assert_eq!(id("browser.exe", Some("Some Game Launcher")), None);
        assert_eq!(id("notepad.exe", Some("Microsoft Edge")), None);
        assert_eq!(id("msedgewebview2.exe", None), None);
    }

    /// `auto`: the default for https when supported and there (Firefox too), else Edge, else
    /// the first Chromium one, else the first; a copy chosen by its path that is not the
    /// installed one has a profile of its own.
    #[test]
    fn auto_takes_the_default_then_edge_then_the_first_and_a_copy_has_its_own_profile() {
        let c = |name: &str, path: &str| Choice {
            kind: by_name(name).unwrap(),
            path: PathBuf::from(path),
            key: by_name(name).unwrap().key.into(),
        };
        let edge = c("edge", r"C:\e\msedge.exe");
        let chrome = c("chrome", r"C:\c\chrome.exe");
        let ff = c("firefox", r"C:\f\firefox.exe");
        let all = vec![edge.clone(), chrome.clone()];
        let pick =
            |found: &[Choice], d: Option<&Choice>| auto_of(found, d, false).map(|x| x.kind.name);
        assert_eq!(pick(&all, Some(&chrome)), Some("chrome"));
        assert_eq!(pick(&all, None), Some("edge"));
        // a default that is not there (or not supported): Edge
        assert_eq!(pick(&all, Some(&ff)), Some("edge"));
        assert_eq!(pick(&[chrome.clone(), ff.clone()], None), Some("chrome"));
        assert_eq!(pick(&[], Some(&edge)), None);
        // F6: the owner never chose and clippy's Edge holds their sign-ins: Edge stays
        let keep =
            |found: &[Choice], d: Option<&Choice>| auto_of(found, d, true).map(|x| x.kind.name);
        assert_eq!(keep(&all, Some(&chrome)), Some("edge"));
        assert_eq!(
            keep(std::slice::from_ref(&chrome), Some(&chrome)),
            Some("chrome")
        );
        // Firefox, tried live: auto's when it is the PC's default, or the only browser there;
        // with no default a Chromium one before it; Edge still kept while it holds the sign-ins
        let with_ff = vec![edge.clone(), chrome.clone(), ff.clone()];
        assert_eq!(pick(&with_ff, Some(&ff)), Some("firefox"));
        assert_eq!(
            pick(&[ff.clone(), chrome.clone()], Some(&ff)),
            Some("firefox")
        );
        assert_eq!(pick(&[ff.clone(), chrome.clone()], None), Some("chrome"));
        assert_eq!(pick(std::slice::from_ref(&ff), None), Some("firefox"));
        assert_eq!(keep(&with_ff, Some(&ff)), Some("edge"));
        let k = by_name("chrome").unwrap();
        let inst = Path::new(r"C:\Users\x\AppData\Local\Google\Chrome\Application\chrome.exe");
        assert_eq!(key_for(k, inst, Some(inst)), "chrome");
        let upper = PathBuf::from(inst.to_string_lossy().to_uppercase());
        assert_eq!(key_for(k, &upper, Some(inst)), "chrome");
        let port = Path::new(r"D:\portable\chrome\chrome.exe");
        let own = key_for(k, port, Some(inst));
        assert!(
            own.starts_with("chrome-") && own.len() == "chrome-".len() + 8,
            "{own}"
        );
        assert_eq!(
            own,
            key_for(k, port, None),
            "the same file, the same folder"
        );
        assert_ne!(
            own,
            key_for(k, Path::new(r"D:\other\chrome.exe"), Some(inst))
        );
    }

    #[test]
    fn the_setting_is_auto_unless_it_names_one() {
        assert_eq!(setting_from(None), "auto");
        assert_eq!(setting_from(Some("not json")), "auto");
        assert_eq!(setting_from(Some(r#"{"devtools": false}"#)), "auto");
        assert_eq!(setting_from(Some(r#"{"browser": ""}"#)), "auto");
        assert_eq!(setting_from(Some(r#"{"browser": "chrome"}"#)), "chrome");
        assert_eq!(setting_from(Some(r#"{"browser": 3}"#)), "auto");
        // never chosen and chosen `auto` are told apart (F6: only the first keeps Edge)
        assert_eq!(stored_from(Some(r#"{"devtools": false}"#)), None);
        assert_eq!(
            stored_from(Some(r#"{"browser": "auto"}"#)).as_deref(),
            Some("auto")
        );
    }

    /// F9: an agent's `browser=` takes a name, never a path (a path is the owner's choice);
    /// `auto` and nothing are the owner's setting.
    #[cfg(windows)]
    #[test]
    fn an_agent_names_a_browser_and_never_gives_a_path() {
        for w in [
            r"C:\Temp\chrome.exe",
            r"C:/Temp/chrome.exe",
            r"\\host\share\chrome.exe",
            r"..\chrome.exe",
            "D:chrome.exe",
        ] {
            let e = asked(w).err().unwrap_or_default();
            assert!(e.contains("owner's choice"), "{w}: {e}");
        }
        let e = asked("netscape").err().unwrap_or_default();
        assert!(e.contains("one of edge"), "{e}");
        assert!(matches!(asked("auto"), Ok(None)));
        assert!(matches!(asked(" "), Ok(None)));
        // a name is taken whether its browser is there or not (the answer says which)
        for w in ["edge", "msedge.exe", "Chrome"] {
            match asked(w) {
                Ok(Some(c)) => assert_eq!(c.kind.family, Family::Chromium, "{w}"),
                Ok(None) => panic!("{w}: none"),
                Err(e) => assert!(e.contains("not installed"), "{w}: {e}"),
            }
        }
    }

    /// F8: `launch` gives a browser the profile folder `web` gives the same program: by what
    /// the file is, not what it is called. A program that can't be found keeps its file name.
    #[cfg(windows)]
    #[test]
    fn launch_and_web_give_one_browser_one_folder() {
        for f in found() {
            let path = f.path.display().to_string();
            let exe = f
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            assert_eq!(launch_key(&format!("\"{path}\""), &exe), f.key, "{path}");
            assert_eq!(
                launch_key(&exe, &exe),
                f.key,
                "{exe} by name (App Paths, or the found copy)"
            );
            let web = parse(&path).unwrap();
            assert_eq!(launch_key(&path, &exe), web.key, "{path}");
        }
        assert_eq!(launch_key(r"C:\nowhere\opera.exe", "opera.exe"), "opera");
        assert_eq!(launch_key("browser.exe", "browser.exe"), "browser");
    }

    /// clippy's Firefox starts with no first-run page or terms modal, no telemetry, no studies,
    /// no sync prompt, no session restore, accessibility on and drawn in software (a live
    /// picture on a hidden desktop); the file is written once per change.
    #[test]
    fn a_gecko_profile_gets_its_user_js_before_it_starts() {
        for (pref, value) in [
            ("accessibility.force_disabled", "0"),
            ("browser.aboutwelcome.enabled", "false"),
            ("termsofuse.bypassNotification", "true"),
            ("layers.acceleration.disabled", "true"),
            ("layers.gpu-process.enabled", "false"),
            ("browser.startup.homepage_override.mstone", "\"ignore\""),
            ("browser.shell.checkDefaultBrowser", "false"),
            ("datareporting.policy.dataSubmissionEnabled", "false"),
            ("datareporting.healthreport.uploadEnabled", "false"),
            ("toolkit.telemetry.enabled", "false"),
            ("app.shield.optoutstudies.enabled", "false"),
            ("app.normandy.enabled", "false"),
            ("identity.fxaccounts.enabled", "false"),
            ("browser.sessionstore.resume_from_crash", "false"),
            ("browser.startup.page", "0"),
            ("devtools.policy.disabled", "true"),
        ] {
            let line = format!("user_pref(\"{pref}\", {value});");
            assert!(GECKO_USER_JS.lines().any(|l| l == line), "{line}");
        }
        // one line per pref, each a user_pref call (Firefox stops reading at a broken line)
        let mut seen = std::collections::HashSet::new();
        for l in GECKO_USER_JS.lines().skip(1) {
            assert!(l.starts_with("user_pref(\"") && l.ends_with(");"), "{l}");
            let name = l.split('"').nth(1).unwrap();
            assert!(seen.insert(name), "twice: {name}");
        }
        let dir = std::env::temp_dir().join(format!("clippy-userjs-{}", std::process::id()));
        let folder = dir.join("browser-firefox");
        prepare_gecko(&folder).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("user.js")).unwrap(),
            GECKO_USER_JS
        );
        std::fs::write(folder.join("user.js"), "user_pref(\"x\", 1);").unwrap();
        prepare_gecko(&folder).unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join("user.js")).unwrap(),
            GECKO_USER_JS
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finding the browsers reads the registry and looks for files: fast, and each one found is
    /// a file of the kind it is listed as.
    #[cfg(windows)]
    #[test]
    fn finding_the_browsers_is_fast_and_each_is_its_kind() {
        let t0 = std::time::Instant::now();
        let found = found();
        let took = t0.elapsed();
        assert!(took < std::time::Duration::from_secs(2), "{took:?}");
        for f in &found {
            assert!(f.path.is_file(), "{}", f.path.display());
            assert!(std::ptr::eq(kind_of_file(&f.path).unwrap(), f.kind));
        }
        let _ = default_choice();
        eprintln!(
            "browsers found in {} ms: {}",
            took.as_millis(),
            found
                .iter()
                .map(|f| format!("{} {}", f.kind.name, f.path.display()))
                .collect::<Vec<_>>()
                .join("; ")
        );
    }
}
