//! `launch` and `apps`, ghost apps, the screen saver, and ending an app's process tree.

use super::*;
use crate::capture;
use crate::private;
use crate::win::{self, Win};
use std::time::Duration;

/// `root` and the processes it started, each with its birth time, from one process
/// snapshot. A child is taken only when it was born no earlier than its parent: Windows
/// reuses pids, so a long-running process whose parent is gone can show a parent pid that
/// now belongs to the app being ended (as built, every process with a matching parent pid
/// was ended: the owner's own programs, private ones included). A private process is never
/// in the list, nor anything under it; a process whose birth can't be read isn't either.
pub fn tree_of(
    root: u32,
    procs: &[private::Proc],
    born: &mut dyn FnMut(u32) -> u64,
    is_private: &dyn Fn(u32) -> bool,
) -> Vec<(u32, u64)> {
    let rb = born(root);
    if rb == 0 || is_private(root) {
        return Vec::new();
    }
    let mut out = vec![(root, rb)];
    let mut i = 0;
    while i < out.len() {
        let (p, pb) = out[i];
        for c in procs {
            if c.ppid != p
                || c.pid == p
                || out.iter().any(|(x, _)| *x == c.pid)
                || is_private(c.pid)
            {
                continue;
            }
            let cb = born(c.pid);
            if cb != 0 && cb >= pb {
                out.push((c.pid, cb));
            }
        }
        i += 1;
    }
    out
}

/// The owner's screen behind a screen saver: no input or screen copy reaches the desktop
/// under one, and a Chromium window (Steam, Discord) drops its controls. A saver that
/// doesn't lock the PC is ended, as a mouse move would: WM_CLOSE to its windows, else its
/// `.scr` program (never a private process). One that locks is left for the owner. The note
/// for the answer when a saver was up.
pub fn end_open_saver() -> Option<String> {
    if win::session_state() != "screen saver" {
        return None;
    }
    if win::saver_locks() {
        return Some(
            "A screen saver is up and this PC locks when it ends: left for the owner".into(),
        );
    }
    const ENDED: &str = "Ended the screen saver (it doesn't lock this PC)";
    if win::close_saver_windows() && win::wait_desktop(3000) {
        return Some(ENDED.into());
    }
    let p = private::scan();
    let ended = private::snapshot()
        .into_iter()
        .filter(|x| x.name.to_ascii_lowercase().ends_with(".scr") && !p.has(x.pid))
        .filter(|x| terminate((x.pid, private::created(x.pid))))
        .count();
    if ended > 0 && win::wait_desktop(3000) {
        return Some(ENDED.into());
    }
    Some("A screen saver is up and did not end".into())
}

/// End one process of a [`tree_of`] list: only if the process behind the pid is still the
/// one born then (checked on the very handle that ends it).
pub fn terminate((pid, born): (u32, u64)) -> bool {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
    };
    // SAFETY: a handle opened to read its times and end it, closed at once.
    unsafe {
        match OpenProcess(
            PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) {
            Ok(h) => {
                let ok =
                    born != 0 && private::created_of(h) == born && TerminateProcess(h, 1).is_ok();
                let _ = windows::Win32::Foundation::CloseHandle(h);
                ok
            }
            Err(_) => false,
        }
    }
}

/// End an app's processes (`pid`, alive now, and what it started), never a private one.
fn end_tree(pid: u32, procs: &[private::Proc], p: &private::Private) -> usize {
    tree_of(pid, procs, &mut private::created, &|x| {
        p.has(x) || p.granted.contains(&x)
    })
    .into_iter()
    .filter(|m| terminate(*m))
    .count()
}

const GHOST_HINT_SHORT: &str =
    "an app that has no picture here runs as a ghost app with launch ... desktop=ghost";

/// The libraries an app that draws with the graphics card loads.
const GPU_LIBS: &[&str] = &[
    "d3d9.dll",
    "d3d11.dll",
    "d3d12.dll",
    "dxgi.dll",
    "opengl32.dll",
    "vulkan-1.dll",
];

/// Whether a module list names a graphics-card library.
fn names_gpu(modules: &[String]) -> bool {
    modules
        .iter()
        .any(|m| GPU_LIBS.iter().any(|g| m.eq_ignore_ascii_case(g)))
}

/// Whether process `pid` has loaded a graphics-card library (false when it can't be read).
fn loads_gpu(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, HMODULE};
    use windows::Win32::System::ProcessStatus::{
        EnumProcessModulesEx, GetModuleBaseNameW, LIST_MODULES_ALL,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    };
    // SAFETY: a handle opened to list the modules, closed here; buffers of the sizes given.
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) else {
            return false;
        };
        let mut mods = vec![HMODULE::default(); 1024];
        let mut need = 0u32;
        let ok = EnumProcessModulesEx(
            h,
            mods.as_mut_ptr(),
            (mods.len() * size_of::<HMODULE>()) as u32,
            &mut need,
            LIST_MODULES_ALL,
        )
        .is_ok();
        let mut names = Vec::new();
        if ok {
            let n = (need as usize / size_of::<HMODULE>()).min(mods.len());
            let mut buf = [0u16; 260];
            for m in &mods[..n] {
                let len = GetModuleBaseNameW(h, Some(*m), &mut buf) as usize;
                if len > 0 {
                    names.push(String::from_utf16_lossy(&buf[..len]));
                }
            }
        }
        let _ = CloseHandle(h);
        names_gpu(&names)
    }
}

/// What one look at a new window's picture saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Black,
    /// One colour (a slicer's OpenGL window is a white page).
    Blank,
    /// Anything else, or no picture to be had: the window is kept as it is.
    Picture,
}

