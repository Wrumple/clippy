//! `<program> doctor`: whether this PC has what the tools need, one line each (`ok` / `warn` /
//! `fail` and what to do). It opens nothing on the owner's screen: the hidden-desktop and UI
//! Automation checks make a desktop of their own with one window that is never shown (Windows
//! removes that desktop as the process ends). Exit code 0 when nothing failed.

use crate::ext::brand;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

/// One check's verdict: what was looked at, and what was found (with what to do when it is not
/// ok).
#[derive(Debug, PartialEq)]
pub struct Check {
    pub status: Status,
    pub name: &'static str,
    pub text: String,
}

impl Check {
    pub fn ok(name: &'static str, text: impl Into<String>) -> Check {
        Check {
            status: Status::Ok,
            name,
            text: text.into(),
        }
    }
    pub fn warn(name: &'static str, text: impl Into<String>) -> Check {
        Check {
            status: Status::Warn,
            name,
            text: text.into(),
        }
    }
    pub fn fail(name: &'static str, text: impl Into<String>) -> Check {
        Check {
            status: Status::Fail,
            name,
            text: text.into(),
        }
    }

    /// The check as `doctor` prints it: status, what, verdict.
    pub fn line(&self) -> String {
        let s = match self.status {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "fail",
        };
        format!("{s:<5} {:<14} {}", self.name, self.text)
    }
}

/// The exit code of a run: 1 when a check failed, else 0 (warnings pass).
pub fn exit_code(checks: &[Check]) -> i32 {
    i32::from(checks.iter().any(|c| c.status == Status::Fail))
}

/// The Windows check: hidden desktops and Windows' capture need Windows 10 2004 (build 19041);
/// an app's own sound in a recording needs Windows 11 (build 22000) (pure).
pub fn windows_verdict(build: u32) -> Check {
    const NAME: &str = "windows";
    let name = if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    if build < 19041 {
        Check::fail(
            NAME,
            format!(
                "{name} build {build}: needs Windows 10 2004 (build 19041) or later: update Windows"
            ),
        )
    } else if build < 22000 {
        Check::warn(
            NAME,
            format!(
                "{name} build {build}: record sound=true needs Windows 11 (everything else works)"
            ),
        )
    } else {
        Check::ok(NAME, format!("{name} build {build}"))
    }
}

