//! `record`: a window, a region, a monitor or the screen recorded to an MP4 file (H.264, and the
//! window's app's sound as AAC when asked), private windows blacked out of every frame as in
//! `screenshot`. Blocking (`record seconds=N out=...`), or in the background of an MCP server
//! (`action=start`, then `status` / `stop`) so the agent can drive the app while it records.
//!
//! The file is made in the program's scratch folder ([`media::scratch_dir`]) and put at `out`
//! only when it is finished: a run killed mid-recording leaves no broken file where the agent
//! asked for one (the scratch file goes at the next start); a recording cancelled or given up
//! on leaves nothing at `out` either.
//!
//! One recording at a time in a process, blocking or in the background: a second is refused at
//! once with what is running and how to end it.
//!
//! A frame repeats the one before while a private window opens, closes, minimizes or restores
//! (its animation can be anywhere on the screen), and while the window drew nothing of itself
//! (the screen where it shows would have the owner's other windows over it); the answer counts
//! both.

use super::look::{Frame, Held, Target, record_frame, record_target, still_refusal, window_arg};
use super::*;
use crate::capture;
use crate::media::{self, Made, Plan, Sound};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

pub const DEFAULT_SECONDS: f64 = 30.0;
pub const DEFAULT_EDGE: u32 = 1280;
pub const DEFAULT_MB: u64 = 48;
pub const MAX_MB: u64 = 200;
pub const MAX_STILLS: usize = 4;

/// What a `record` call asks for, checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub plan: Plan,
    /// Where the MP4 goes (absolute).
    pub out: PathBuf,
    pub overwrite: bool,
    /// The window's app's sound.
    pub sound: bool,
    /// The app muted on the speakers while it is recorded (where that keeps its sound).
    pub mute: bool,
}

fn range<T: PartialOrd + std::fmt::Display + Copy>(
    v: Option<T>,
    default: T,
    lo: T,
    hi: T,
    name: &str,
) -> Result<T, String> {
    let v = v.unwrap_or(default);
    if v < lo || v > hi {
        return Err(format!("{name}: {lo} to {hi} (default {default})"));
    }
    Ok(v)
}

/// The arguments read and checked: limits, the sound's rules, and `out` (an `.mp4` in a folder
/// that exists; an existing file only with `overwrite=true`).
pub fn ask_of(a: &Value) -> Result<Ask, String> {
    let seconds = range(
        arg_f64(a, "seconds"),
        DEFAULT_SECONDS,
        1.0,
        media::RECORD_MAX_SECONDS,
        "seconds",
    )?;
    let fps = range(
        arg_i64(a, "fps"),
        i64::from(media::DEFAULT_FPS),
        1,
        10,
        "fps",
    )? as u32;
    // not given: 720p at most (the long side 1280 AND the short side 720), what a chat that
    // takes 720p video takes; given: that long side only
    let max_edge = match arg_i64(a, "max_edge") {
        None => None,
        e => Some(range(e, i64::from(DEFAULT_EDGE), 160, 3840, "max_edge")? as u32),
    };
    let max_mb = range(
        arg_i64(a, "max_mb"),
        DEFAULT_MB as i64,
        1,
        MAX_MB as i64,
        "max_mb",
    )? as u64;
    let stills = range(arg_i64(a, "thumbs"), 0, 0, MAX_STILLS as i64, "thumbs")? as usize;
    let sound = arg_bool(a, "sound").unwrap_or(false);
    let mute = arg_bool(a, "mute").unwrap_or(false);
    if sound && window_arg(a).is_none() {
        return Err("sound=true records the window's app: name a window (a region, a monitor or the screen has no app of its own)".into());
    }
    if mute && !sound {
        return Err(
            "mute=true goes with sound=true (it mutes the recorded app on the speakers)".into(),
        );
    }
    let overwrite = arg_bool(a, "overwrite").unwrap_or(false);
    let given = arg_str(a, "out").ok_or("give out=<file.mp4>: where the recording goes")?;
    let out = std::path::absolute(given).map_err(|e| format!("out {given}: {e}"))?;
    if !out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err(format!("out {}: an .mp4 file", out.display()));
    }
    if !out.parent().is_some_and(Path::is_dir) {
        return Err(format!("out {}: no such folder", out.display()));
    }
    if out.is_dir() {
        return Err(format!("out {} is a folder", out.display()));
    }
    if out.exists() && !overwrite {
        return Err(format!(
            "out {} exists: not replaced (overwrite=true replaces it)",
            out.display()
        ));
    }
    Ok(Ask {
        plan: Plan {
            seconds,
            fps,
            max_bytes: max_mb << 20,
            max_edge,
            stills,
        },
        out,
        overwrite,
        sound,
        mute,
    })
}

/// A recording ready to run: what it asks, what it records, the window's process, and what it
/// is of, with what `status` and `stop` share with it.
struct Job {
    ask: Ask,
    target: Target,
    pid: Option<u32>,
    what: String,
    /// Frames taken so far (for `status`).
    frames: Arc<AtomicU32>,
    /// Said once, after the first frame is in the file (`action=start` waits for it).
    first: Mutex<Option<mpsc::Sender<()>>>,
    /// The scratch file being written (for `status`).
    file: Arc<Mutex<Option<PathBuf>>>,
    /// `record action=stop` asked it to end: the file is finished and kept.
    asked: Arc<AtomicBool>,
    /// Given up on by a `stop` that could not wait any longer: nothing is put at `out`.
    abandoned: Arc<AtomicBool>,
}