/// Two looks at a new window, `pause` apart -> (black looks, blank looks). Only no picture at
/// BOTH looks changes anything ([`no_picture`]), so a picture at the first look ends it there:
/// as built every launch waited 700 ms for a second look at a window that had drawn already.
fn two_looks(pause: impl FnOnce(), mut look: impl FnMut() -> Look) -> (u32, u32) {
    let count = |l: Look| (u32::from(l == Look::Black), u32::from(l == Look::Blank));
    let first = look();
    if first == Look::Picture {
        return (0, 0);
    }
    pause();
    let (a, b) = (count(first), count(look()));
    (a.0 + b.0, a.1 + b.1)
}

/// What a launch does with a window that showed no picture at both looks.
#[derive(Debug, PartialEq, Eq)]
enum NoPicture {
    /// It has a picture (or showed one at a look): nothing.
    Keep,
    /// No picture, and the app loads no graphics-card library: left running, with a hint.
    Hint,
    /// No picture from an app that draws with the graphics card: started again as a ghost.
    Ghost,
    /// Black, the AI session is ready: started again there.
    Session,
    /// Black, and it stays: said why and what to do.
    BlackNote,
}

/// [`NoPicture`] for `black` and `blank` looks out of two; `gpu` is read only when it matters.
fn no_picture(
    black: u32,
    blank: u32,
    fallback: bool,
    gpu: impl FnOnce() -> bool,
    session_ready: bool,
) -> NoPicture {
    if black + blank == 2 && fallback {
        if !gpu() {
            return NoPicture::Hint;
        }
        if blank > 0 || !session_ready {
            return NoPicture::Ghost;
        }
    }
    if black == 2 {
        return if !fallback || !session_ready {
            NoPicture::BlackNote
        } else {
            NoPicture::Session
        };
    }
    NoPicture::Keep
}

/// How long a launch waits for a window other than the console of a console program.
const CONSOLE_ALONE: Duration = Duration::from_millis(1500);

/// The processes of a launched app's tree now (nothing once it has gone).
fn launched_tree(pid: u32, born: u64, procs: &[private::Proc]) -> Vec<u32> {
    if private::created(pid) != born {
        return Vec::new();
    }
    tree_of(pid, procs, &mut private::created, &|_| false)
        .into_iter()
        .map(|(p, _)| p)
        .collect()
}

/// What a window that opened after a launch is to it.
#[derive(Debug, PartialEq, Eq)]
enum Adopt {
    /// The launched app's.
    Yes,
    /// A new process's, born after the launched one ended, of another program: maybe another
    /// agent's app on the same desktop. Said, never taken (it would be ended with this app).
    Stranger,
    /// Not the launch's.
    No,
}

/// Whether a window that opened after a launch is the launched app's: a process of its tree
/// (`ours`), or, once the launched process has ended, one born after it OF THE SAME PROGRAM
/// (`owner_image` is `launched_image`: a program that keeps one instance, or a Store app's
/// stub, hands over to a new copy of itself: `notepad.exe` -> `Notepad.exe`). Never a process
/// that was there before: as built the first new titled window of ANY process was taken (another
/// agent's app, a dialog of the owner's own program), and then any process born after the stub.
fn adopts(
    ours: &[u32],
    pid: u32,
    born: u64,
    owner: u32,
    owner_image: &str,
    launched_image: &str,
    created: &mut dyn FnMut(u32) -> u64,
) -> Adopt {
    if ours.contains(&owner) {
        return Adopt::Yes;
    }
    let ended = created(pid) != born;
    let b = created(owner);
    if !(ended && b != 0 && b >= born) {
        return Adopt::No;
    }
    if !launched_image.is_empty() && owner_image.eq_ignore_ascii_case(launched_image) {
        Adopt::Yes
    } else {
        Adopt::Stranger
    }
}

/// [`launch_line`], with a browser named plainly given a profile folder of clippy's own
/// (`<settings folder>\\browser-<name>`) and its agent switches first.
pub fn launch(ctx: &mut Ctx, a: &Value) -> R {
    let given = arg_str(a, "command").unwrap_or("").trim().to_string();
    // a folder of its own, never the shared browser's (`web`: it has the sign-ins)
    let (prog, _) = crate::desktop::split_program(&given);
    let folder = |exe: &str| crate::web::launch_folder(&crate::browser::launch_key(prog, exe));
    // the DevTools port (loopback) only while the owner's setting allows it: it is there for
    // the page's live picture on the hidden desktop, and any program of this PC can use it
    let devtools = crate::desktop::devtools_enabled();
    let port = crate::web::devtools_port(devtools);
    let (line, gecko) = match private::agent_browser_line(&given, &folder, port) {
        Some(l) => (l, false),
        None => match private::gecko_browser_line(&given, &folder) {
            Some(l) => (l, true),
            None => return launch_line(ctx, a, true),
        },
    };
    if gecko && let Some(f) = private::profile_folder(private::Family::Gecko, &line) {
        if crate::web::runs_on(&f) {
            return Err(crate::web::GECKO_RUNNING.into());
        }
        crate::browser::prepare_gecko(std::path::Path::new(&f))?;
    }
    if !gecko
        && let Some(f) = private::profile_folder(private::Family::Chromium, &line)
        && !crate::web::runs_on(&f)
    {
        // (best effort: a profile that can't be prepared still starts, with its bubbles)
        let _ = crate::browser::prepare_chromium(std::path::Path::new(&f));
    }
    let line = crate::web::with_test_switch(line);
    let mut a2 = a.clone();
    a2["command"] = json!(line);
    let mut r = launch_line(ctx, &a2, true)?;
    if let Some(Part::Text(t)) = r.parts.first_mut() {
        t.push_str("\nOn a profile folder of its own (no sign-ins in it: a site the owner signed in to is web action=open), with the switches an agent's browser needs");
        if !devtools && !gecko {
            t.push_str(&format!(
                "\nNo DevTools port ({} devtools is off): a picture of its page here is a still; ui_tree, act and web read and drive it live",
                brand().program
            ));
        }
    }
    Ok(r)
}