/// A path as compared: quotes, a `\\?\` prefix and case gone, `/` as `\` (pure).
fn norm(p: &str) -> String {
    let p = p.trim().trim_matches('"');
    let p = p.strip_prefix(r"\\?\").unwrap_or(p);
    p.replace('/', "\\").to_ascii_lowercase()
}

/// The verdict on one MCP client (pure): `present` it is set up for this user; `command` what its
/// `clippy` entry runs (resolved to a full path where it exists); `me` this program and
/// `installed` where `install` puts it (both resolved); `exists` whether `command` is a file.
pub fn client_verdict(
    client: &'static str,
    present: bool,
    command: Option<&str>,
    me: &str,
    installed: &str,
    exists: bool,
) -> Check {
    let p = brand().program;
    if !present {
        return Check::ok(client, "not set up for this user (nothing to register)");
    }
    let Some(cmd) = command else {
        return Check::warn(
            client,
            format!("clippy is not registered: run `{p} install`"),
        );
    };
    let (c, me_n) = (norm(cmd), norm(me));
    if c == me_n {
        return Check::ok(client, format!("registered: {cmd} (this program)"));
    }
    if crate::install::other_program(cmd) {
        let gone = if exists { "" } else { " (not on this PC)" };
        return Check::warn(
            client,
            format!(
                "the server clippy runs {cmd}{gone}, another program: `{p} install --replace` takes its place"
            ),
        );
    }
    if !exists {
        return Check::fail(
            client,
            format!("registered program is missing ({cmd}): run `{p} install`"),
        );
    }
    if c == norm(installed) {
        return Check::warn(
            client,
            format!(
                "registered: {cmd}, the installed copy, not this program: `{me} install` updates it"
            ),
        );
    }
    Check::warn(
        client,
        format!(
            "registered: {cmd}, another copy of {}: `{me} install` registers this one",
            brand().exe()
        ),
    )
}

/// Every check, in order, printed as it is made. `home` / `local`: the folders `install` uses.
#[cfg(windows)]
pub fn run(home: &Path, local: &Path) -> i32 {
    let t0 = std::time::Instant::now();
    let mut checks = Vec::new();
    let mut put = |c: Check| {
        println!("{}", c.line());
        checks.push(c);
    };
    put(windows_verdict(os::build()));
    let (desk, uia) = os::desktop_and_uia();
    put(desk);
    put(uia);
    put(os::ocr());
    put(os::browser());
    put(os::helper());
    put(os::encoder());
    put(settings());
    put(devtools());
    let me = std::env::current_exe().ok();
    // a full path as a person writes it (canonicalize gives `\\?\C:\...`)
    let resolve = |p: &Path| {
        let s = std::fs::canonicalize(p)
            .map_or_else(|_| p.display().to_string(), |c| c.display().to_string());
        s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s)
    };
    let me_s = me.as_deref().map(resolve).unwrap_or_default();
    let installed = resolve(&crate::install::installed(local));
    for c in crate::install::clients(home) {
        let (cmd, exists) = match c.command.as_deref() {
            Some(cmd) => {
                let path = Path::new(cmd.trim().trim_matches('"'));
                (Some(resolve(path)), path.is_file())
            }
            None => (None, false),
        };
        put(client_verdict(
            c.name,
            c.present,
            cmd.as_deref(),
            &me_s,
            &installed,
            exists,
        ));
    }
    let n = |s: Status| checks.iter().filter(|c| c.status == s).count();
    println!(
        "{} ok, {} warn, {} fail ({:.2} s)",
        n(Status::Ok),
        n(Status::Warn),
        n(Status::Fail),
        t0.elapsed().as_secs_f64()
    );
    exit_code(&checks)
}

/// Where settings live and the Headless apps switch.
#[cfg(windows)]
fn settings() -> Check {
    use crate::desktop;
    const NAME: &str = "settings";
    let p = brand().program;
    let Some(dir) = desktop::settings_dir() else {
        return Check::fail(
            NAME,
            "LOCALAPPDATA is not set: tools can't keep settings or the browser profile",
        );
    };
    if desktop::headless_enabled() {
        return Check::ok(NAME, format!("{}: Headless apps on", dir.display()));
    }
    let by = desktop::headless_off_by().unwrap_or_else(|| brand().env("HEADLESS"));
    Check::warn(
        NAME,
        format!(
            "{}: Headless apps off (by {by}): a call that names no desktop acts on the owner's screen. `{p} headless on` turns it on",
            dir.display()
        ),
    )
}

/// The DevTools setting: whether clippy's browser is started with a DevTools port.
#[cfg(windows)]
fn devtools() -> Check {
    let p = brand().program;
    if crate::desktop::devtools_enabled() {
        Check::ok(
            "devtools",
            format!(
                "on: clippy's browser gets a DevTools port on 127.0.0.1 (live page pictures on the hidden desktop); any program on this PC can use it while the browser runs. `{p} devtools off` starts it with none"
            ),
        )
    } else {
        Check::ok(
            "devtools",
            format!(
                "off: clippy's browser gets no DevTools port; a picture of its page on the hidden desktop is a still. `{p} devtools on` turns it on"
            ),
        )
    }
}

/// What asks Windows (also what `testkit::has` asks before a test that needs it).
#[cfg(windows)]
pub(crate) mod os {
    use super::Check;
    use crate::ext::brand;
    use windows::core::{PCSTR, PCWSTR};