fn prepare(a: &Value) -> Result<Job, String> {
    let ask = ask_of(a)?;
    // a picture that would not show what the window shows is not recorded as if it did
    if let Some(why) = still_refusal(a) {
        return Err(why);
    }
    let (target, what) = record_target(a)?;
    let pid = match target {
        Target::Window { pid, .. } => Some(pid),
        Target::Area(_) => None,
    };
    // the sound is the app's alone or it is not recorded: refused before anything is
    if ask.sound
        && let Some(pid) = pid
        && let Some(why) = crate::audio::sound_refusal(pid)
    {
        return Err(why);
    }
    Ok(Job {
        ask,
        target,
        pid,
        what,
        frames: Arc::default(),
        first: Mutex::new(None),
        file: Arc::default(),
        asked: Arc::default(),
        abandoned: Arc::default(),
    })
}

/// `out` with `.part` added to its name: where a copy from another drive is made before it is
/// renamed into place.
fn part_of(out: &Path) -> PathBuf {
    let mut name = out.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    out.with_file_name(name)
}

/// `tmp` put at `out`: renamed, or (on another drive) copied beside `out` and then renamed into
/// place, so a file at `out` is only ever whole. The scratch file is gone either way.
fn place(tmp: &Path, out: &Path, overwrite: bool) -> Result<(), String> {
    place_with(tmp, out, overwrite, &|a, b| std::fs::rename(a, b))
}

fn place_with(
    tmp: &Path,
    out: &Path,
    overwrite: bool,
    rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    let gone = |e: String| {
        let _ = std::fs::remove_file(tmp);
        Err(e)
    };
    if out.exists() && !overwrite {
        return gone(format!(
            "{} appeared while recording: not replaced (overwrite=true replaces it), and the recording was not kept",
            out.display()
        ));
    }
    if rename(tmp, out).is_ok() {
        return Ok(());
    }
    let part = part_of(out);
    match std::fs::copy(tmp, &part).and_then(|_| rename(&part, out)) {
        Ok(()) => {
            let _ = std::fs::remove_file(tmp);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            gone(format!("{}: {e}", out.display()))
        }
    }
}