/// Start clippy's own browser for `web`: `line` is one [`private::agent_browser_line`] or
/// [`private::gecko_browser_line`] made. As a launch, without the look at its picture (a page
/// that is still loading is blank, and `web` reads the page, never its picture).
pub fn launch_web(ctx: &mut Ctx, line: &str, wait_ms: u64) -> R {
    launch_line(
        ctx,
        &json!({"command": line, "wait_ms": wait_ms, "fallback": false, "keep": true}),
        false,
    )
}

/// `judge`: look at the new window's picture (black, one colour) and say or act on what it
/// shows; off for clippy's own browser started by `web`.
fn launch_line(ctx: &mut Ctx, a: &Value, judge: bool) -> R {
    let cmd = arg_str(a, "command")
        .ok_or("give command")?
        .trim()
        .to_string();
    if cmd.is_empty() {
        return Err("give command".into());
    }
    let cwd = arg_str(a, "cwd");
    let own_apps = match brand().private_app {
        Some(app) => format!("{app}'s own apps"),
        None => "Private apps".to_string(),
    };
    // desktop=real: the owner's own screen, where a file opens with their program as they asked
    let owner_screen = ctx.desk.is_none() && !crate::desktop::ghost();
    let refused = |cmd: &str| {
        private::launch_refusal_for(cmd, cwd, owner_screen).map(|why| format!(
            "not started: {why}. {own_apps}, password managers and browsers on the owner's logins stay out of the AI's reach"
        ))
    };
    if let Some(no) = refused(&cmd) {
        return Err(no);
    }
    // an installed program named bare (msedge.exe, chrome, winword) is found the way the Run
    // box finds it; the line it becomes names the real program, so it is asked about again
    let cmd = match crate::desktop::app_paths_line(&cmd) {
        Some(full) => {
            if let Some(no) = refused(&full) {
                return Err(no);
            }
            full
        }
        None => cmd,
    };
    let wait =
        Duration::from_millis(arg_i64(a, "wait_ms").unwrap_or(8000).clamp(500, 60_000) as u64);
    let keep = arg_bool(a, "keep").unwrap_or(false);
    let fallback = arg_bool(a, "fallback").unwrap_or(true);
    // the command line's calls are each a process: a ghost app must outlive the one
    let hold = keep || ctx.cli;
    if crate::desktop::ghost() {
        let (pid, born, said) = ghost_start(&cmd, cwd, hold, wait)?;
        ctx.started.push(Started { pid, born, keep });
        return Ok(Res::text(said));
    }
    if ctx.desk.is_some() && fallback && ghost_known(&cmd) {
        // an app that had no picture on a hidden desktop before: a ghost at once
        let (pid, born, said) =
            crate::desktop::on_ghost_thread(|| ghost_start(&cmd, cwd, hold, wait))??;
        ctx.started.push(Started { pid, born, keep });
        return Ok(Res::text(said));
    }
    let Some(name) = ctx.desk.clone() else {
        // desktop=real (or inside the AI session): an ordinary start on this screen
        let pid = crate::desktop::launch_plain(&cmd, cwd)?;
        return Ok(Res::text(format!(
            "started pid {pid} on this desktop (visible)"
        )));
    };
    let desk = crate::desktop::Desk::open(&name).ok_or("the desktop isn't there")?;
    let before: std::collections::HashSet<isize> = win::list(true, &private::scan())
        .iter()
        .map(|w| w.hwnd)
        .collect();
    // an MCP server's app goes when the server's process goes, however it goes (its job);
    // `keep` and the command line's (a process per call) stay
    let (pid, born) = desk.launch_held(&cmd, cwd, !keep && !ctx.cli)?;
    ctx.started.push(Started {
        pid,
        born,
        keep: arg_bool(a, "keep").unwrap_or(false),
    });
    let start = std::time::Instant::now();
    // the launched program's file, to know a copy of it that it hands over to
    let launched_image = private::snapshot()
        .into_iter()
        .find(|p| p.pid == pid)
        .map(|p| p.name)
        .unwrap_or_else(|| ghost_name(&cmd));
    // windows of new processes of other programs that opened meanwhile: said, not taken
    let mut strangers: Vec<String> = Vec::new();
    let got = crate::wait::until(
        wait,
        Duration::from_millis(150),
        Some(Duration::from_millis(500)),
        || {
            let procs = private::snapshot();
            let p = private::scan_with(&procs);
            let ours = launched_tree(pid, born, &procs);
            let new: Vec<Win> = win::list(true, &p)
                .into_iter()
                .filter(|w| {
                    !before.contains(&w.hwnd)
                        && !w.private
                        && !w.tool
                        && !w.title.trim().is_empty()
                        && w.rect.w() > 20
                        && w.rect.h() > 20
                })
                .filter(|w| {
                    match adopts(
                        &ours,
                        pid,
                        born,
                        w.pid,
                        &w.process,
                        &launched_image,
                        &mut private::created,
                    ) {
                        Adopt::Yes => true,
                        Adopt::Stranger => {
                            let line = format!(
                                "a window of {} (pid {}) opened, not started by this launch: {}",
                                w.process,
                                w.pid,
                                hwnd_hex(w.hwnd)
                            );
                            if !strangers.contains(&line) {
                                strangers.push(line);
                            }
                            false
                        }
                        Adopt::No => false,
                    }
                })
                .collect();
            // a console program's own window comes first; the window it opens is the app's,
            // so its console is taken only when nothing else shows for a moment
            let console = |w: &Win| w.class == "ConsoleWindowClass";
            let other = new.iter().find(|w| !console(w)).cloned();
            other.or_else(|| {
                (start.elapsed() > CONSOLE_ALONE)
                    .then(|| new.into_iter().next())
                    .flatten()
            })
        },
    );
    let also: String = strangers.iter().map(|s| format!("\n{s}")).collect();
    let Some(w) = got else {
        if private::created(pid) != born {
            // it has already gone: a program that keeps one instance hands the request to
            // the one that runs, and that one's windows are where IT lives
            return Ok(Res::text(format!(
                "started pid {pid} on the {name} desktop, but it ended within {:.1} s without a window here. A program that keeps ONE instance hands over to the copy already running: if the owner has it open, the window opened on THEIR screen (overview desktop=real shows it); otherwise look at apps. Such a program can't be started hidden while the owner's copy runs{also}",
                start.elapsed().as_secs_f64()
            )));
        }
        return Ok(Res::text(format!(
            "started pid {pid} on the {name} desktop; no window within {:.1} s (apps lists what shows later; wait_for window=...){also}",
            start.elapsed().as_secs_f64()
        )));
    };
    if w.pid != pid {
        // the window is another process's (a launcher started it): that one is this app too
        ctx.started.push(Started {
            pid: w.pid,
            born: private::created(w.pid),
            keep: arg_bool(a, "keep").unwrap_or(false),
        });
    }
    let mut note = String::new();
    // a browser that pictures its own page is never black, whatever its window draws
    if judge && crate::cdp::port_of(&w).is_none() {
        // a window that can't draw here comes out black, or blank (one colour: a slicer's
        // OpenGL window is a white page): look twice, a moment apart. A
        // Chromium window is blank while its page loads and is not judged by that
        let judge_blank = !win::still_on_hidden(&w.class);
        let (black, blank) = two_looks(
            || std::thread::sleep(Duration::from_millis(700)),
            || {
                let Ok(im) = capture::grab_window(w.h(), w.rect) else {
                    return Look::Picture;
                };
                let body = capture::client_in(w.h(), (w.rect.l, w.rect.t));
                if im.black_body_in(body) {
                    Look::Black
                } else if judge_blank && im.blank_body_in(body) {
                    Look::Blank
                } else {
                    Look::Picture
                }
            },
        );
        // only an app that draws with the graphics card is started again as a ghost: a blank
        // or black window of one that doesn't (a page still loading, a dark theme) stays, with
        // a hint (as built a plain app was ended and started again on the owner's desktop)
        let gpu = || {
            let procs = private::snapshot();
            let mut tree: Vec<u32> = launched_tree(pid, born, &procs);
            tree.extend(
                tree_of(w.pid, &procs, &mut private::created, &|_| false)
                    .into_iter()
                    .map(|(p, _)| p),
            );
            tree.into_iter().any(loads_gpu)
        };
        let step = no_picture(black, blank, fallback, gpu, super::session_ready());
        if step == NoPicture::Hint {
            note = format!(
                "\nIt shows {} here, and it loads no graphics-card library (Direct3D, DXGI, OpenGL, Vulkan): left running. If its page is still loading, look again; {GHOST_HINT_SHORT}",
                if black > 0 { "black" } else { "one colour" }
            );
        } else if step == NoPicture::Ghost {
            // no picture here: end it (the process started, if it is still that one, and
            // the one whose window it was) and start it again as a ghost app
            let procs = private::snapshot();
            let p = private::scan_with(&procs);
            if private::created(pid) == born {
                end_tree(pid, &procs, &p);
            }
            end_tree(w.pid, &procs, &p);
            ghost_remember(&cmd);
            let (gpid, gborn, said) =
                crate::desktop::on_ghost_thread(|| ghost_start(&cmd, cwd, hold, wait))??;
            ctx.started.push(Started {
                pid: gpid,
                born: gborn,
                keep,
            });
            return Ok(Res::text(format!(
                "{} had no picture on the hidden desktop (it draws with the graphics card): ended it there. {said}",
                w.process
            )));
        }
        if matches!(step, NoPicture::BlackNote | NoPicture::Session) {
            if step == NoPicture::BlackNote {
                note = format!(
                    "\nIt draws BLACK here (GPU / DirectX / WebView2). A Chromium browser is pictured live on a hidden desktop when it is named plainly (msedge.exe <page>: launch gives it a DevTools port on a profile of clippy's own). {}",
                    if crate::ext::ext().session.is_none() {
                        "Another app that draws with the graphics card runs as a ghost app: launch ... desktop=ghost"
                    } else if super::session_ready() {
                        "Start it in the AI session: launch ... desktop=session"
                    } else {
                        "The AI session isn't running: session action=status says what is missing (setup is the owner's one elevated step)"
                    }
                );
            } else {
                // switch: end it here (the process started, if it is still that one, and
                // the one whose window drew black), start it in the AI's session
                let procs = private::snapshot();
                let p = private::scan_with(&procs);
                if private::created(pid) == born {
                    end_tree(pid, &procs, &p);
                }
                end_tree(w.pid, &procs, &p);
                let mut args = a.clone();
                args["desktop"] = json!("real");
                let r = super::session_forward("launch", args);
                let t = r
                    .parts
                    .iter()
                    .filter_map(|p| {
                        if let Part::Text(t) = p {
                            Some(t.as_str())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return Ok(Res {
                    parts: vec![Part::Text(format!(
                        "{} drew black on the hidden desktop: ended it and started it in the AI session. Use desktop=session on the other tools.\n{t}",
                        w.process
                    ))],
                    error: r.error,
                });
            }
        }
    }
    if note.is_empty() && crate::cdp::port_of(&w).is_some() {
        note = "\nIts page is pictured live by the browser itself (its DevTools port)".into();
    } else if note.is_empty() && win::still_on_hidden(&w.class) {
        note = format!("\nNOTE: {}", win::STILL);
    }
    Ok(Res::text(format!(
        "started pid {pid} on the {name} desktop (hidden); window {} after {:.1} s{note}{also}",
        w.line(),
        start.elapsed().as_secs_f64()
    )))
}

/// Start `cmd` as a ghost app (`ghost.rs`) and wait for its window. On a thread that is on
/// the owner's desktop, as a ghost call. -> (pid, birth, what to tell the agent).
fn ghost_start(
    cmd: &str,
    cwd: Option<&str>,
    hold: bool,
    wait: Duration,
) -> Result<(u32, u64, String), String> {
    let before: std::collections::HashSet<isize> = crate::ghost::windows().into_iter().collect();
    let (pid, born) = crate::ghost::launch(cmd, cwd, hold, "Default")?;
    let start = std::time::Instant::now();
    let got = crate::wait::until(
        wait,
        Duration::from_millis(150),
        Some(Duration::from_millis(500)),
        || {
            let p = private::scan();
            win::list(true, &p).into_iter().find(|w| {
                !before.contains(&w.hwnd)
                    && !w.tool
                    && !w.title.trim().is_empty()
                    && w.rect.w() > 20
                    && w.rect.h() > 20
            })
        },
    );
    const HOW: &str = "a GHOST app: on the owner's desktop, cloaked (Windows draws it and shows it nowhere: the owner sees nothing). Use desktop=ghost on the other tools (a handle of its window goes there by itself)";
    let said = match got {
        Some(w) => format!(
            "started pid {pid} as {HOW}; window {} after {:.1} s",
            w.line(),
            start.elapsed().as_secs_f64()
        ),
        None => format!(
            "started pid {pid} as {HOW}; no window within {:.1} s (apps desktop=ghost lists what shows later)",
            start.elapsed().as_secs_f64()
        ),
    };
    Ok((pid, born, said))
}

/// The file of programs that had no picture on a hidden desktop: `launch` starts them as
/// ghost apps at once.
fn ghost_file() -> Option<std::path::PathBuf> {
    crate::desktop::settings_dir().map(|d| d.join("ghost-apps.txt"))
}

/// The program of a command line, as the ghost file names it: its file name, lower case.
pub(crate) fn ghost_name(cmd: &str) -> String {
    let program = crate::desktop::split_program(cmd).0;
    program
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase()
}

fn ghost_known(cmd: &str) -> bool {
    let name = ghost_name(cmd);
    !name.is_empty()
        && ghost_file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .is_some_and(|t| t.lines().any(|l| l.trim() == name))
}

fn ghost_remember(cmd: &str) {
    let name = ghost_name(cmd);
    if name.is_empty() || ghost_known(cmd) {
        return;
    }
    if let Some(f) = ghost_file() {
        use std::io::Write;
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(mut out) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(f)
        {
            let _ = writeln!(out, "{name}");
        }
    }
}

fn mem_mb(pid: u32) -> f64 {
    crate::procs::private_mb(pid)
}

/// Why `apps` refuses to close or stop with `app` on the AI session's screen
/// (`session_screen`): nothing unnamed, and not `all` (its own shell and explorer run there; as
/// built `app=all` got past the guard on a missing `app`). None: allowed.
fn session_refusal(
    app: Option<&Value>,
    action: &str,
    session_screen: bool,
) -> Option<&'static str> {
    if !session_screen || action == "list" {
        return None;
    }
    let unnamed = match app {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty() || s.trim().eq_ignore_ascii_case("all"),
        Some(_) => false,
    };
    unnamed.then_some(
        "give app (a pid, a name or a window handle from apps): in the AI session nothing is closed or stopped unnamed or all at once (its own shell runs there)",
    )
}

pub fn apps(ctx: &mut Ctx, a: &Value) -> R {
    // a hidden desktop, or the AI's own session (its whole screen is the AI's); never the
    // owner's own desktop
    let name = match (&ctx.desk, ctx.ai_session) {
        (Some(d), _) => d.clone(),
        (None, true) => "AI session's".to_string(),
        (None, false) if crate::desktop::ghost() => "owner's (ghost apps only)".to_string(),
        (None, false) => {
            return Err("apps works on a hidden desktop (desktop=headless). The owner's own windows: overview desktop=real".into());
        }
    };
    let action = arg_str(a, "action").unwrap_or("list");
    let procs = private::snapshot();
    let p = private::scan_with(&procs);
    let wins = win::list(true, &p);
    // apps: pid -> windows
    let mut by_pid: std::collections::BTreeMap<u32, Vec<&Win>> = Default::default();
    for w in &wins {
        by_pid.entry(w.pid).or_default().push(w);
    }
    if let Some(no) = session_refusal(
        a.get("app"),
        action,
        ctx.desk.is_none() && !crate::desktop::ghost(),
    ) {
        return Err(no.into());
    }
    let wanted: Vec<u32> = match a.get("app") {
        None | Some(Value::Null) if action == "list" => Vec::new(),
        // the CLI keeps no memory between calls: it can't tell its apps from another
        // agent's, so it ends nothing unnamed (as built it ended every app on the desktop)
        None | Some(Value::Null) if ctx.cli => {
            return Err(
                "name the app (pid, name, handle), or app=all for every app on this desktop".into(),
            );
        }
        Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("all") => {
            // the owner's lent browser is theirs: never among "all"
            by_pid
                .keys()
                .copied()
                .filter(|x| !p.has(*x) && !p.granted.contains(x))
                .collect()
        }
        // an MCP server: the apps IT started. A desktop can hold apps of others (a desktop
        // named outright, an agent's command-line calls, the ghost apps every agent shares),
        // and an unnamed stop must not end them
        None | Some(Value::Null) => {
            let mut mine = std::collections::BTreeSet::new();
            for s in &ctx.started {
                if private::created(s.pid) != s.born {
                    continue;
                }
                for (pid, _) in tree_of(s.pid, &procs, &mut private::created, &|x| p.has(x)) {
                    if by_pid.contains_key(&pid) {
                        mine.insert(pid);
                    }
                }
            }
            if mine.is_empty() && !by_pid.is_empty() {
                return Err(format!(
                    "this server started none of the {} app(s) on the {name} desktop: name one (app=<pid>, apps lists them) - another agent may be using it",
                    by_pid.len()
                ));
            }
            mine.into_iter().collect()
        }
        Some(v) => {
            let s = v
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string());
            let found: Vec<u32> = if let Some(h) = win::parse_hwnd(&s)
                && let Some(w) = wins.iter().find(|w| w.hwnd == h)
            {
                vec![w.pid]
            } else if let Ok(pid) = s.trim().parse::<u32>() {
                vec![pid]
            } else {
                let l = s.to_ascii_lowercase();
                by_pid
                    .iter()
                    .filter(|(_, ws)| {
                        ws.iter().any(|w| {
                            !w.private
                                && (w.process.to_ascii_lowercase().contains(&l)
                                    || w.title.to_ascii_lowercase().contains(&l))
                        })
                    })
                    .map(|(p, _)| *p)
                    .collect()
            };
            if found.is_empty() && action != "list" {
                // as built this answered "no apps on this desktop" and ended nothing
                return Err(format!(
                    "no app on the {name} desktop matches {s:?} (apps lists them: give a pid, a process name, a window title or a handle)"
                ));
            }
            if found.len() > 1 && action != "list" {
                // a name two apps match is no answer to which one: as built both were ended
                let mut out = format!(
                    "{s:?} matches {} apps on the {name} desktop: give a pid (or app=all for every app)",
                    found.len()
                );
                for pid in &found {
                    let w = by_pid.get(pid).and_then(|ws| ws.first());
                    out.push_str(&format!(
                        "\npid {pid}  {}  {}",
                        w.map(|w| w.process.as_str()).unwrap_or(""),
                        w.map(|w| q(&clip(&w.title, 60))).unwrap_or_default()
                    ));
                }
                return Err(out);
            }
            found
        }
    };
    match action {
        "list" => {
            let mut out = format!("Apps on the {name} desktop ({}):\n", by_pid.len());
            for (pid, ws) in &by_pid {
                if p.has(*pid) {
                    out.push_str(&format!("pid {pid}  [private: {}]\n", p.label(*pid)));
                    continue;
                }
                out.push_str(&format!(
                    "pid {pid}  {}  {:.0} MB  {} window(s)\n",
                    ws[0].process,
                    mem_mb(*pid),
                    ws.len()
                ));
                for w in ws.iter().take(6) {
                    out.push_str(&format!("    {}\n", w.line()));
                }
            }
            if by_pid.is_empty() {
                out.push_str("(none: launch starts one)\n");
            }
            Ok(Res::text(out.trim_end()))
        }
        "close" | "stop" => {
            let mut done = Vec::new();
            for pid in wanted {
                if !by_pid.contains_key(&pid) {
                    return Err(format!(
                        "pid {pid} has no window on the {name} desktop (apps lists them)"
                    ));
                }
                if p.has(pid) {
                    return Err(format!(
                        "that app is private ({}): not touched",
                        brand().private_kind()
                    ));
                }
                if p.granted.contains(&pid) {
                    return Err(crate::grant::THEIRS.into());
                }
                if crate::share::here() {
                    return Err("that is clippy's browser, shared with other agents: web action=close closes your pages in it".into());
                }
                if action == "close" {
                    for w in &by_pid[&pid] {
                        let _ = win::act(w.h(), "close", &json!({}));
                    }
                    done.push(format!("asked pid {pid} to close"));
                } else {
                    let n = end_tree(pid, &procs, &p);
                    done.push(format!("ended pid {pid} ({n} process(es))"));
                }
            }
            if done.is_empty() {
                return Ok(Res::text("no apps on this desktop"));
            }
            Ok(Res::text(done.join("\n")))
        }
        o => Err(format!("apps action {o:?}: list, close or stop")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_browser_named_plainly_gets_a_folder_of_its_own_and_passes() {
        use crate::private::{
            agent_browser_line, browser_on_owner_profile, edge_signin_off, launch_refusal,
        };
        let f = |exe: &str| {
            format!(
                "C:\\Users\\x\\AppData\\Local\\Clippy\\browser-{}",
                exe.trim_end_matches(".exe")
            )
        };
        for given in [
            "msedge.exe https://example.com",
            "\"C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe\" --app=file:///C:/x.html",
            "chrome https://example.com",
        ] {
            let line = agent_browser_line(given, &f, 51234).unwrap();
            assert_eq!(launch_refusal(&line), None, "{line}");
            // what a site's bot check reads: port 0 sets navigator.webdriver, and without the
            // GPU the page is drawn by "Microsoft Basic Render Driver"
            assert!(line.contains("--remote-debugging-port=51234"), "{line}");
            assert!(
                !line.contains("--remote-debugging-port=0 ")
                    && !line.contains("--disable-gpu")
                    && !line.contains("--enable-automation")
                    && !line.contains("--headless"),
                "{line}"
            );
            assert_eq!(crate::cdp::port_named(&line), Some(51234), "{line}");
            assert!(!browser_on_owner_profile(
                if given.contains("chrome") {
                    "chrome.exe"
                } else {
                    "msedge.exe"
                },
                &line
            ));
            if given.contains("msedge") {
                assert!(edge_signin_off(&line), "{line}");
            }
            assert!(
                line.ends_with(&given[given.rfind(' ').unwrap()..]),
                "the page stays last: {line}"
            );
        }
        // what it leaves to the refusals: a profile named, features of its own, a `--`, not a browser
        for given in [
            "msedge.exe --user-data-dir=C:\\p https://x",
            "msedge.exe --disable-features=Foo https://x",
            "chrome.exe -- https://x",
            "firefox.exe https://x",
            "notepad.exe a.txt",
        ] {
            assert_eq!(agent_browser_line(given, &f, 51234), None, "{given}");
        }
    }

    use super::tree_of;
    use crate::private::Proc;
    use std::collections::HashMap;

    /// A program is remembered as a ghost app by its file name, however it was started.
    #[test]
    fn a_ghost_app_is_remembered_by_its_file_name() {
        use super::ghost_name;
        for cmd in [
            r#""C:\Program Files\Slicer\App\Slicer.exe" "C:\a b\part one.stl""#,
            r"C:\Tools\SLICER.EXE --flag",
            "Slicer.exe",
            "C:/Tools/slicer.exe part.stl",
        ] {
            assert_eq!(ghost_name(cmd), "slicer.exe", "{cmd}");
        }
        assert_eq!(ghost_name(""), "");
    }

    /// After a launch, a window is the launched app's only when its process is of the app's
    /// tree, or, once the app has ended, a copy of the same program born after it (a program
    /// that hands over to a new instance of itself). Another program's newborn window is said,
    /// never taken: it may be another app of the same desktop's (the agent's own, started
    /// apart) or, for a ghost app, another agent's.
    #[test]
    fn a_launch_adopts_only_its_own_windows() {
        use super::{Adopt, adopts};
        // the app is pid 100 (notepad.exe) born at 50; 200 is its child; 300 was there before
        // (born 10); 400 was born later by somebody else
        let born: HashMap<u32, u64> = [(100, 50), (200, 60), (300, 10), (400, 70)].into();
        let mut alive = |pid: u32| born.get(&pid).copied().unwrap_or(0);
        let ours = [100, 200];
        let n = "notepad.exe";
        assert_eq!(adopts(&ours, 100, 50, 100, n, n, &mut alive), Adopt::Yes);
        assert_eq!(
            adopts(&ours, 100, 50, 200, "x.exe", n, &mut alive),
            Adopt::Yes
        );
        assert_eq!(
            adopts(&ours, 100, 50, 300, n, n, &mut alive),
            Adopt::No,
            "a process that was there"
        );
        assert_eq!(
            adopts(&ours, 100, 50, 400, n, n, &mut alive),
            Adopt::No,
            "another's while the app runs"
        );
        // the app has ended (its pid reads no birth now): a newborn copy of the same program
        // is taken (notepad.exe -> Notepad.exe); a newborn of another program is said, not
        // taken (as built it was taken, and this agent's stop then ended it); one from before
        // never
        let mut gone = |pid: u32| {
            if pid == 100 {
                0
            } else {
                born.get(&pid).copied().unwrap_or(0)
            }
        };
        assert_eq!(
            adopts(&[], 100, 50, 400, "Notepad.exe", n, &mut gone),
            Adopt::Yes
        );
        assert_eq!(
            adopts(&[], 100, 50, 400, "charmap.exe", n, &mut gone),
            Adopt::Stranger
        );
        assert_eq!(adopts(&[], 100, 50, 300, n, n, &mut gone), Adopt::No);
    }

    /// On the AI session's screen (its own shell and explorer run there) nothing is closed or
    /// stopped unnamed or as `all`; a named app is, and anything is listed.
    #[test]
    fn the_ai_sessions_screen_is_never_stopped_whole() {
        use super::session_refusal;
        use serde_json::json;
        for app in [
            None,
            Some(json!(null)),
            Some(json!("all")),
            Some(json!(" ALL ")),
            Some(json!("")),
        ] {
            for action in ["stop", "close"] {
                assert!(
                    session_refusal(app.as_ref(), action, true).is_some(),
                    "{app:?} {action}"
                );
            }
            assert!(session_refusal(app.as_ref(), "list", true).is_none());
            // a hidden desktop and the ghost apps keep their own rules
            assert!(session_refusal(app.as_ref(), "stop", false).is_none());
        }
        assert!(session_refusal(Some(&json!("notepad")), "stop", true).is_none());
        assert!(session_refusal(Some(&json!(1234)), "stop", true).is_none());
    }

    /// A window with no picture at both looks: started again as a ghost only when the app
    /// loads a graphics-card library (else left running with a hint); black with the AI session
    /// ready: started there; a picture at either look, or fallback=false: nothing restarted.
    #[test]
    fn a_window_with_no_picture_is_restarted_only_as_its_case_says() {
        use super::{NoPicture as N, no_picture};
        let yes = || true;
        let no = || false;
        let unread = || -> bool { panic!("the libraries were read for a window with a picture") };
        // blank (one colour) twice
        assert_eq!(no_picture(0, 2, true, yes, true), N::Ghost);
        assert_eq!(no_picture(0, 2, true, no, true), N::Hint);
        // black twice: the AI session when it is ready, else a ghost
        assert_eq!(no_picture(2, 0, true, yes, true), N::Session);
        assert_eq!(no_picture(2, 0, true, yes, false), N::Ghost);
        assert_eq!(no_picture(2, 0, true, no, true), N::Hint);
        // one look of each: no picture either time
        assert_eq!(no_picture(1, 1, true, yes, true), N::Ghost);
        // fallback=false: never restarted, black said
        assert_eq!(no_picture(2, 0, false, unread, true), N::BlackNote);
        assert_eq!(no_picture(0, 2, false, unread, true), N::Keep);
        // a picture at a look
        assert_eq!(no_picture(1, 0, true, unread, true), N::Keep);
        assert_eq!(no_picture(0, 0, true, unread, false), N::Keep);
    }

    /// A window that drew at the first look is not looked at again (no 700 ms pause); one
    /// with no picture is looked at twice, a pause apart.
    #[test]
    fn a_window_that_drew_is_looked_at_once() {
        use super::{Look, two_looks};
        let mut paused = false;
        let mut n = 0;
        let got = two_looks(
            || paused = true,
            || {
                n += 1;
                Look::Picture
            },
        );
        assert_eq!((got, paused, n), ((0, 0), false, 1));
        for (seen, want) in [
            ([Look::Black, Look::Black], (2, 0)),
            ([Look::Blank, Look::Blank], (0, 2)),
            ([Look::Black, Look::Blank], (1, 1)),
            ([Look::Black, Look::Picture], (1, 0)),
        ] {
            let mut paused = false;
            let mut it = seen.into_iter();
            let got = two_looks(|| paused = true, || it.next().unwrap());
            assert_eq!(got, want, "{seen:?}");
            assert!(paused, "{seen:?}");
        }
    }

    /// An app is started again as a ghost only when it loads a graphics-card library.
    #[test]
    fn a_ghost_restart_needs_a_graphics_card_library() {
        let m = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(super::names_gpu(&m(&["ntdll.dll", "OPENGL32.dll"])));
        assert!(super::names_gpu(&m(&["vulkan-1.dll"])));
        assert!(!super::names_gpu(&m(&[
            "ntdll.dll",
            "user32.dll",
            "gdi32.dll"
        ])));
        // a process that can't be read is not taken for one
        assert!(!super::loads_gpu(0));
    }

    fn proc_(pid: u32, ppid: u32) -> Proc {
        Proc {
            pid,
            ppid,
            name: format!("p{pid}.exe"),
            threads: 1,
        }
    }

    /// Ending an app ends what IT started and nothing else. Windows reuses pids, so a parent pid
    /// alone proves nothing: the owner's long-running program whose parent is long gone can
    /// show the pid the app has now.
    #[test]
    fn an_apps_tree_never_takes_an_older_process_a_private_one_or_an_unreadable_one() {
        // the app is pid 100, born at 50
        let procs = [
            proc_(100, 4),
            proc_(200, 100), // its child, born after it
            proc_(400, 200), // its grandchild
            proc_(300, 100), // the owner's program, born at 10 under an EARLIER pid 100
            proc_(500, 100), // a private process it started (a browser on the owner's profile)
            proc_(600, 500), // and that one's child
            proc_(700, 100), // one whose birth can't be read (another account's)
            proc_(800, 999), // somebody else's
        ];
        let born: HashMap<u32, u64> = [
            (100, 50),
            (200, 60),
            (400, 70),
            (300, 10),
            (500, 65),
            (600, 66),
            (700, 0),
            (800, 80),
        ]
        .into();
        let mut when = |pid: u32| born.get(&pid).copied().unwrap_or(0);
        let private = |pid: u32| pid == 500;
        let mut got: Vec<u32> = tree_of(100, &procs, &mut when, &private)
            .into_iter()
            .map(|(pid, _)| pid)
            .collect();
        got.sort_unstable();
        assert_eq!(got, [100, 200, 400]);
        // each comes with the birth time it is ended by
        assert!(
            tree_of(100, &procs, &mut when, &private)
                .iter()
                .all(|(pid, b)| *b == born[pid])
        );
        // a private root, or one that has gone, gives nothing to end
        assert!(tree_of(500, &procs, &mut when, &private).is_empty());
        assert!(tree_of(700, &procs, &mut when, &private).is_empty());
        assert!(tree_of(12345, &procs, &mut when, &private).is_empty());
    }

    /// The pid of a process that is not the one born then is never ended.
    #[test]
    fn a_pid_is_ended_only_while_it_is_still_that_process() {
        let me = std::process::id();
        let born = crate::private::created(me);
        assert!(born > 0);
        // this very process under a wrong birth time: refused (were it taken, the test would die)
        assert!(!super::terminate((me, born + 1)));
        assert!(!super::terminate((me, 0)));
    }
}