    /// Windows' build number (RtlGetVersion: not shimmed as GetVersionEx is).
    pub fn build() -> u32 {
        use windows::Wdk::System::SystemServices::RtlGetVersion;
        use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
        let mut v = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: a sized struct this function owns.
        let _ = unsafe { RtlGetVersion(&mut v) };
        v.dwBuildNumber
    }

    /// A desktop of the doctor's own with one window never shown: is it made, is the window
    /// listed on it, does UI Automation read it. Bounded at 5 s.
    pub fn desktop_and_uia() -> (Check, Check) {
        use std::sync::mpsc;
        const DESK: &str = "hidden desktop";
        const UIA: &str = "UI Automation";
        let name = format!("{}-doctor-{}", brand().desktop, std::process::id());
        let title = format!("{} doctor", brand().program);
        let (tx, rx) = mpsc::channel();
        let (n2, t2) = (name.clone(), title.clone());
        let spawned = std::thread::Builder::new()
            .name("doctor-desktop".into())
            .spawn(move || {
                let _ = tx.send(on_desktop(&n2, &t2));
            });
        let Ok(thread) = spawned else {
            return (
                Check::fail(DESK, "could not start a thread for it"),
                Check::fail(UIA, "not checked"),
            );
        };
        let got = rx.recv_timeout(std::time::Duration::from_secs(5));
        if got.is_ok() {
            // it has answered: it ends now, and its desktop with it
            let _ = thread.join();
        }
        match got {
            Ok((Ok(()), uia)) => (
                Check::ok(DESK, "made one, a window listed on it"),
                match uia {
                    Ok(read) if read == title => {
                        Check::ok(UIA, "answers (read a window on the hidden desktop)")
                    }
                    Ok(read) => {
                        Check::warn(UIA, format!("answers, but read {read:?} for {title:?}"))
                    }
                    Err(e) => Check::fail(
                        UIA,
                        format!("{e}: ui_tree, find_elements and act won't work"),
                    ),
                },
            ),
            Ok((Err(e), _)) => (
                Check::fail(
                    DESK,
                    format!("{e}: tools can only work on the owner's screen (desktop=real)"),
                ),
                Check::fail(UIA, "not checked (no hidden desktop)"),
            ),
            Err(_) => (
                Check::fail(DESK, "no answer within 5 s"),
                Check::fail(UIA, "no answer within 5 s"),
            ),
        }
    }