fn mb(bytes: u64) -> String {
    if bytes >= 1 << 20 {
        format!("{:.1} MB", bytes as f64 / f64::from(1u32 << 20))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// The answer's text for what was recorded. `held`: frames that repeat the one before while a
/// private window moved, and because the window drew nothing.
#[allow(clippy::too_many_arguments)]
pub fn said(
    what: &str,
    out: &Path,
    m: &Made,
    bytes: u64,
    with_sound: bool,
    note: &str,
    private: (usize, u32),
    held: (u32, u32),
) -> String {
    let sound = if with_sound {
        format!("a sound track (the app's){note}")
    } else if note.is_empty() {
        "no sound track".to_string()
    } else {
        format!("no sound track{note}")
    };
    let private = match private {
        (0, _) => "none".to_string(),
        (most, frames) => format!(
            "up to {most} in a frame, in {frames} of {} frames",
            m.frames
        ),
    };
    let mut t = format!(
        "Recorded {:.1} s of {what} to {}: {} frames, {}x{} H.264 MP4, {}, {sound}. Ended: {}. Private areas blacked out: {private}.",
        m.seconds,
        out.display(),
        m.frames,
        m.w,
        m.h,
        mb(bytes),
        m.end.said()
    );
    if held.0 > 0 {
        t.push_str(&format!(
            " {} frames held while a private window moved (each repeats the frame before).",
            held.0
        ));
    }
    if held.1 > 0 {
        t.push_str(&format!(
            " {} frames the window did not draw (each repeats the frame before).",
            held.1
        ));
    }
    if !m.stills.is_empty() {
        let at: Vec<String> = m.stills.iter().map(|(s, _)| format!("{s:.1} s")).collect();
        t.push_str(&format!(" Stills at {}.", at.join(", ")));
    }
    t
}

impl Job {
    /// Record until done, `action=stop`, or `cancelled()` (a cancelled request: nothing is
    /// kept); the answer, stills included.
    fn run(&self, cancelled: &dyn Fn() -> bool) -> Res {
        match self.record(cancelled) {
            Ok(r) => r,
            Err(e) => {
                if let Some(tx) = self.first.lock().unwrap_or_else(|p| p.into_inner()).take() {
                    drop(tx);
                }
                Res::err(e)
            }
        }
    }

    fn record(&self, cancelled: &dyn Fn() -> bool) -> Result<Res, String> {
        media::sweep_scratch();
        let tmp = media::scratch_file()?;
        *self.file.lock().unwrap_or_else(|p| p.into_inner()) = Some(tmp.clone());
        let most = Cell::new(0usize);
        let with_private = Cell::new(0u32);
        let (held_moving, held_undrawn) = (Cell::new(0u32), Cell::new(0u32));
        let last: std::cell::RefCell<Option<capture::Image>> = Default::default();
        // only a recording of the screen ends at a lock: a window's own picture needs no screen
        let screen = matches!(self.target, Target::Area(_));
        let locked_at_start = !screen || crate::win::session_locked();
        let checked = Cell::new(Instant::now());
        let began = Instant::now();
        let seconds = self.ask.plan.seconds;
        let grab = || {
            // the owner locking the PC ends it (checked about once a second)
            if !locked_at_start && checked.get().elapsed() >= Duration::from_secs(1) {
                checked.set(Instant::now());
                if crate::win::session_locked() {
                    return Err("the session locked (or a screen saver came on)".to_string());
                }
            }
            // a client whose request timeout only progress resets keeps a long one going
            crate::wait::progress(began.elapsed().as_secs_f64(), Some(seconds), "recording");
            let img = match record_frame(&self.target)? {
                Frame::Pic(img, n) => {
                    most.set(most.get().max(n));
                    if n > 0 {
                        with_private.set(with_private.get() + 1);
                    }
                    *last.borrow_mut() = Some(img.clone());
                    img
                }
                // the frame before stands for this one (black when there is none yet)
                Frame::Hold(why, (w, h)) => {
                    let c = match why {
                        Held::Moving => &held_moving,
                        Held::Undrawn => &held_undrawn,
                    };
                    c.set(c.get() + 1);
                    last.borrow()
                        .clone()
                        .unwrap_or_else(|| capture::Image::new(w, h))
                }
            };
            self.frames.fetch_add(1, Ordering::SeqCst);
            Ok(img)
        };
        let sound = match (self.ask.sound, self.pid) {
            (true, Some(pid)) if self.ask.mute => Sound::App(pid),
            (true, Some(pid)) => Sound::Heard(pid),
            _ => Sound::Off,
        };
        let (src, note) = media::open_sound(sound);
        let with_sound = src.is_some();
        let first = &self.first;
        let stop = || {
            if let Some(tx) = first.lock().unwrap_or_else(|p| p.into_inner()).take() {
                let _ = tx.send(());
            }
            cancelled()
                || self.asked.load(Ordering::SeqCst)
                || self.abandoned.load(Ordering::SeqCst)
        };
        let made = media::record_core(grab, src, &self.ask.plan, &tmp, &stop)?;
        *self.file.lock().unwrap_or_else(|p| p.into_inner()) = None;
        // given up on, or its request cancelled: the file goes, nothing is put at out
        if self.abandoned.load(Ordering::SeqCst) || cancelled() {
            let _ = std::fs::remove_file(&tmp);
            return Err("cancelled: the recording was not kept".into());
        }
        let bytes = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        place(&tmp, &self.ask.out, self.ask.overwrite)?;
        let mut parts = vec![Part::Text(said(
            &self.what,
            &self.ask.out,
            &made,
            bytes,
            with_sound,
            &note,
            (most.get(), with_private.get()),
            (held_moving.get(), held_undrawn.get()),
        ))];
        for (_, jpeg) in made.stills {
            parts.push(Part::Image {
                mime: "image/jpeg",
                data: jpeg,
            });
        }
        Ok(Res {
            parts,
            error: false,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// One recording at a time in a process: blocking or in the background of an MCP server
// ---------------------------------------------------------------------------------------------

/// The recording running, for `status`, `stop` and the refusal of a second one.
struct Running {
    id: u64,
    /// `action=start`'s (else a blocking one, answered by its own call).
    background: bool,
    began: Instant,
    seconds: f64,
    out: PathBuf,
    what: String,
    frames: Arc<AtomicU32>,
    file: Arc<Mutex<Option<PathBuf>>>,
    asked: Arc<AtomicBool>,
    abandoned: Arc<AtomicBool>,
    /// A background recording's thread, once it has begun.
    thread: Option<std::thread::JoinHandle<Res>>,
}

impl Running {
    fn of(job: &Job, background: bool) -> Running {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Running {
            id: NEXT.fetch_add(1, Ordering::SeqCst),
            background,
            began: Instant::now(),
            seconds: job.ask.plan.seconds,
            out: job.ask.out.clone(),
            what: job.what.clone(),
            frames: job.frames.clone(),
            file: job.file.clone(),
            asked: job.asked.clone(),
            abandoned: job.abandoned.clone(),
            thread: None,
        }
    }

    /// Still recording (a background one whose thread ended has only its answer left).
    fn busy(&self) -> bool {
        !self.background || self.thread.as_ref().is_none_or(|t| !t.is_finished())
    }

    fn refusal(&self) -> String {
        let s = self.began.elapsed().as_secs_f64();
        if self.background {
            format!(
                "a recording is already running in the background ({} to {}, {s:.0} s in): one at a time. record action=status says how far it is, action=stop ends it and gives the file",
                self.what,
                self.out.display()
            )
        } else {
            format!(
                "a recording is already running ({} to {}, {s:.0} s in; its own call answers when it ends): one at a time. record action=stop ends it, or cancel that call",
                self.what,
                self.out.display()
            )
        }
    }
}

static SLOT: Mutex<Option<Running>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<Running>> {
    SLOT.lock().unwrap_or_else(|p| p.into_inner())
}

/// The slot taken for `job`: its id, and the answer of a background recording that ended by
/// itself and was never collected. Err: another recording is running.
fn take_slot(job: &Job, background: bool) -> Result<(u64, Option<String>), String> {
    let mut s = slot();
    if let Some(r) = s.as_ref().filter(|r| r.busy()) {
        return Err(r.refusal());
    }
    let before = s.take().and_then(|r| r.thread).map(|t| {
        let r = t
            .join()
            .unwrap_or_else(|_| Res::err("the recording stopped with an error"));
        format!("\nThe recording before this one had ended: {}", text_of(&r))
    });
    let r = Running::of(job, background);
    let id = r.id;
    *s = Some(r);
    Ok((id, before))
}

/// A recording is running in this process.
pub fn recording_now() -> bool {
    slot().as_ref().is_some_and(Running::busy)
}

/// The slot given back as a blocking recording ends (however it ends).
struct Release(u64);
impl Drop for Release {
    fn drop(&mut self) {
        let mut s = slot();
        if s.as_ref().is_some_and(|r| r.id == self.0) {
            *s = None;
        }
    }
}

/// `record`: blocking, or `action=start|status|stop` for one in the background.
pub fn record(ctx: &mut Ctx, a: &Value) -> R {
    // a cancelled request ends a blocking recording at its next frame
    record_with(ctx, a, &crate::wait::cancelled)
}

/// [`record`] with `cancelled()` asked once a frame by a blocking recording (a cancelled
/// request: the recording ends and nothing is kept).
pub fn record_with(ctx: &mut Ctx, a: &Value, cancelled: &dyn Fn() -> bool) -> R {
    let action = arg_str(a, "action").unwrap_or("run");
    if matches!(action, "run" | "start") {
        crate::media::mf_present()?;
    }
    match action {
        "run" => {
            // refused at once while another runs, before anything is looked at
            if let Some(r) = slot().as_ref().filter(|r| r.busy()) {
                return Err(r.refusal());
            }
            let job = prepare(a)?;
            let (id, before) = take_slot(&job, false)?;
            let _release = Release(id);
            let mut r = job.run(cancelled);
            if let Some(b) = before
                && let Some(Part::Text(t)) = r.parts.first_mut()
            {
                t.push_str(&b);
            }
            Ok(r)
        }
        "start" => start(ctx, a),
        "status" => Ok(status()),
        "stop" => stop(STOP_WAIT),
        o => Err(format!(
            "record action {o:?}: run (the default), start, status or stop"
        )),
    }
}

fn start(ctx: &mut Ctx, a: &Value) -> R {
    if ctx.cli {
        return Err("record action=start records in the background of an MCP server (clippy serve); from the command line a recording blocks: record seconds=N out=<file.mp4>".into());
    }
    if let Some(r) = slot().as_ref().filter(|r| r.busy()) {
        return Err(r.refusal());
    }
    let mut job = prepare(a)?;
    let (tx, rx) = mpsc::channel();
    job.first = Mutex::new(Some(tx));
    let (id, before) = take_slot(&job, true)?;
    let (out, what, seconds) = (job.ask.out.clone(), job.what.clone(), job.ask.plan.seconds);
    let desk = ctx.desk.clone();
    let ghost = crate::desktop::ghost();
    let spawned = std::thread::Builder::new()
        .name("clippy-record".into())
        .spawn(move || {
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            // SAFETY: COM for this thread, as every tool thread has it.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            // on the desktop the call came from: its windows are seen only from there
            let _desk = match desk.as_deref().map(crate::desktop::Desk::open) {
                Some(Some(d)) => match d.enter() {
                    Ok(()) => Some(d),
                    Err(e) => return Res::err(e),
                },
                Some(None) => return Res::err("the hidden desktop is gone"),
                None => None,
            };
            let go = || job.run(&|| false);
            if ghost {
                crate::desktop::as_ghost(go)
            } else {
                go()
            }
        });
    let thread = match spawned {
        Ok(t) => t,
        Err(e) => {
            drop(Release(id));
            return Err(format!("recording thread: {e}"));
        }
    };
    if let Err(mpsc::RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_secs(10)) {
        // ended before its first frame was in the file: why
        drop(Release(id));
        return Ok(thread
            .join()
            .unwrap_or_else(|_| Res::err("the recording stopped with an error")));
    }
    match slot().as_mut().filter(|r| r.id == id) {
        Some(r) => r.thread = Some(thread),
        // stopped as it started: its answer is the stop's
        None => {
            return Ok(thread
                .join()
                .unwrap_or_else(|_| Res::err("the recording stopped with an error")));
        }
    }
    Ok(Res::text(format!(
        "Recording {what} to {} in the background (at most {seconds:.0} s): go on working; record action=stop ends it and gives the file, action=status says how far it is.{}",
        out.display(),
        before.unwrap_or_default()
    )))
}

fn status() -> Res {
    let held = slot();
    let Some(b) = held.as_ref() else {
        return Res::text("No recording (record action=start begins one in the background).");
    };
    if !b.busy() {
        return Res::text(format!(
            "The recording of {} has ended by itself (its length, its size limit, or no more frames): record action=stop gives its answer.",
            b.what
        ));
    }
    let bytes = b
        .file
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .and_then(|f| std::fs::metadata(f).ok())
        .map(|m| m.len())
        .unwrap_or(0);
    Res::text(format!(
        "Recording {} to {}{}: {:.1} s of at most {:.0} s, {} frames, {} so far.",
        b.what,
        b.out.display(),
        if b.background {
            ""
        } else {
            " (blocking: the call that started it answers when it ends)"
        },
        b.began.elapsed().as_secs_f64(),
        b.seconds,
        b.frames.load(Ordering::SeqCst),
        mb(bytes)
    ))
}

/// How long `stop` waits for the recording to finish its file.
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How long the server's end waits for it.
const END_WAIT: Duration = Duration::from_secs(2);

/// Wait up to `limit` for `t` to end: its answer, or None (it is still in a frame that has not
/// come back).
fn join_within(t: std::thread::JoinHandle<Res>, limit: Duration) -> Result<Res, ()> {
    let until = Instant::now() + limit;
    while !t.is_finished() {
        if Instant::now() >= until {
            return Err(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(t.join()
        .unwrap_or_else(|_| Res::err("the recording stopped with an error")))
}

/// End the recording: a background one is finished and answered (waiting up to `wait`: a
/// frame that never comes back, a hung app's own drawing, must not hang the stop); a blocking
/// one is asked to end and its own call answers.
fn stop(wait: Duration) -> R {
    let mut s = slot();
    let Some(r) = s.as_ref() else {
        return Err("no recording is running (record action=start begins one)".into());
    };
    r.asked.store(true, Ordering::SeqCst);
    if !r.background {
        return Ok(Res::text(format!(
            "Asked the recording of {} to stop: the call that started it answers with the file.",
            r.what
        )));
    }
    if r.thread.is_none() {
        return Ok(Res::text(format!(
            "Asked the recording of {} to stop as it starts: record action=stop again gives its file.",
            r.what
        )));
    }
    let mut r = s.take().expect("looked at above");
    drop(s);
    let thread = r.thread.take().expect("a background recording's thread");
    match join_within(thread, wait) {
        Ok(res) => Ok(res),
        Err(()) => Ok(Res::err(give_up(&r, wait))),
    }
}

/// A recording given up on: nothing is put at `out`, its scratch file goes (now, or as its
/// thread ends), and what to say.
fn give_up(r: &Running, waited: Duration) -> String {
    r.abandoned.store(true, Ordering::SeqCst);
    if let Some(f) = r.file.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        let _ = std::fs::remove_file(f);
    }
    format!(
        "The recording of {} did not finish within {:.0} s (a frame never came back: the window's app may hang): its file was not finished and nothing was put at {}.",
        r.what,
        waited.as_secs_f64(),
        r.out.display()
    )
}

/// As an MCP server ends: a background recording is finished (its file whole at `out`), not
/// left broken; one whose frame never comes back is given up on after [`END_WAIT`].
pub fn record_end() {
    // a blocking recording ends with its call, which the server's end cancels
    let r = {
        let mut s = slot();
        if !s.as_ref().is_some_and(|r| r.background) {
            return;
        }
        s.take()
    };
    let Some(r) = r else { return };
    r.asked.store(true, Ordering::SeqCst);
    if let Some(t) = r.thread.as_ref()
        && !t.is_finished()
    {
        let until = Instant::now() + END_WAIT;
        while !t.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !t.is_finished() {
            give_up(&r, END_WAIT);
        }
    }
}

/// Tests that record take turns: one recording at a time is the process's rule.
#[cfg(test)]
pub static TEST_TURN: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let p = std::env::temp_dir().join(format!("clippy-record-{}", media::hex8()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn turn() -> std::sync::MutexGuard<'static, ()> {
        TEST_TURN.lock().unwrap_or_else(|p| p.into_inner())
    }

    #[test]
    fn the_arguments_have_their_limits_and_defaults() {
        let t = Tmp::new();
        let out = t.0.join("a.mp4");
        let o = out.display().to_string();
        let ask = ask_of(&json!({"out": o})).unwrap();
        assert_eq!(
            ask.plan,
            Plan {
                seconds: 30.0,
                fps: 5,
                max_bytes: 48 << 20,
                max_edge: None,
                stills: 0
            }
        );
        // (no max_edge: 720p at most, a 3:2 window too)
        assert_eq!(media::frame_size(1500, 1000, None), (1080, 720));
        assert!(!ask.sound && !ask.mute && !ask.overwrite);
        let ask = ask_of(&json!({"out": o, "seconds": 300, "fps": 10, "max_mb": 200, "thumbs": 4, "max_edge": 1920})).unwrap();
        assert_eq!(
            (
                ask.plan.seconds,
                ask.plan.fps,
                ask.plan.max_bytes,
                ask.plan.stills
            ),
            (300.0, 10, 200 << 20, 4)
        );
        assert_eq!(ask.plan.max_edge, Some(1920));
        for (bad, word) in [
            (json!({"out": o, "seconds": 301}), "seconds: 1 to 300"),
            (json!({"out": o, "seconds": 0.5}), "seconds"),
            (json!({"out": o, "fps": 11}), "fps: 1 to 10"),
            (json!({"out": o, "fps": 0}), "fps"),
            (json!({"out": o, "max_mb": 201}), "max_mb: 1 to 200"),
            (json!({"out": o, "thumbs": 5}), "thumbs: 0 to 4"),
            (json!({"out": o, "max_edge": 100}), "max_edge"),
            (json!({"seconds": 5}), "give out="),
            (
                json!({"out": t.0.join("a.avi").display().to_string()}),
                ".mp4",
            ),
            (
                json!({"out": t.0.join("nowhere").join("a.mp4").display().to_string()}),
                "no such folder",
            ),
            // the sound is a window's app's
            (json!({"out": o, "sound": true}), "name a window"),
            (
                json!({"out": o, "sound": true, "region": [0, 0, 10, 10]}),
                "name a window",
            ),
            (
                json!({"out": o, "mute": true, "window": "x"}),
                "goes with sound=true",
            ),
        ] {
            let err = ask_of(&bad).unwrap_err();
            assert!(err.contains(word), "{bad}: {err}");
        }
        let ok = ask_of(&json!({"out": o, "sound": true, "mute": true, "window": "x"})).unwrap();
        assert!(ok.sound && ok.mute);
    }

    #[test]
    fn an_existing_file_is_replaced_only_when_asked() {
        let t = Tmp::new();
        let out = t.0.join("there.mp4");
        std::fs::write(&out, b"the owner's video").unwrap();
        let o = out.display().to_string();
        let err = ask_of(&json!({"out": o})).unwrap_err();
        assert!(
            err.contains("exists") && err.contains("overwrite=true"),
            "{err}"
        );
        assert!(ask_of(&json!({"out": o, "overwrite": true})).is_ok());
        // a folder named like a video is never taken
        let dir = t.0.join("folder.mp4");
        std::fs::create_dir_all(&dir).unwrap();
        let err =
            ask_of(&json!({"out": dir.display().to_string(), "overwrite": true})).unwrap_err();
        assert!(err.contains("folder"), "{err}");
        // placing: a file that appeared meanwhile is kept, and the scratch file goes
        let tmp = t.0.join("scratch.mp4");
        std::fs::write(&tmp, b"recording").unwrap();
        let err = place(&tmp, &out, false).unwrap_err();
        assert!(err.contains("appeared"), "{err}");
        assert_eq!(std::fs::read(&out).unwrap(), b"the owner's video");
        assert!(!tmp.exists());
        std::fs::write(&tmp, b"recording").unwrap();
        place(&tmp, &out, true).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"recording");
        assert!(!tmp.exists());
    }

    /// Another drive: the file can't be renamed to `out`. As built it was copied straight to
    /// `out`, so a copy that broke off left half a video there. It is copied beside `out` and
    /// renamed into place; a failure leaves neither.
    #[test]
    fn a_move_to_another_drive_never_leaves_a_partial_file_at_out() {
        let t = Tmp::new();
        let (tmp, out) = (t.0.join("scratch.mp4"), t.0.join("video.mp4"));
        // a rename of the scratch file across drives fails; a rename within out's folder works
        let cross = |a: &Path, b: &Path| {
            if a.parent() == b.parent() && a.file_name().is_some_and(|n| n != "scratch.mp4") {
                std::fs::rename(a, b)
            } else {
                Err(std::io::Error::other("another drive"))
            }
        };
        std::fs::write(&tmp, b"whole recording").unwrap();
        place_with(&tmp, &out, false, &cross).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"whole recording");
        assert!(!tmp.exists() && !part_of(&out).exists());
        // the last rename fails too: nothing at out, no part file, no scratch file
        let never = |_: &Path, _: &Path| Err(std::io::Error::other("refused"));
        let out2 = t.0.join("second.mp4");
        std::fs::write(&tmp, b"whole recording").unwrap();
        assert!(place_with(&tmp, &out2, false, &never).is_err());
        assert!(!out2.exists() && !part_of(&out2).exists() && !tmp.exists());
        assert_eq!(
            part_of(Path::new(r"D:\v\a.mp4")),
            PathBuf::from(r"D:\v\a.mp4.part")
        );
    }

    #[test]
    fn the_answer_says_length_frames_size_sound_end_held_frames_and_private_areas() {
        let m = Made {
            seconds: 12.4,
            frames: 62,
            w: 1280,
            h: 720,
            end: media::End::Asked,
            stills: vec![(0.0, vec![1]), (12.2, vec![2])],
        };
        let t = said(
            "window 0x1 \"x\"",
            Path::new("C:\\v\\a.mp4"),
            &m,
            1_300_000,
            false,
            "",
            (0, 0),
            (0, 0),
        );
        assert!(
            t.contains("12.4 s") && t.contains("62 frames") && t.contains("1280x720"),
            "{t}"
        );
        assert!(
            t.contains("1.2 MB") && t.contains("no sound track") && t.contains("asked to stop"),
            "{t}"
        );
        assert!(
            t.contains("blacked out: none") && t.contains("Stills at 0.0 s, 12.2 s"),
            "{t}"
        );
        assert!(!t.contains("held") && !t.contains("did not draw"), "{t}");
        let t = said(
            "the screen",
            Path::new("a.mp4"),
            &m,
            9_000,
            true,
            " (the app was also heard on this PC's speakers)",
            (2, 14),
            (3, 4),
        );
        assert!(
            t.contains("a sound track (the app's) (the app was also heard"),
            "{t}"
        );
        assert!(
            t.contains("up to 2 in a frame, in 14 of 62 frames") && t.contains("9 KB"),
            "{t}"
        );
        assert!(
            t.contains("3 frames held while a private window moved")
                && t.contains("4 frames the window did not draw"),
            "{t}"
        );
        let stopped = Made {
            end: media::End::Stopped("another program joined the app's process tree".into()),
            ..m
        };
        assert!(
            said(
                "w",
                Path::new("a.mp4"),
                &stopped,
                1,
                true,
                "",
                (0, 0),
                (0, 0)
            )
            .contains("Ended: another program joined the app's process tree.")
        );
    }

    fn images(r: &Res) -> Vec<Vec<u8>> {
        r.parts
            .iter()
            .filter_map(|p| match p {
                Part::Image { data, .. } => Some(data.clone()),
                Part::Text(_) => None,
            })
            .collect()
    }

    /// A real window on a private hidden desktop, recorded through the tool as an agent calls
    /// it: blocking, then in the background while the agent acts on the window, then a window
    /// that closes mid-recording.
    #[test]
    fn a_real_window_is_recorded_to_a_file_blocking_and_in_the_background() {
        use crate::testkit::{Need, has};
        let test = "a_real_window_is_recorded_to_a_file";
        if !crate::live_test::live_desktop(test) || !has(Need::Encoder, test) {
            return;
        }
        let _turn = turn();
        crate::util::process_setup();
        const D: &str = "clippy-record";
        let t = Tmp::new();
        let tw = crate::testkit::TestWindow::open("clippy record window", Some(D), 100);
        let win = hwnd_hex(tw.main);
        let mut ctx = Ctx::new(false);
        let go = |ctx: &mut Ctx, mut a: Value| {
            a["desktop"] = json!(D);
            super::super::call(ctx, "record", a)
        };
        // blocking, with two stills
        let out = t.0.join("blocking.mp4");
        let r = go(
            &mut ctx,
            json!({"window": win, "seconds": 1, "fps": 5, "thumbs": 2, "out": out.display().to_string()}),
        );
        let said = text_of(&r);
        assert!(!r.error, "{said}");
        assert!(
            said.contains("frames")
                && said.contains("no sound track")
                && said.contains("its length was up"),
            "{said}"
        );
        assert!(said.contains("blacked out: none"), "{said}");
        assert_eq!(images(&r).len(), 2, "{said}");
        // the last frame: a window just opened can be recorded before the compositor has its
        // first picture of it while the whole suite runs (a browser drawing in software beside it)
        let (w, h, stride, nv12) = crate::testkit::last_frame(&out);
        assert!(w >= 500 && h >= 240, "{w}x{h}");
        let luma: u64 = (0..h as usize)
            .flat_map(|y| {
                nv12[y * stride..y * stride + w as usize]
                    .iter()
                    .map(|&v| u64::from(v))
            })
            .sum();
        assert!(luma / u64::from(w * h) > 60, "a drawn window");
        let (frames, secs) = crate::testkit::video_frames(&out);
        assert!(
            frames >= 4 && (secs - 1.0).abs() < 0.4,
            "{frames} frames, {secs} s"
        );
        // the same out again: refused, the file left as it is
        let before = std::fs::read(&out).unwrap();
        let r = go(
            &mut ctx,
            json!({"window": win, "seconds": 1, "out": out.display().to_string()}),
        );
        assert!(r.error && text_of(&r).contains("exists"), "{}", text_of(&r));
        assert_eq!(std::fs::read(&out).unwrap(), before);

        // in the background: the agent goes on acting on the window while it records
        let out2 = t.0.join("background.mp4");
        let r = go(
            &mut ctx,
            json!({"action": "start", "window": win, "seconds": 20, "out": out2.display().to_string()}),
        );
        assert!(
            !r.error && text_of(&r).contains("in the background"),
            "{}",
            text_of(&r)
        );
        // a second recording, background or blocking, is refused at once
        for a in [
            json!({"action": "start", "window": win, "out": t.0.join("x.mp4").display().to_string()}),
            json!({"window": win, "seconds": 1, "out": t.0.join("y.mp4").display().to_string()}),
        ] {
            let t0 = Instant::now();
            let again = go(&mut ctx, a);
            assert!(
                again.error && text_of(&again).contains("already running"),
                "{}",
                text_of(&again)
            );
            assert!(t0.elapsed() < Duration::from_millis(500));
        }
        let acted = super::super::call(
            &mut ctx,
            "act",
            json!({"window": win, "name": "Check this", "action": "toggle", "desktop": D}),
        );
        assert!(!acted.error, "{}", text_of(&acted));
        // resized while it records: the frames go on, boxed into the first one's size
        let moved = super::super::call(
            &mut ctx,
            "window",
            json!({"window": win, "action": "move", "rect": [60, 60, 700, 420], "desktop": D}),
        );
        assert!(!moved.error, "{}", text_of(&moved));
        let st = go(&mut ctx, json!({"action": "status"}));
        assert!(text_of(&st).contains("frames"), "{}", text_of(&st));
        let n0 = ctx_frames();
        std::thread::sleep(Duration::from_millis(600));
        assert!(ctx_frames() > n0, "frames after the resize");
        assert!(!out2.exists(), "not at out until it is finished");
        let r = go(&mut ctx, json!({"action": "stop"}));
        let said = text_of(&r);
        assert!(!r.error && said.contains("asked to stop"), "{said}");
        let bytes = std::fs::read(&out2).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"moov"), "finished whole");
        let (w0, h0, ..) = crate::testkit::first_frame(&out2);
        assert!(w0 >= 500 && h0 >= 240, "{w0}x{h0}");
        let (frames, _) = crate::testkit::video_frames(&out2);
        assert!(frames >= 4, "{frames} frames");
        let r = go(&mut ctx, json!({"action": "stop"}));
        assert!(
            r.error && text_of(&r).contains("no recording"),
            "{}",
            text_of(&r)
        );

        // the window closes mid-recording: it ends there, the file whole
        let out3 = t.0.join("closed.mp4");
        let r = go(
            &mut ctx,
            json!({"action": "start", "window": win, "seconds": 20, "out": out3.display().to_string()}),
        );
        assert!(!r.error, "{}", text_of(&r));
        drop(tw);
        let t0 = Instant::now();
        while !text_of(&go(&mut ctx, json!({"action": "status"}))).contains("ended by itself")
            && t0.elapsed() < Duration::from_secs(5)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        let r = go(&mut ctx, json!({"action": "stop"}));
        let said = text_of(&r);
        assert!(
            !r.error && said.contains("no more frames (its window closed)"),
            "{said}"
        );
        assert!(
            std::fs::read(&out3)
                .unwrap()
                .windows(4)
                .any(|w| w == b"moov")
        );
    }

    /// Frames taken so far by the recording in the slot.
    fn ctx_frames() -> u32 {
        slot()
            .as_ref()
            .map(|r| r.frames.load(Ordering::SeqCst))
            .unwrap_or(0)
    }

    /// A blocking recording takes the process's one slot too (as built a blocking `record` and
    /// an `action=start` ran together, and two blocking ones on two desktops): `status` says
    /// it runs, a second is refused, `stop` ends it with its file, and a cancelled one leaves
    /// nothing at `out`.
    #[test]
    fn a_blocking_recording_holds_the_slot_and_a_cancelled_one_keeps_nothing() {
        const T: &str = "a_blocking_recording_holds_the_slot";
        use crate::testkit::{Need, has};
        if !crate::live_test::live_desktop(T) || !has(Need::Encoder, T) {
            return;
        }
        let _turn = turn();
        crate::util::process_setup();
        const D: &str = "clippy-record-slot";
        let t = Tmp::new();
        let tw = crate::testkit::TestWindow::open("clippy record slot", Some(D), 100);
        let win = hwnd_hex(tw.main);
        let out = t.0.join("blocking.mp4");
        let o = out.display().to_string();
        let w2 = win.clone();
        let runner = std::thread::spawn(move || {
            crate::desktop::Desk::open(D).unwrap().enter().unwrap();
            let mut ctx = Ctx::new(false);
            record_with(
                &mut ctx,
                &json!({"window": w2, "seconds": 30, "out": o}),
                &|| false,
            )
        });
        let t0 = Instant::now();
        while ctx_frames() == 0 && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut ctx = Ctx::new(false);
        let st = text_of(&record_with(&mut ctx, &json!({"action": "status"}), &|| false).unwrap());
        assert!(st.contains("blocking"), "{st}");
        let again = record_with(
            &mut ctx,
            &json!({"window": win, "seconds": 1, "out": t.0.join("b.mp4").display().to_string()}),
            &|| false,
        )
        .err()
        .unwrap();
        assert!(
            again.contains("already running") && again.contains("action=stop"),
            "{again}"
        );
        let stop = text_of(&record_with(&mut ctx, &json!({"action": "stop"}), &|| false).unwrap());
        assert!(stop.contains("answers with the file"), "{stop}");
        let r = runner.join().unwrap().unwrap();
        assert!(
            !r.error && text_of(&r).contains("asked to stop"),
            "{}",
            text_of(&r)
        );
        assert!(out.exists());
        assert!(slot().is_none(), "the slot is free again");
        // cancelled after a few frames: no file at out, no scratch file left
        let out2 = t.0.join("cancelled.mp4");
        let o2 = out2.display().to_string();
        let w3 = win.clone();
        let (frames, scratch) = std::thread::spawn(move || {
            crate::desktop::Desk::open(D).unwrap().enter().unwrap();
            let mut ctx = Ctx::new(false);
            let asked = Cell::new(0);
            // the scratch file it writes, as `status` sees it
            let file = std::cell::RefCell::new(None);
            let r = record_with(
                &mut ctx,
                &json!({"window": w3, "seconds": 30, "out": o2}),
                &|| {
                    asked.set(asked.get() + 1);
                    if let Some(r) = slot().as_ref()
                        && let Some(f) = r.file.lock().unwrap().clone()
                    {
                        *file.borrow_mut() = Some(f);
                    }
                    asked.get() > 3
                },
            );
            (r, file.into_inner())
        })
        .join()
        .unwrap();
        let err = frames.unwrap_or_else(Res::err);
        assert!(
            err.error && text_of(&err).contains("not kept"),
            "{}",
            text_of(&err)
        );
        assert!(!out2.exists(), "a cancelled recording left a file at out");
        let scratch = scratch.expect("the scratch file was seen");
        assert!(
            !scratch.exists(),
            "scratch file left: {}",
            scratch.display()
        );
        drop(tw);
    }

    /// A frame that never comes back (a hung app's own drawing) must not hang `stop` or the
    /// server's end: as built both joined the recording's thread with no limit.
    #[test]
    fn a_stop_gives_up_on_a_recording_whose_frame_never_returns() {
        let _turn = turn();
        let t = Tmp::new();
        let scratch = t.0.join("rec-1-1-hung.mp4");
        std::fs::write(&scratch, b"half a video").unwrap();
        let (release, hung) = mpsc::channel::<()>();
        let job = Job {
            ask: ask_of(&json!({"out": t.0.join("hung.mp4").display().to_string()})).unwrap(),
            target: Target::Area(crate::util::Rect::new(0, 0, 10, 10)),
            pid: None,
            what: "a hung window".into(),
            frames: Arc::default(),
            first: Mutex::new(None),
            file: Arc::new(Mutex::new(Some(scratch.clone()))),
            asked: Arc::default(),
            abandoned: Arc::default(),
        };
        let (id, _) = take_slot(&job, true).unwrap();
        let abandoned = job.abandoned.clone();
        let thread = std::thread::spawn(move || {
            let _ = hung.recv();
            Res::text("too late")
        });
        slot().as_mut().filter(|r| r.id == id).unwrap().thread = Some(thread);
        let t0 = Instant::now();
        let r = stop(Duration::from_millis(200)).unwrap();
        assert!(t0.elapsed() < Duration::from_secs(1));
        let said = text_of(&r);
        assert!(
            r.error && said.contains("was not finished") && said.contains("nothing was put"),
            "{said}"
        );
        assert!(abandoned.load(Ordering::SeqCst) && !scratch.exists());
        assert!(!t.0.join("hung.mp4").exists());
        assert!(slot().is_none(), "the slot is free for the next one");
        // the server's end gives up the same way, after its own wait
        let (id, _) = take_slot(&job, true).unwrap();
        let (release2, hung2) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let _ = hung2.recv();
            Res::text("too late")
        });
        slot().as_mut().filter(|r| r.id == id).unwrap().thread = Some(thread);
        let t0 = Instant::now();
        record_end();
        assert!(t0.elapsed() < END_WAIT + Duration::from_millis(500));
        assert!(slot().is_none());
        drop((release, release2));
    }

    /// What a recording file holds, as the decoder reads it: `CLIPPY_RECORD_FILE=<file.mp4>
    /// cargo test -p clippy-desktop inspect_recording -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn inspect_recording() {
        let Ok(f) = std::env::var("CLIPPY_RECORD_FILE") else {
            return;
        };
        let p = Path::new(&f);
        let (w, h, stride, nv12) = crate::testkit::first_frame(p);
        let luma: u64 = (0..h as usize)
            .flat_map(|y| {
                nv12[y * stride..y * stride + w as usize]
                    .iter()
                    .map(|&v| u64::from(v))
            })
            .sum();
        let (frames, secs) = crate::testkit::video_frames(p);
        println!(
            "{w}x{h} (decoder rows), {frames} frames, {secs:.2} s, first frame mean luma {}, sound {:?}",
            luma / u64::from(w * h),
            crate::testkit::decoded_sound(p)
        );
    }

    #[test]
    fn a_background_recording_is_refused_from_the_command_line_and_stop_needs_one() {
        let _turn = turn();
        let mut cli = Ctx::new(true);
        let t = Tmp::new();
        let o = t.0.join("x.mp4").display().to_string();
        let err = record(&mut cli, &json!({"action": "start", "out": o}))
            .err()
            .unwrap();
        assert!(
            err.contains("MCP server") && err.contains("blocks"),
            "{err}"
        );
        let err = record(&mut cli, &json!({"action": "pause"})).err().unwrap();
        assert!(err.contains("start, status or stop"), "{err}");
        let err = record(&mut cli, &json!({"action": "stop"})).err().unwrap();
        assert!(err.contains("no recording"), "{err}");
    }
}