    /// On a fresh thread: the desktop made and entered, a window made (never shown), listed,
    /// read by UI Automation, then both closed.
    fn on_desktop(name: &str, title: &str) -> (Result<(), String>, Result<String, String>) {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
        };
        // SAFETY: COM for this thread, as the server's threads have it.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let desk = match crate::desktop::Desk::create(name) {
            Ok(d) => d,
            Err(e) => return (Err(e), Err("not checked".into())),
        };
        if let Err(e) = desk.enter() {
            return (Err(e), Err("not checked".into()));
        }
        let t = crate::util::wide(title);
        // SAFETY: a system class, a NUL-terminated title; the window is this thread's and never
        // shown (no WS_VISIBLE), destroyed below.
        let h = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                windows::core::w!("Static"),
                PCWSTR(t.as_ptr()),
                WS_POPUP,
                0,
                0,
                200,
                100,
                None,
                None,
                None,
                None,
            )
        };
        let h = match h {
            Ok(h) => h,
            Err(e) => {
                return (
                    Err(format!("a window on it: {}", e.message())),
                    Err("not checked".into()),
                );
            }
        };
        let listed = crate::win::windows_of(name).contains(&(h.0 as isize));
        let read = || {
            crate::uia::Uia::new().and_then(|u| {
                let el = u.window(h)?;
                // SAFETY: a UIA read bounded by the timeouts Uia sets.
                unsafe { el.CurrentName() }
                    .map(|n| n.to_string())
                    .map_err(|e| e.message())
            })
        };
        // a client's first read on a desktop just made can answer 0x80004005 while another
        // client starts on another fresh desktop: asked again a moment later, it reads
        let uia = read().or_else(|_| {
            std::thread::sleep(std::time::Duration::from_millis(150));
            read()
        });
        // SAFETY: the window this thread made.
        unsafe {
            let _ = DestroyWindow(h);
        }
        drop(desk);
        let made = if listed {
            Ok(())
        } else {
            Err("made one, but its window isn't listed on it".to_string())
        };
        (made, uia)
    }

    /// Windows OCR's languages.
    pub fn ocr() -> Check {
        use windows::Media::Ocr::OcrEngine;
        const NAME: &str = "OCR";
        let langs: Result<Vec<String>, String> = (|| {
            let v = OcrEngine::AvailableRecognizerLanguages().map_err(|e| e.message())?;
            let n = v.Size().map_err(|e| e.message())?;
            (0..n)
                .map(|i| {
                    v.GetAt(i)
                        .and_then(|l| l.LanguageTag())
                        .map(|t| t.to_string())
                        .map_err(|e| e.message())
                })
                .collect()
        })();
        match langs {
            Ok(l) if l.is_empty() => Check::warn(
                NAME,
                "no language installed: ocr can't read. Settings > Time & language > Language & region: add a language with Optical character recognition",
            ),
            Ok(l) => Check::ok(NAME, l.join(", ")),
            Err(e) => Check::warn(
                NAME,
                format!("Windows OCR didn't answer ({e}): ocr can't read"),
            ),
        }
    }

    /// The browser `web` starts (Edge): where Windows finds it.
    pub fn browser() -> Check {
        const NAME: &str = "browser";
        const EXE: &str = "msedge.exe";
        let found = crate::desktop::app_paths_line(EXE)
            .map(|l| {
                crate::desktop::split_program(&l)
                    .0
                    .trim_matches('"')
                    .to_string()
            })
            .or_else(|| search_path(EXE));
        match found {
            Some(p) if std::path::Path::new(&p).is_file() => {
                Check::ok(NAME, format!("Edge (web uses it): {p}"))
            }
            Some(p) => Check::warn(
                NAME,
                format!(
                    "Windows names {p} for Edge, but there is no such file: install Microsoft Edge (web uses it)"
                ),
            ),
            None => Check::warn(
                NAME,
                "Microsoft Edge not found: web needs it (install Edge); the other tools work",
            ),
        }
    }

    /// Where `SearchPath` finds a program (the folders CreateProcess looks in).
    fn search_path(name: &str) -> Option<String> {
        let n = crate::util::wide(name);
        let mut buf = vec![0u16; 1024];
        // SAFETY: a NUL-terminated name and a buffer of the length given.
        let len = unsafe {
            windows::Win32::Storage::FileSystem::SearchPathW(
                PCWSTR::null(),
                PCWSTR(n.as_ptr()),
                PCWSTR::null(),
                Some(&mut buf),
                None,
            )
        } as usize;
        (len > 0 && len < buf.len()).then(|| String::from_utf16_lossy(&buf[..len]))
    }

    /// The ghost apps' helper beside the program: there, loads, has its entry point. Its
    /// DllMain is the runtime's own (nothing of the helper runs on load); it is freed at once.
    pub fn helper() -> Check {
        use windows::Win32::Foundation::FreeLibrary;
        use windows::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            LoadLibraryExW,
        };
        const NAME: &str = "helper DLL";
        const FILE: &str = "clippy_ghost.dll";
        let Some(path) = std::env::current_exe().ok().map(|e| e.with_file_name(FILE)) else {
            return Check::warn(NAME, "can't find this program's folder");
        };
        if !path.is_file() {
            return Check::warn(
                NAME,
                format!(
                    "{FILE} is not beside {}: a ghost app's windows are hidden from outside only, a moment after they show. Put it in {}",
                    brand().exe(),
                    path.parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                ),
            );
        }
        let w = crate::util::wide(&path.display().to_string());
        // SAFETY: a full path; the module is freed below and nothing of it is kept.
        unsafe {
            match LoadLibraryExW(
                PCWSTR(w.as_ptr()),
                None,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            ) {
                Ok(m) => {
                    let entry =
                        GetProcAddress(m, PCSTR(c"clippy_ghost_event".as_ptr().cast())).is_some();
                    let _ = FreeLibrary(m);
                    if entry {
                        Check::ok(NAME, format!("{} loads", path.display()))
                    } else {
                        Check::fail(
                            NAME,
                            format!(
                                "{} loads but isn't clippy's helper: rebuild it (clippy-ghost)",
                                path.display()
                            ),
                        )
                    }
                }
                Err(e) => Check::fail(
                    NAME,
                    format!(
                        "{} doesn't load ({}): rebuild it (clippy-ghost) for this machine",
                        path.display(),
                        e.message()
                    ),
                ),
            }
        }
    }

    /// The H.264 encoders Media Foundation offers: hardware first.
    pub fn encoder() -> Check {
        use windows::Win32::Media::MediaFoundation::{
            MFT_ENUM_FLAG_ASYNCMFT, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
            MFT_ENUM_FLAG_SYNCMFT,
        };
        const NAME: &str = "H.264 encoder";
        if crate::media::mf_present().is_err() {
            return Check::warn(NAME, crate::media::NO_MF);
        }
        let hw = encoders(MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER);
        if let Some(n) = hw.first() {
            return Check::ok(NAME, format!("hardware: {n}"));
        }
        let sw =
            encoders(MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER);
        match sw.first() {
            Some(n) => Check::ok(
                NAME,
                format!("software: {n} (no hardware encoder: recording takes more CPU)"),
            ),
            None => Check::fail(
                NAME,
                "none: record can't make a video. On a Windows N edition install the Media Feature Pack",
            ),
        }
    }

    /// The friendly names of the video encoders to H.264 that `flags` lists.
    fn encoders(flags: windows::Win32::Media::MediaFoundation::MFT_ENUM_FLAG) -> Vec<String> {
        use windows::Win32::Media::MediaFoundation::{
            IMFActivate, MFMediaType_Video, MFT_CATEGORY_VIDEO_ENCODER,
            MFT_FRIENDLY_NAME_Attribute, MFT_REGISTER_TYPE_INFO, MFTEnumEx, MFVideoFormat_H264,
        };
        use windows::Win32::System::Com::CoTaskMemFree;
        let out = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut arr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        let mut names = Vec::new();
        // SAFETY: MFTEnumEx hands back an array of `n` activation objects allocated with
        // CoTaskMemAlloc: each is taken (and released as it drops), then the array is freed.
        unsafe {
            if MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                flags,
                None,
                Some(&out),
                &mut arr,
                &mut n,
            )
            .is_err()
                || arr.is_null()
            {
                return names;
            }
            for a in std::slice::from_raw_parts_mut(arr, n as usize) {
                let Some(act) = a.take() else { continue };
                let mut s = windows::core::PWSTR::null();
                let mut len = 0u32;
                if act
                    .GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut s, &mut len)
                    .is_ok()
                    && !s.is_null()
                {
                    names.push(s.to_string().unwrap_or_default());
                    CoTaskMemFree(Some(s.0 as *const _));
                } else {
                    names.push("(unnamed)".into());
                }
            }
            CoTaskMemFree(Some(arr as *const _));
        }
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_build_decides_ok_warn_or_fail() {
        assert_eq!(windows_verdict(18363).status, Status::Fail);
        let w = windows_verdict(19045);
        assert_eq!(w.status, Status::Warn);
        assert!(
            w.text.contains("Windows 10") && w.text.contains("Windows 11"),
            "{w:?}"
        );
        let ok = windows_verdict(26100);
        assert_eq!(
            (ok.status, ok.text.as_str()),
            (Status::Ok, "Windows 11 build 26100")
        );
    }

    #[test]
    fn a_line_is_status_name_and_verdict_and_only_a_fail_fails_the_run() {
        let l = Check::warn("browser", "Edge not found").line();
        assert_eq!(l, "warn  browser        Edge not found");
        assert_eq!(exit_code(&[Check::ok("a", ""), Check::warn("b", "")]), 0);
        assert_eq!(exit_code(&[Check::ok("a", ""), Check::fail("b", "")]), 1);
    }

    /// A client's entry: this program, the installed copy, another copy, a missing file,
    /// another program, none, no client.
    #[test]
    fn a_client_entry_is_judged_against_this_program() {
        let exe = brand().exe();
        let me = format!(r"C:\build\{exe}");
        let inst = format!(r"C:\Users\x\AppData\Local\X\bin\{exe}");
        let v = |present, cmd: Option<&str>, exists| {
            client_verdict("Codex", present, cmd, &me, &inst, exists)
        };
        assert_eq!(v(false, None, false).status, Status::Ok);
        let none = v(true, None, false);
        assert!(
            none.status == Status::Warn && none.text.contains("install"),
            "{none:?}"
        );
        // the same program, spelled with other case, slashes or quotes
        let same = v(true, Some(&format!("\"c:/BUILD/{exe}\"")), true);
        assert_eq!(same.status, Status::Ok, "{same:?}");
        let missing = v(true, Some(&format!(r"C:\gone\{exe}")), false);
        assert_eq!(missing.status, Status::Fail, "{missing:?}");
        // another program's, gone or not: install leaves it unless --replace
        let theirs_gone = v(true, Some(r"C:\gone\x.exe"), false);
        assert!(
            theirs_gone.status == Status::Warn && theirs_gone.text.contains("install --replace"),
            "{theirs_gone:?}"
        );
        let installed = v(true, Some(&inst), true);
        assert!(
            installed.status == Status::Warn && installed.text.contains("installed copy"),
            "{installed:?}"
        );
        let other_copy = v(true, Some(&format!(r"D:\old\{exe}")), true);
        assert!(
            other_copy.status == Status::Warn && other_copy.text.contains("another copy"),
            "{other_copy:?}"
        );
        let other = v(true, Some(r"C:\tools\telescope.exe"), true);
        assert!(
            other.status == Status::Warn && other.text.contains("`clippy install --replace`"),
            "{other:?}"
        );
    }

    /// The hidden-desktop and UI Automation checks answer quickly, on a desktop of their own
    /// (Windows takes that desktop away as the process ends: it stays while the process that
    /// used it lives, whatever handles are closed).
    #[cfg(windows)]
    #[test]
    fn the_desktop_and_ui_automation_checks_answer_quickly() {
        let _one = crate::live_test::serial();
        crate::util::process_setup();
        let t0 = std::time::Instant::now();
        let (desk, uia) = os::desktop_and_uia();
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            t0.elapsed()
        );
        if desk.status != Status::Ok {
            eprintln!(
                "skipped: no hidden desktop can be made here ({})",
                desk.text
            );
            return;
        }
        assert_eq!(uia.status, Status::Ok, "{uia:?}");
    }

    /// The other checks ask Windows only: each answers, ok or not, without failing the run on
    /// a PC that merely lacks a part (no OCR language, no Edge: a warning).
    #[cfg(windows)]
    #[test]
    fn the_windows_checks_answer() {
        use crate::testkit::{Need, has};
        crate::util::process_setup();
        let t0 = std::time::Instant::now();
        let mut checks = vec![os::helper()];
        // a PC without them answers warn, as it should: the rest is checked all the same
        if has(Need::Ocr, "the_windows_checks_answer (OCR)") {
            checks.push(os::ocr());
        }
        if has(Need::Browser, "the_windows_checks_answer (browser)") {
            checks.push(os::browser());
        }
        for c in checks {
            assert_ne!(c.status, Status::Fail, "{c:?}");
            assert!(!c.text.is_empty());
        }
        let e = os::encoder();
        assert!(!e.text.is_empty(), "{e:?}");
        assert!(os::build() > 0);
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            t0.elapsed()
        );
    }
}
