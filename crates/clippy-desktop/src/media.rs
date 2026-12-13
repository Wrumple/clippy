//! The screen recorder: frames from a grab (a window, a screen, a region: private windows
//! blacked out by the capture) and an app's sound, as H.264 and AAC in an MP4 written by Media
//! Foundation's own sink writer (no codec of ours).
//!
//! What is in the clear on disk is in the clear only while it is made: a recording is made in
//! a folder of the program's own ([`scratch_dir`], under its settings folder) and its file
//! goes however the recording ends: an error or a returning panic by `Drop`, an aborting panic
//! by the panic hook ([`guard`]), a kill by the next start's [`sweep_scratch`].

use crate::audio::{self, AudioSource};
use crate::capture::{self, Image};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::PCWSTR;

pub const VIDEO_MAX_BYTES: u64 = 48 << 20;
pub const VIDEO_MAX_SECONDS: f64 = 120.0;
pub const VIDEO_MAX_SHORT: u32 = 720;
pub const VIDEO_MAX_LONG: u32 = 1280;
pub const DEFAULT_FPS: u32 = 5;
/// The longest recording the recorder makes (the `record` tool's limit).
pub const RECORD_MAX_SECONDS: f64 = 300.0;
const BITRATE: u32 = 1_500_000;

// ---------------------------------------------------------------------------------------------
// The scratch folder: where a recording is made, and what is left there swept
// ---------------------------------------------------------------------------------------------

/// The files being recorded into by this process: never swept, removed by the panic hook.
static LIVE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// How old a file of the scratch folder must be before [`sweep_scratch`] takes it for one left
/// behind (a recording being made is written every frame).
pub const SCRATCH_STALE: Duration = Duration::from_secs(180);

/// A settings folder put in place of the brand's for the recorder's files (the scratch folder
/// and the mute journal): a program's tests keep them out of the real folder.
static SETTINGS_ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keep the recorder's files (the scratch folder, the mute journal) in `dir` instead of the
/// brand's settings folder, for the rest of this process (tests: a temporary folder). Set once.
pub fn use_settings_root(dir: PathBuf) {
    let _ = SETTINGS_ROOT.set(dir);
}

/// The settings folder the recorder's files live in: the brand's, or what
/// [`use_settings_root`] set (this crate's tests: always a folder under `%TEMP%`).
pub fn settings_root() -> Option<PathBuf> {
    #[cfg(test)]
    use_settings_root(std::env::temp_dir().join("clippy-test-settings"));
    match SETTINGS_ROOT.get() {
        Some(d) => Some(d.clone()),
        None => crate::desktop::settings_dir(),
    }
}

/// Whether process `pid` born at `born` is still running: its start time is that birth and it
/// has not exited (a process that exited is not alive though another holds a handle to it,
/// which keeps its start time readable).
pub fn alive(pid: u32, born: u64) -> bool {
    use windows::Win32::Foundation::WAIT_TIMEOUT;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    if born == 0 {
        return false;
    }
    // SAFETY: a handle opened for these two queries and closed by `Handle`.
    let Ok(h) = (unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }) else {
        return false;
    };
    let h = crate::private::Handle(h);
    // SAFETY: a wait of no time on a live process handle.
    crate::private::created_of(h.0) == born
        && unsafe { WaitForSingleObject(h.0, 0) } == WAIT_TIMEOUT
}

/// `<settings folder>\rec`: where recordings are made (`%TEMP%\<prefix>-rec` without one).
pub fn scratch_dir() -> PathBuf {
    settings_root()
        .map(|d| d.join("rec"))
        .unwrap_or_else(|| std::env::temp_dir().join(crate::ext::brand().temp("rec")))
}

/// A new file's path in [`scratch_dir`] (made if it isn't there), named for this process:
/// `rec-<pid>-<birth>-<random>.mp4`, so a sweep can tell whose it is.
pub fn scratch_file() -> Result<PathBuf, String> {
    let dir = scratch_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let pid = std::process::id();
    Ok(dir.join(format!(
        "rec-{pid}-{}-{}.mp4",
        crate::private::created(pid),
        hex8()
    )))
}

/// The process (pid, birth) a scratch file's name says made it.
pub fn scratch_owner(name: &str) -> Option<(u32, u64)> {
    let mut p = name.strip_prefix("rec-")?.strip_suffix(".mp4")?.split('-');
    Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?))
}

/// Whether a file of the scratch folder goes: written more than [`SCRATCH_STALE`] ago, and not
/// being recorded by this process nor made by another that is still running.
pub fn scratch_stale(
    name: &str,
    age: Duration,
    live_here: bool,
    me: u32,
    alive: impl Fn(u32, u64) -> bool,
) -> bool {
    if age <= SCRATCH_STALE || live_here {
        return false;
    }
    match scratch_owner(name) {
        Some((pid, _)) if pid == me => true,
        Some((pid, born)) => !alive(pid, born),
        None => true,
    }
}

/// Remove what a killed or crashed run left in [`scratch_dir`]: how many went. At every
/// `serve` start, CLI call and recording; one folder read when there is nothing to do.
pub fn sweep_scratch() -> usize {
    let live: HashSet<PathBuf> = LIVE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone()
        .unwrap_or_default();
    sweep_scratch_in(&scratch_dir(), &live, std::process::id(), alive)
}

/// [`sweep_scratch`] of folder `dir`, `live` the files this process records into, `me` this
/// process, `alive` whether a process (pid, birth) still runs.
pub fn sweep_scratch_in(
    dir: &Path,
    live: &HashSet<PathBuf>,
    me: u32,
    alive: impl Fn(u32, u64) -> bool,
) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let alive = &alive;
    let mut gone = 0;
    for e in entries.flatten() {
        let Some(age) = std::fs::symlink_metadata(e.path())
            .ok()
            .filter(|m| m.is_file())
            .and_then(|m| m.modified().ok())
            .and_then(|m| m.elapsed().ok())
        else {
            continue;
        };
        let name = e.file_name().to_string_lossy().to_string();
        if scratch_stale(&name, age, live.contains(&e.path()), me, alive)
            && std::fs::remove_file(e.path()).is_ok()
        {
            gone += 1;
        }
    }
    gone
}

/// At the start of any run of the program (`serve`, one CLI call): the panic hook that puts a
/// recording right is in place before anything can be muted, what a run that died
/// mid-recording left muted is unmuted, and what it left in the scratch folder goes.
pub fn at_start() {
    guard();
    audio::restore_muted();
    sweep_scratch();
}

/// What a panic puts right before the process goes: this process's recordings in the making are
/// removed and the apps it muted unmuted. Only where the panic aborts: where it unwinds, the
/// `Drop`s do it, and a panic on another thread leaves a recording running.
pub fn cleanup_now() {
    remove_live(&LIVE);
    audio::unmute_own();
}

/// Remove the files `live` names (not waiting on its lock: a panic may have come while it was
/// held).
fn remove_live(live: &Mutex<Option<HashSet<PathBuf>>>) {
    if let Ok(live) = live.try_lock() {
        for p in live.iter().flatten() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The panic hook of [`cleanup_now`], put in once (the hook before it still runs after).
pub fn guard() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if cfg!(panic = "abort") {
                cleanup_now();
            }
            before(info);
        }));
    });
}

// ---------------------------------------------------------------------------------------------
// Recording: Media Foundation's sink writer, H.264 in an MP4
// ---------------------------------------------------------------------------------------------

/// The size a frame of `w` x `h` is recorded at: 720p at most (short side 720, long side 1280),
/// both even (H.264's), never larger than the window itself.
pub fn video_size(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(2), h.max(2));
    let k = (f64::from(VIDEO_MAX_LONG) / f64::from(w.max(h)))
        .min(f64::from(VIDEO_MAX_SHORT) / f64::from(w.min(h)))
        .min(1.0);
    let even = |v: f64| ((v * k).round() as u32).max(16) & !1;
    (even(f64::from(w)), even(f64::from(h)))
}

/// The size a frame of `w` x `h` is recorded at: `max_edge` on the long side at most (never
/// larger than the picture), both sides even; None: [`video_size`] (720p at most).
pub fn frame_size(w: u32, h: u32, max_edge: Option<u32>) -> (u32, u32) {
    let Some(m) = max_edge else {
        return video_size(w, h);
    };
    let (w, h) = (w.max(2), h.max(2));
    let k = (f64::from(m.max(16)) / f64::from(w.max(h))).min(1.0);
    let even = |v: u32| ((f64::from(v) * k).round() as u32).max(16) & !1;
    (even(w), even(h))
}

/// The bit rate for frames of `w` x `h`: [`BITRATE`] up to 720p, more for a bigger frame.
fn bitrate(w: u32, h: u32) -> u32 {
    let px = f64::from(w) * f64::from(h);
    (f64::from(BITRATE) * (px / (1280.0 * 720.0)).max(1.0)).min(8_000_000.0) as u32
}

fn pack(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

/// The DLLs of Media Foundation the program calls: delay-loaded (the build script), so a
/// Windows without them still starts and only recording is missing.
pub const MF_DLLS: [&str; 2] = ["mfplat.dll", "mfreadwrite.dll"];

/// The answer where Media Foundation is missing.
pub const NO_MF: &str = "record needs Media Foundation, which this Windows does not have (N editions: install the Media Feature Pack; Windows Server: add the Media Foundation feature)";

/// Whether every DLL of [`MF_DLLS`] loads, as `loads` says: [`NO_MF`] when one does not.
pub fn mf_present_with(loads: &dyn Fn(&str) -> bool) -> Result<(), String> {
    if MF_DLLS.iter().all(|d| loads(d)) {
        Ok(())
    } else {
        Err(NO_MF.into())
    }
}

/// Whether Media Foundation can be called: checked before the first call, because a call into
/// a delay-loaded DLL that is not there ends the program. Asked of Windows once per process.
pub fn mf_present() -> Result<(), String> {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let found = *FOUND.get_or_init(|| mf_present_with(&dll_loads).is_ok());
    if found { Ok(()) } else { Err(NO_MF.into()) }
}

/// Whether System32's `name` loads. Kept loaded: the delay-load helper then finds it there.
fn dll_loads(name: &str) -> bool {
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    let wide = crate::util::wide(name);
    // SAFETY: a NUL-terminated name that outlives the call; the module is never freed.
    unsafe { LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok() }
}

/// Media Foundation started for this thread's recording: shut down when it goes, however the
/// recording ended.
struct Mf;
impl Mf {
    fn start() -> Result<Mf, String> {
        mf_present()?;
        // SAFETY: balanced by MFShutdown in Drop.
        unsafe { mf(MFStartup(MF_VERSION, MFSTARTUP_FULL), "start")? };
        Ok(Mf)
    }
}
impl Drop for Mf {
    fn drop(&mut self) {
        // SAFETY: balances the MFStartup in `start`.
        unsafe {
            let _ = MFShutdown();
        }
    }
}

/// A file that goes when this does: a recording in the clear never outlives its making
/// (unless it is kept: a recording made to a file the caller named).
/// While it lives the file is this process's recording in the making ([`LIVE`]: never swept,
/// removed by an aborting panic's hook).
struct Scratch(PathBuf, bool);
impl Scratch {
    fn new(path: &Path) -> Scratch {
        guard();
        LIVE.lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_or_insert_default()
            .insert(path.to_path_buf());
        Scratch(path.to_path_buf(), false)
    }
    fn keep(mut self) {
        self.1 = true;
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(live) = LIVE.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
            live.remove(&self.0);
        }
        if !self.1 {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

struct Writer {
    // (in this order: the sink writer is let go before Media Foundation is shut down)
    sink: IMFSinkWriter,
    _mf: Mf,
    stream: u32,
    /// The sound track (AAC), when the recording has sound, and the samples written to it.
    sound: Option<u32>,
    sound_samples: u64,
    w: u32,
    h: u32,
    frames: u32,
}

fn mf<T>(r: windows::core::Result<T>, what: &str) -> Result<T, String> {
    r.map_err(|e| format!("Recording ({what}): {}", e.message()))
}

impl Writer {
    fn create(path: &Path, w: u32, h: u32, fps: u32, with_sound: bool) -> Result<Writer, String> {
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let started = Mf::start()?;
        // SAFETY: Media Foundation objects used on this thread in order; every pointer passed is
        // a live local; the wide string outlives the call that reads it.
        unsafe {
            let mut attrs = None;
            mf(MFCreateAttributes(&mut attrs, 4), "attributes")?;
            let attrs = attrs.ok_or("Recording: no attributes")?;
            // the software H.264 encoder: the same on every PC, no GPU driver in the way
            mf(
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 0),
                "software",
            )?;
            mf(
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4),
                "mp4",
            )?;
            // no frames held back to look ahead: measured at 720p, the encoder then keeps about
            // 100 MB instead of 350 MB, and keeps to the bit rate asked (a picture that changes
            // whole every frame: 30 MB for two minutes instead of 115 MB)
            mf(attrs.SetUINT32(&MF_LOW_LATENCY, 1), "latency")?;
            let sink = mf(
                MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs),
                "file",
            )?;
            let out = mf(MFCreateMediaType(), "type")?;
            mf(out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "type")?;
            mf(out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264), "h264")?;
            mf(out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate(w, h)), "bitrate")?;
            mf(
                out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32),
                "type",
            )?;
            mf(out.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)), "size")?;
            mf(out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)), "rate")?;
            mf(out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)), "type")?;
            let stream = mf(sink.AddStream(&out), "stream")?;
            let input = mf(MFCreateMediaType(), "type")?;
            mf(input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video), "type")?;
            mf(input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32), "rgb")?;
            mf(
                input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32),
                "type",
            )?;
            mf(input.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)), "size")?;
            mf(input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)), "rate")?;
            mf(
                input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)),
                "type",
            )?;
            mf(sink.SetInputMediaType(stream, &input, None), "input")?;
            // the sound: AAC at 96 kbit/s from the 48 kHz stereo PCM the app's own loopback gives
            let sound = if with_sound {
                let rate = audio::RATE;
                let ch = u32::from(audio::CHANNELS);
                let aac = mf(MFCreateMediaType(), "type")?;
                mf(aac.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio), "type")?;
                mf(aac.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC), "aac")?;
                mf(aac.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate), "aac")?;
                mf(aac.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16), "aac")?;
                mf(aac.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch), "aac")?;
                mf(
                    aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 12_000),
                    "aac",
                )?;
                mf(aac.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0), "aac")?;
                let id = mf(sink.AddStream(&aac), "sound")?;
                let pcm = mf(MFCreateMediaType(), "type")?;
                mf(pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio), "type")?;
                mf(pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM), "pcm")?;
                mf(pcm.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate), "pcm")?;
                mf(pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16), "pcm")?;
                mf(pcm.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, ch), "pcm")?;
                mf(
                    pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, audio::FRAME as u32),
                    "pcm",
                )?;
                mf(
                    pcm.SetUINT32(
                        &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                        rate * audio::FRAME as u32,
                    ),
                    "pcm",
                )?;
                mf(sink.SetInputMediaType(id, &pcm, None), "sound input")?;
                Some(id)
            } else {
                None
            };
            mf(sink.BeginWriting(), "begin")?;
            Ok(Writer {
                sink,
                _mf: started,
                stream,
                sound,
                sound_samples: 0,
                w,
                h,
                frames: 0,
            })
        }
    }

    /// One frame at `at` from the start, lasting `dur`. Any size: scaled into the recording's
    /// with its shape kept, black bars round it (a window resized mid-recording was stretched
    /// to the first frame's shape as built).
    fn write(&mut self, img: &Image, at: Duration, dur: Duration) -> Result<(), String> {
        let boxed;
        let img = if (img.w, img.h) == (self.w, self.h) {
            img
        } else {
            boxed = capture::boxed(img, self.w, self.h)?;
            &boxed
        };
        let stride = (self.w * 4) as usize;
        let len = stride * self.h as usize;
        // SAFETY: the buffer holds `len` bytes, written once between Lock and Unlock.
        unsafe {
            let buf = mf(MFCreateMemoryBuffer(len as u32), "buffer")?;
            let mut p: *mut u8 = std::ptr::null_mut();
            mf(buf.Lock(&mut p, None, None), "buffer")?;
            // RGB32 is bottom-up in Media Foundation: the last row first
            for (y, row) in img.px.chunks_exact(stride).enumerate() {
                let to = (self.h as usize - 1 - y) * stride;
                std::ptr::copy_nonoverlapping(row.as_ptr(), p.add(to), stride);
            }
            mf(buf.Unlock(), "buffer")?;
            mf(buf.SetCurrentLength(len as u32), "buffer")?;
            let sample = mf(MFCreateSample(), "sample")?;
            mf(sample.AddBuffer(&buf), "sample")?;
            mf(sample.SetSampleTime((at.as_nanos() / 100) as i64), "sample")?;
            mf(
                sample.SetSampleDuration((dur.as_nanos() / 100).max(1) as i64),
                "sample",
            )?;
            mf(self.sink.WriteSample(self.stream, &sample), "write")?;
        }
        self.frames += 1;
        Ok(())
    }

    /// PCM (48 kHz s16 stereo) onto the sound track, right after what is there.
    fn write_sound(&mut self, pcm: &[u8]) -> Result<(), String> {
        let Some(id) = self.sound else { return Ok(()) };
        let pcm = &pcm[..pcm.len() - pcm.len() % audio::FRAME];
        if pcm.is_empty() {
            return Ok(());
        }
        let n = (pcm.len() / audio::FRAME) as u64;
        // SAFETY: the buffer holds `pcm.len()` bytes, written once between Lock and Unlock.
        unsafe {
            let buf = mf(MFCreateMemoryBuffer(pcm.len() as u32), "sound buffer")?;
            let mut p: *mut u8 = std::ptr::null_mut();
            mf(buf.Lock(&mut p, None, None), "sound buffer")?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr(), p, pcm.len());
            mf(buf.Unlock(), "sound buffer")?;
            mf(buf.SetCurrentLength(pcm.len() as u32), "sound buffer")?;
            let sample = mf(MFCreateSample(), "sound sample")?;
            mf(sample.AddBuffer(&buf), "sound sample")?;
            let at = self.sound_samples * 10_000_000 / u64::from(audio::RATE);
            mf(sample.SetSampleTime(at as i64), "sound sample")?;
            mf(
                sample.SetSampleDuration((n * 10_000_000 / u64::from(audio::RATE)) as i64),
                "sound sample",
            )?;
            mf(self.sink.WriteSample(id, &sample), "sound write")?;
        }
        self.sound_samples += n;
        Ok(())
    }

    /// Silence up to sample `to` (nothing when the track is already there).
    fn pad_sound(&mut self, to: u64) -> Result<(), String> {
        if to > self.sound_samples {
            let silence = vec![0u8; (to - self.sound_samples) as usize * audio::FRAME];
            self.write_sound(&silence)?;
        }
        Ok(())
    }

    /// The sound that arrived by `now` (the recording's clock) goes where it was HEARD: a chunk
    /// taken now ended now, so it begins its own length earlier, with silence before it where
    /// the app made none. `end`: the last call, the track is made whole up to there.
    ///
    /// As built every call wrote what had arrived right after what was there and THEN silence up
    /// to the frame's end - so the track always ran a frame ahead of the clock, and a sound that
    /// began after a quiet stretch (process loopback sends nothing while an app is quiet) was
    /// written a frame late; what was captured before the first frame was played at its start.
    fn feed_sound(
        &mut self,
        source: &mut dyn AudioSource,
        now: Duration,
        end: Option<Duration>,
    ) -> Result<(), String> {
        if self.sound.is_none() {
            return Ok(());
        }
        let rate = u64::from(audio::RATE);
        let pcm = source.take();
        let have = (pcm.len() / audio::FRAME) as u64;
        let now_s = (now.as_secs_f64() * rate as f64) as u64;
        // what was heard before the recording began is not part of it
        let skip = have.saturating_sub(now_s);
        let begin = now_s.saturating_sub(have);
        // a twentieth of a second of slack: the two clocks jitter, and a gap that small would
        // only click
        if have > skip && begin > self.sound_samples + rate / 20 {
            self.pad_sound(begin)?;
        }
        self.write_sound(&pcm[(skip as usize * audio::FRAME).min(pcm.len())..])?;
        match end {
            Some(end) => self.pad_sound((end.as_secs_f64() * rate as f64) as u64),
            // a long quiet: the track follows the picture within a second (the file interleaves
            // the two by time), never ahead of what may still arrive
            None if now_s > self.sound_samples + rate => self.pad_sound(now_s - rate / 2),
            None => Ok(()),
        }
    }

    fn finish(self) -> Result<(), String> {
        // SAFETY: the sink writer is ours and used on this thread.
        unsafe { mf(self.sink.Finalize(), "finish") }
    }
}
/// A recording of up to `seconds` made of `grab()`'s frames, `fps` a second, as MP4 bytes, and
/// how long it is. `grab` failing before the first frame is an error; later it ends the
/// recording early.
pub fn record(
    grab: impl FnMut() -> Result<Image, String>,
    seconds: f64,
    fps: u32,
    tmp: &Path,
) -> Result<(Vec<u8>, f64), String> {
    record_within(grab, seconds, fps, tmp, VIDEO_MAX_BYTES)
}

/// [`record`], ended early when the file nears `max_bytes`: the encoder is asked for
/// [`BITRATE`] but a picture that changes whole every frame makes it spend more, and two
/// minutes recorded only to be refused for their size would be two minutes lost.
///
/// A frame is stamped with the time it was taken, and the recording ends by the clock: a
/// capture slower than the frame rate gives fewer frames, never a longer wait or a video that
/// plays faster than what happened.
pub fn record_within(
    grab: impl FnMut() -> Result<Image, String>,
    seconds: f64,
    fps: u32,
    tmp: &Path,
    max_bytes: u64,
) -> Result<(Vec<u8>, f64), String> {
    record_av(grab, None, seconds, fps, tmp, max_bytes)
}

/// [`record_within`] with the sound of `sound` (AAC in the MP4, kept in time with the picture:
/// silence where the app made none).
pub fn record_av(
    grab: impl FnMut() -> Result<Image, String>,
    sound: Option<Box<dyn AudioSource>>,
    seconds: f64,
    fps: u32,
    tmp: &Path,
    max_bytes: u64,
) -> Result<(Vec<u8>, f64), String> {
    let took = record_into(grab, sound, seconds, fps, tmp, max_bytes)?;
    // the file is the screen in the clear: it goes once read, or when it can't be
    let scratch = Scratch::new(tmp);
    let bytes = std::fs::read(tmp).map_err(|e| format!("Recording: {e}"))?;
    drop(scratch);
    Ok((bytes, took))
}

/// The recording of [`record_av`] written to `path` and left there: its length in seconds. A
/// recording that fails leaves no file.
fn record_into(
    grab: impl FnMut() -> Result<Image, String>,
    sound: Option<Box<dyn AudioSource>>,
    seconds: f64,
    fps: u32,
    tmp: &Path,
    max_bytes: u64,
) -> Result<f64, String> {
    let plan = Plan {
        seconds: seconds.clamp(1.0, VIDEO_MAX_SECONDS),
        fps,
        max_bytes,
        max_edge: None,
        stills: 0,
    };
    Ok(record_core(grab, sound, &plan, tmp, &|| false)?.seconds)
}

/// What a recording is asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Its longest length (1 to [`RECORD_MAX_SECONDS`]).
    pub seconds: f64,
    /// Frames a second (1 to 10).
    pub fps: u32,
    /// It ends early as its file nears this.
    pub max_bytes: u64,
    /// The long edge of its frames ([`frame_size`]); None: 720p at most.
    pub max_edge: Option<u32>,
    /// How many stills spread over it to give back (0 to 4).
    pub stills: usize,
}

/// Why a recording ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Its length was up.
    Time,
    /// Its file neared the size limit.
    Size,
    /// It was asked to stop.
    Asked,
    /// A frame could not be had (the window closed, the session locked): why.
    Gone(String),
    /// The sound could not go on as asked (another program joined the app's process tree): why.
    Stopped(String),
}

impl End {
    pub fn said(&self) -> String {
        match self {
            End::Time => "its length was up".into(),
            End::Size => "the file neared its size limit".into(),
            End::Asked => "asked to stop".into(),
            End::Gone(why) => format!("no more frames ({why})"),
            End::Stopped(why) => why.clone(),
        }
    }
}

/// What a recording made.
#[derive(Clone, Debug)]
pub struct Made {
    /// Its length in seconds.
    pub seconds: f64,
    pub frames: u32,
    /// Its frames' size.
    pub w: u32,
    pub h: u32,
    pub end: End,
    /// Stills spread over it: (seconds from the start, JPEG).
    pub stills: Vec<(f64, Vec<u8>)>,
}

/// The longest side of a still [`Made::stills`] gives.
pub const STILL_EDGE: u32 = 960;
/// How many stills are kept while recording to pick the spread from.
const STILLS_KEPT: usize = 16;

/// Stills kept while recording: every `step`th frame (the step doubles as they pile up) and the
/// last one; picked evenly at the end.
struct Stills {
    want: usize,
    step: u32,
    kept: Vec<(u32, f64, Vec<u8>)>,
    last: Option<(u32, f64, Image)>,
}

impl Stills {
    fn new(want: usize) -> Stills {
        Stills {
            want,
            step: 1,
            kept: Vec::new(),
            last: None,
        }
    }

    fn encode(img: &Image) -> Option<Vec<u8>> {
        let (w, h) = capture::fit(img.w, img.h, STILL_EDGE);
        let small = capture::resize(img, w, h).ok()?;
        capture::encode(&small, capture::Format::Jpeg(80)).ok()
    }

    /// Frame `n`, taken `at` seconds in.
    fn offer(&mut self, n: u32, at: f64, img: Image) {
        if self.want == 0 {
            return;
        }
        if n.is_multiple_of(self.step)
            && let Some(j) = Stills::encode(&img)
        {
            self.kept.push((n, at, j));
            if self.kept.len() > STILLS_KEPT {
                let next = self.step * 2;
                self.kept.retain(|(i, ..)| i.is_multiple_of(next));
                self.step = next;
            }
        }
        self.last = Some((n, at, img));
    }

    fn finish(mut self) -> Vec<(f64, Vec<u8>)> {
        if self.want == 0 {
            return Vec::new();
        }
        if let Some((n, at, img)) = self.last.take()
            && self.kept.last().is_none_or(|(k, ..)| *k != n)
            && let Some(j) = Stills::encode(&img)
        {
            self.kept.push((n, at, j));
        }
        let times: Vec<f64> = self.kept.iter().map(|(_, at, _)| *at).collect();
        let pick = spread(&times, self.want);
        let mut kept: Vec<Option<(u32, f64, Vec<u8>)>> = self.kept.into_iter().map(Some).collect();
        pick.into_iter()
            .filter_map(|i| kept[i].take().map(|(_, at, j)| (at, j)))
            .collect()
    }
}

/// Which of the frames taken at `times` (ascending) are `want` stills spread over the whole:
/// the first and the last and evenly between (one: the middle). Never the same frame twice.
pub fn spread(times: &[f64], want: usize) -> Vec<usize> {
    if times.is_empty() || want == 0 {
        return Vec::new();
    }
    let (a, b) = (times[0], times[times.len() - 1]);
    let mut out: Vec<usize> = Vec::new();
    for i in 0..want.min(times.len()) {
        let target = if want == 1 {
            (a + b) / 2.0
        } else {
            a + (b - a) * i as f64 / (want - 1) as f64
        };
        let best = (0..times.len())
            .filter(|j| !out.contains(j))
            .min_by(|&x, &y| {
                (times[x] - target)
                    .abs()
                    .total_cmp(&(times[y] - target).abs())
            });
        if let Some(j) = best {
            out.push(j);
        }
    }
    out.sort_unstable();
    out
}

/// A recording of `grab()`'s frames with `sound` to `path`, as `plan` asks, until its length
/// is up, its file nears `plan.max_bytes`, a frame can't be had, or `stop()` says so (asked
/// once a frame: an ended request, the server going). A recording that fails leaves no file.
///
/// A frame is stamped with the time it was taken, and the recording ends by the clock: a
/// capture slower than the frame rate gives fewer frames, never a longer wait or a video that
/// plays faster than what happened.
pub fn record_core(
    mut grab: impl FnMut() -> Result<Image, String>,
    mut sound: Option<Box<dyn AudioSource>>,
    plan: &Plan,
    path: &Path,
    stop: &dyn Fn() -> bool,
) -> Result<Made, String> {
    let seconds = plan.seconds.clamp(1.0, RECORD_MAX_SECONDS);
    let fps = plan.fps.clamp(1, 10);
    let first = grab()?;
    let (w, h) = frame_size(first.w, first.h, plan.max_edge);
    // the file is the screen in the clear: it goes however this ends (a frame that fails to
    // write, a file that can't be finished or read)
    let scratch = Scratch::new(path);
    let mut writer = Writer::create(path, w, h, fps, sound.is_some())?;
    let mut stills = Stills::new(plan.stills.min(4));
    let step = Duration::from_secs_f64(1.0 / f64::from(fps));
    let length = Duration::from_secs_f64(seconds);
    let start = Instant::now();
    let mut next = Some(first);
    let mut n = 0u32;
    let mut last = Duration::ZERO;
    // where on the recording's clock the sound a source gave was heard by
    let heard = |src: &dyn AudioSource| {
        src.heard_until()
            .map(|u| u.saturating_duration_since(start))
            .unwrap_or_else(|| start.elapsed())
    };
    let end = loop {
        let at = if n == 0 {
            Duration::ZERO
        } else {
            start.elapsed().max(last + Duration::from_millis(1))
        };
        let img = match next.take() {
            Some(i) => i,
            None => match grab() {
                Ok(i) => i,
                Err(why) => break End::Gone(why),
            },
        };
        writer.write(&img, at, step)?;
        stills.offer(n, at.as_secs_f64(), img);
        let mut sound_ended = None;
        if let Some(src) = sound.as_mut() {
            let now = heard(&**src);
            writer.feed_sound(src.as_mut(), now, None)?;
            sound_ended = src.ended();
        }
        last = at;
        n += 1;
        if let Some(why) = sound_ended {
            break End::Stopped(why);
        }
        let due = step * n;
        if due >= length || start.elapsed() >= length {
            break End::Time;
        }
        // once a second: what is on disk so far, and three seconds more at this rate, against
        // the limit (the writer holds a little back, and the index is written at the end)
        if n.is_multiple_of(fps) {
            let so_far = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let ahead = so_far / u64::from(n) * u64::from(fps) * 3 + (256 << 10);
            if so_far + ahead > plan.max_bytes {
                break End::Size;
            }
        }
        if stop() {
            break End::Asked;
        }
        if let Some(wait) = (start + due).checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    };
    if let Some(src) = sound.as_mut() {
        let now = heard(&**src);
        writer.feed_sound(src.as_mut(), now, Some(last + step))?;
    }
    writer.finish()?;
    scratch.keep();
    Ok(Made {
        seconds: (last + step).as_secs_f64(),
        frames: n,
        w,
        h,
        end,
        stills: stills.finish(),
    })
}

/// Eight random bytes as hex: a name nobody else picks.
pub fn hex8() -> String {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// How long a file of ours may lie in the clear before [`sweep`] takes it for one a killed run
/// left (a recording's own are gone within its two minutes).
pub const STALE: Duration = Duration::from_secs(600);

/// The start of a recording's file name in `%TEMP%` (`<temp prefix>-rec-`), where recordings
/// were made before [`scratch_dir`]: swept for what an older run left there.
pub fn rec_prefix() -> String {
    crate::ext::brand().temp("rec-")
}

/// Remove the files in `dir` named `<prefix>...<suffix>` and written more than [`STALE`] ago:
/// a recording or a hand-over file left by a run that was killed in the middle.
pub fn sweep(dir: &Path, prefix: &str, suffix: &str) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut gone = 0;
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with(prefix) && name.ends_with(suffix)) {
            continue;
        }
        let old = std::fs::symlink_metadata(e.path())
            .ok()
            .filter(|m| !m.is_dir())
            .and_then(|m| m.modified().ok())
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if old && std::fs::remove_file(e.path()).is_ok() {
            gone += 1;
        }
    }
    gone
}

/// The sound of a recording.
pub enum Sound {
    /// None: a region or a screen has no app of its own, and the owner's own sound is never in it.
    None,
    /// The sound of this process and what it started (WASAPI process loopback), the app muted
    /// on the speakers meanwhile where this PC shows that keeps its sound ([`audio::hush_proof`]).
    App(u32),
    /// [`Sound::App`] with the app still heard on the speakers (nothing muted).
    Heard(u32),
    /// No sound track, none asked for.
    Off,
    /// A source handed in (tests, a caller with a sound of its own).
    Source(Box<dyn AudioSource>),
}

/// Said with a recording whose app could not be muted on this PC's speakers while it was made
/// (`audio::hush_proof`: muting it here would have taken its sound out of the recording).
pub const HEARD: &str = " (the app was also heard on this PC's speakers)";

/// The source of `sound`, and what a recording's description says of its sound ("" when the
/// app's sound is in it and nobody heard it).
pub fn open_sound(sound: Sound) -> (Option<Box<dyn AudioSource>>, String) {
    let mut no_sound = String::new();
    let src: Option<Box<dyn AudioSource>> = match sound {
        Sound::None => {
            no_sound = " (no sound: a screen or region has no app of its own)".into();
            None
        }
        Sound::Off => None,
        Sound::Source(s) => Some(s),
        Sound::App(pid) => match audio::AppAudio::open(pid) {
            Ok(a) => {
                // not muted on a PC with speakers: the owner hears it, and is told
                if !a.hushed() && audio::hush_proof() == audio::HushProof::Not {
                    no_sound = HEARD.into();
                }
                Some(Box::new(a))
            }
            Err(why) => {
                no_sound = format!(" (no sound: {why})");
                None
            }
        },
        Sound::Heard(pid) => match audio::AppAudio::open_with(pid, false) {
            Ok(a) => Some(Box::new(a)),
            Err(why) => {
                no_sound = format!(" (no sound: {why})");
                None
            }
        },
    };
    (src, no_sound)
}

/// What a recording came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    /// Its length.
    pub seconds: f64,
    /// Whether it has a sound track.
    pub with_sound: bool,
    /// What to say of its sound: "" or " (no sound: ...)" or [`HEARD`].
    pub note: String,
}

/// A recording of up to `seconds` of `grab()`'s frames with `sound`, as MP4 bytes: made in a
/// file in [`scratch_dir`] that is gone however the recording ends.
pub fn record_bytes(
    grab: impl FnMut() -> Result<Image, String>,
    sound: Sound,
    seconds: f64,
    fps: u32,
    max_bytes: u64,
) -> Result<(Vec<u8>, Recorded), String> {
    sweep_scratch();
    let tmp = scratch_file()?;
    let (src, note) = open_sound(sound);
    let with_sound = src.is_some();
    let (bytes, took) = record_av(grab, src, seconds, fps, &tmp, max_bytes)?;
    Ok((
        bytes,
        Recorded {
            seconds: took,
            with_sound,
            note,
        },
    ))
}

/// A recording of up to `seconds` (at most [`VIDEO_MAX_SECONDS`], ended early near
/// [`VIDEO_MAX_BYTES`]) of `grab()`'s frames, `fps` a second, with `sound`, written to `out` as
/// an MP4 (H.264, AAC). A recording that fails leaves no file at `out`.
pub fn record_file(
    grab: impl FnMut() -> Result<Image, String>,
    sound: Sound,
    seconds: f64,
    fps: u32,
    out: &Path,
) -> Result<Recorded, String> {
    let (src, note) = open_sound(sound);
    let with_sound = src.is_some();
    let took = record_into(grab, src, seconds, fps, out, VIDEO_MAX_BYTES)?;
    Ok(Recorded {
        seconds: took,
        with_sound,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{
        Late, Tone, decoded_sound, decoded_sound_from, first_frame, green, noise,
    };
    use crate::util::Rect;

    /// Whether Media Foundation's H.264 encoder is here; when not, `test` says it is skipped.
    fn encoder(test: &str) -> bool {
        crate::testkit::has(crate::testkit::Need::Encoder, test)
    }

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let p = std::env::temp_dir().join(format!("clippy-media-{}", hex8()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn without_media_foundation_record_answers_what_to_install_instead_of_calling_it() {
        let asked = std::cell::RefCell::new(Vec::new());
        let missing = |dll: &str| {
            asked.borrow_mut().push(dll.to_string());
            dll != "mfreadwrite.dll"
        };
        let e = mf_present_with(&missing).unwrap_err();
        assert!(e.contains("record needs Media Foundation") && e.contains("Media Feature Pack"));
        assert!(
            e.contains("Windows Server: add the Media Foundation feature"),
            "{e}"
        );
        assert_eq!(*asked.borrow(), ["mfplat.dll", "mfreadwrite.dll"]);
        assert!(mf_present_with(&|_| false).is_err());
        assert_eq!(mf_present_with(&|_| true), Ok(()));
        // and this PC's answer agrees with its DLLs (both are in System32 here or neither)
        let here = MF_DLLS.iter().all(|d| dll_loads(d));
        assert_eq!(mf_present().is_ok(), here);
    }

    #[test]
    fn media_foundation_is_not_a_load_time_import_of_the_program() {
        // the test program is linked as the bin is: were mfplat.dll a load-time import, a
        // Windows without it would not start this test at all; here, read our own import table
        let exe = std::env::current_exe().unwrap();
        let (load, delay) = crate::testkit::pe_imports(&std::fs::read(&exe).unwrap()).unwrap();
        for dll in MF_DLLS {
            assert!(
                !load.iter().any(|d| d.eq_ignore_ascii_case(dll)),
                "{dll} imported at load time: {load:?}"
            );
            assert!(
                delay.iter().any(|d| d.eq_ignore_ascii_case(dll)),
                "{dll} not delay-loaded: {delay:?}"
            );
        }
    }

    #[test]
    fn a_recording_is_720p_at_most_even_sided_and_h264_in_an_mp4() {
        if !encoder("a_recording_is_720p_at_most_even_sided") {
            return;
        }
        assert_eq!(video_size(1920, 1080), (1280, 720));
        assert_eq!(video_size(3840, 2160), (1280, 720));
        assert_eq!(video_size(1080, 1920), (720, 1280));
        assert_eq!(video_size(801, 601), (800, 600));
        assert_eq!(video_size(300, 200), (300, 200));
        let t = Tmp::new();
        let mut n = 0u32;
        let mut grab = || {
            n += 1;
            let mut img = Image::new(640, 360);
            img.fill(Rect::new(0, 0, 640, 360), [(n * 40 % 255) as u8, 90, 200]);
            Ok(img)
        };
        let (bytes, took) = record(&mut grab, 1.0, 5, &t.0.join("r.mp4")).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|w| w == b"moov") && bytes.windows(4).any(|w| w == b"avc1"));
        assert!((0.8..=1.4).contains(&took), "{took}");
        assert!(bytes.len() < 400_000, "{}", bytes.len());
        assert!(!t.0.join("r.mp4").exists());
    }
    #[test]
    fn a_recording_carries_the_sound_of_the_app_as_aac_in_time_with_the_picture() {
        if !encoder("a_recording_carries_the_sound_of_the_app") {
            return;
        }
        crate::util::process_setup();
        let t = Tmp::new();
        let source = Tone {
            began: Instant::now(),
            made: 0,
            loud: true,
        };
        let (bytes, took) = record_av(
            green(),
            Some(Box::new(source)),
            2.0,
            5,
            &t.0.join("a.mp4"),
            VIDEO_MAX_BYTES,
        )
        .unwrap();
        assert!(
            bytes.windows(4).any(|w| w == b"mp4a") && bytes.windows(4).any(|w| w == b"avc1"),
            "an AAC track beside the H.264 one"
        );
        let out = t.0.join("out.mp4");
        std::fs::write(&out, &bytes).unwrap();
        let (seconds, peak, power) = decoded_sound(&out).expect("a sound track");
        assert!(
            (seconds - took).abs() < 0.35,
            "sound {seconds} s, picture {took} s"
        );
        assert!(peak > 4_000, "the tone is in the file: peak {peak}");
        assert!(
            power > 1.0e6,
            "and it is loud for as long as it plays: {power}"
        );
        // the app's own checks take it: still an H.264 MP4 with its picture first
        assert!(bytes.len() < 300_000, "{}", bytes.len());
    }
    /// (review) A sound is heard in the video WHEN it was made. As built the track was filled
    /// with silence a frame ahead of the clock, so a sound that began after a quiet stretch
    /// came a frame late (0.5 s here, at 2 frames a second), and what the app played before
    /// the recording began was played at its start.
    #[test]
    fn a_sound_that_begins_later_is_heard_when_it_began() {
        if !encoder("a_sound_that_begins_later_is_heard_when_it_began") {
            return;
        }
        crate::util::process_setup();
        let t = Tmp::new();
        // sound from BEFORE the recording (a source opened 0.4 s early): not in it
        let early = Tone {
            began: Instant::now() - Duration::from_millis(400),
            made: 0,
            loud: true,
        };
        let (bytes, _) = record_av(
            green(),
            Some(Box::new(early)),
            1.5,
            2,
            &t.0.join("e.mp4"),
            VIDEO_MAX_BYTES,
        )
        .unwrap();
        let out = t.0.join("e-out.mp4");
        std::fs::write(&out, &bytes).unwrap();
        let (seconds, ..) = decoded_sound_from(&out).expect("a sound track");
        assert!(
            seconds < 1.5 + 0.35,
            "nothing from before the start is added: {seconds} s"
        );
        // quiet for 1.2 s, then a tone: 2 frames a second, so a frame is half a second
        let late = Late {
            began: Instant::now(),
            quiet: 1.2,
            made: 0,
        };
        let (bytes, took) = record_av(
            green(),
            Some(Box::new(late)),
            3.0,
            2,
            &t.0.join("l.mp4"),
            VIDEO_MAX_BYTES,
        )
        .unwrap();
        let out = t.0.join("l-out.mp4");
        std::fs::write(&out, &bytes).unwrap();
        let (seconds, _, _, loud_at) = decoded_sound_from(&out).expect("a sound track");
        let loud_at = loud_at.expect("the tone is in it");
        assert!(
            (loud_at - 1.2).abs() < 0.2,
            "the tone began at 1.2 s and is heard at {loud_at:.2} s"
        );
        assert!(
            (seconds - took).abs() < 0.35,
            "sound {seconds} s, picture {took} s"
        );
    }

    #[test]
    fn an_app_that_makes_no_sound_gives_a_whole_silent_track_not_a_gap() {
        if !encoder("an_app_that_makes_no_sound_gives_a_whole_silent_track") {
            return;
        }
        crate::util::process_setup();
        let t = Tmp::new();
        let source = Tone {
            began: Instant::now(),
            made: 0,
            loud: false,
        };
        let (bytes, took) = record_av(
            green(),
            Some(Box::new(source)),
            1.5,
            5,
            &t.0.join("s.mp4"),
            VIDEO_MAX_BYTES,
        )
        .unwrap();
        let out = t.0.join("out.mp4");
        std::fs::write(&out, &bytes).unwrap();
        let (seconds, peak, _) = decoded_sound(&out).expect("a sound track");
        assert!(peak < 50, "silence: peak {peak}");
        assert!(
            (seconds - took).abs() < 0.35,
            "sound {seconds} s, picture {took} s"
        );
        // and a recording with no source at all has no sound track to play
        let (plain, _) = record(green(), 1.0, 5, &t.0.join("p.mp4")).unwrap();
        assert!(!plain.windows(4).any(|w| w == b"mp4a"));
    }
    #[test]
    fn a_recordings_picture_is_the_right_way_up_and_the_right_colours() {
        if !encoder("a_recordings_picture_is_the_right_way_up") {
            return;
        }
        let t = Tmp::new();
        // red on top, blue below: upside down or red/blue swapped would show at once
        let mut grab = || {
            let mut img = Image::new(320, 240);
            img.fill(Rect::new(0, 0, 320, 120), [0, 0, 255]); // BGR: red
            img.fill(Rect::new(0, 120, 320, 240), [255, 0, 0]); // blue
            Ok(img)
        };
        let path = t.0.join("up.mp4");
        let (bytes, _) = record(&mut grab, 1.0, 2, &path).unwrap();
        let file = t.0.join("read.mp4");
        std::fs::write(&file, &bytes).unwrap();
        let (w, h, stride, nv12) = first_frame(&file);
        assert_eq!((w, h), (320, 240));
        // (Cb, Cr) of the chroma sample over pixel x, y: red is low Cb / high Cr, blue the reverse
        let chroma = |x: usize, y: usize| {
            let i = stride * h as usize + (y / 2) * stride + (x / 2) * 2;
            (i32::from(nv12[i]), i32::from(nv12[i + 1]))
        };
        let (cb, cr) = chroma(160, 30);
        assert!(cb < 140 && cr > 200, "top should be red: Cb {cb} Cr {cr}");
        let (cb, cr) = chroma(160, 210);
        assert!(
            cb > 200 && cr < 150,
            "bottom should be blue: Cb {cb} Cr {cr}"
        );
    }

    #[test]
    fn a_failing_grab_ends_a_recording_early_and_fails_one_that_never_began() {
        if !encoder("a_failing_grab_ends_a_recording_early") {
            return;
        }
        let t = Tmp::new();
        let mut n = 0;
        let mut grab = || {
            n += 1;
            if n > 3 {
                Err("window gone".to_string())
            } else {
                Ok(Image::new(64, 64))
            }
        };
        let (bytes, took) = record(&mut grab, 10.0, 10, &t.0.join("a.mp4")).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(took < 1.0, "{took}");
        let mut none = || Err::<Image, _>("no window".to_string());
        assert_eq!(
            record(&mut none, 2.0, 5, &t.0.join("b.mp4")).unwrap_err(),
            "no window"
        );
    }

    #[test]
    fn a_recording_that_breaks_leaves_no_file_of_the_screen_behind() {
        if !encoder("a_recording_that_breaks_leaves_no_file") {
            return;
        }
        let t = Tmp::new();
        // the second frame can't be written (a picture with no size): the recording fails, and
        // what it had written of the screen, in the clear, goes with it
        let mut n = 0;
        let mut grab = || {
            n += 1;
            Ok(if n == 1 {
                Image::new(64, 64)
            } else {
                Image {
                    w: 0,
                    h: 0,
                    px: Vec::new(),
                }
            })
        };
        let path = t.0.join("broken.mp4");
        assert!(record(&mut grab, 5.0, 10, &path).is_err());
        assert!(!path.exists(), "the half-made recording was left behind");
        // one that can't even be started (no such folder) fails without a file too
        let mut ok = || Ok(Image::new(64, 64));
        let nowhere = t.0.join("no-such-folder").join("x.mp4");
        assert!(record(&mut ok, 1.0, 5, &nowhere).is_err());
        // Media Foundation was started and shut down in step each time: it still records
        let (bytes, _) = record(&mut ok, 1.0, 2, &t.0.join("after.mp4")).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 0);
    }

    #[test]
    fn a_recording_ends_early_when_its_file_nears_the_limit() {
        if !encoder("a_recording_ends_early_when_its_file_nears_the_limit") {
            return;
        }
        let t = Tmp::new();
        let stills = [noise(1280, 720, 1), noise(1280, 720, 2)];
        let mut n = 0;
        let mut grab = || {
            n += 1;
            Ok(stills[n % 2].clone())
        };
        // six seconds asked, a limit the file on disk passes within the first: it stops there,
        // whole and under the limit, instead of recording on to be refused
        let limit = 3 << 20;
        let (bytes, took) = record_within(&mut grab, 6.0, 5, &t.0.join("big.mp4"), limit).unwrap();
        assert!(took < 3.0, "{took} s recorded past a {limit} byte limit");
        assert!((bytes.len() as u64) < limit, "{}", bytes.len());
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|w| w == b"moov"), "finished whole");
    }

    #[test]
    fn a_slow_capture_gives_fewer_frames_not_a_longer_recording() {
        if !encoder("a_slow_capture_gives_fewer_frames") {
            return;
        }
        let t = Tmp::new();
        // each frame takes 0.3 s to capture at 10 frames a second asked: one second is still
        // one second, by the clock and in the video
        let mut grabs = 0;
        let mut grab = || {
            grabs += 1;
            if grabs > 1 {
                std::thread::sleep(Duration::from_millis(300));
            }
            Ok(Image::new(64, 64))
        };
        let began = Instant::now();
        let (_, took) = record(&mut grab, 1.0, 10, &t.0.join("slow.mp4")).unwrap();
        let wall = began.elapsed().as_secs_f64();
        assert!(grabs <= 5, "{grabs} frames");
        // (the last frame was taken 0.3 s before the second was up)
        assert!((0.7..=1.5).contains(&took), "video of {took} s");
        assert!(wall < 2.5, "{wall} s for a one second recording");
    }

    /// A recording made to a file stays there, whole, with its sound; one that fails leaves
    /// no file.
    #[test]
    fn a_recording_to_a_file_is_left_there_and_a_failed_one_is_not() {
        if !encoder("a_recording_to_a_file_is_left_there") {
            return;
        }
        crate::util::process_setup();
        let t = Tmp::new();
        let out = t.0.join("kept.mp4");
        let tone = Tone {
            began: Instant::now(),
            made: 0,
            loud: true,
        };
        let r = record_file(green(), Sound::Source(Box::new(tone)), 1.0, 5, &out).unwrap();
        assert!(r.with_sound && r.note.is_empty(), "{r:?}");
        assert!((0.8..=1.4).contains(&r.seconds), "{r:?}");
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|w| w == b"mp4a") && bytes.windows(4).any(|w| w == b"avc1"));
        // (the decoder gives H.264's 16-row blocks: 360 rows come back as up to 368)
        let (w, h, ..) = first_frame(&out);
        assert!(w == 640 && (360..=368).contains(&h), "{w} x {h}");
        let silent = record_file(green(), Sound::None, 1.0, 5, &t.0.join("plain.mp4")).unwrap();
        assert!(
            !silent.with_sound && silent.note.contains("no sound"),
            "{silent:?}"
        );
        let mut none = || Err::<Image, _>("no window".to_string());
        let failed = t.0.join("failed.mp4");
        assert!(record_file(&mut none, Sound::None, 1.0, 5, &failed).is_err());
        assert!(!failed.exists());
        // and the bytes form leaves nothing in %TEMP%
        let (bytes, r) = record_bytes(green(), Sound::None, 1.0, 5, VIDEO_MAX_BYTES).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(!r.with_sound);
    }

    #[test]
    fn a_recording_ends_on_time_when_asked_or_when_frames_stop_and_says_which() {
        if !encoder("a_recording_ends_on_time") {
            return;
        }
        let t = Tmp::new();
        let plan = |seconds: f64, fps: u32| Plan {
            seconds,
            fps,
            max_bytes: VIDEO_MAX_BYTES,
            max_edge: Some(1280),
            stills: 0,
        };
        let m = record_core(green(), None, &plan(1.0, 5), &t.0.join("a.mp4"), &|| false).unwrap();
        assert_eq!(m.end, End::Time);
        assert_eq!((m.w, m.h), (640, 360));
        assert!((4..=6).contains(&m.frames), "{m:?}");
        // asked to stop after the third frame: it ends there, whole, well before its length
        let asked = std::cell::Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() >= 3
        };
        let began = Instant::now();
        let m = record_core(green(), None, &plan(30.0, 10), &t.0.join("b.mp4"), &stop).unwrap();
        assert_eq!((m.end.clone(), m.frames), (End::Asked, 3));
        assert!(began.elapsed() < Duration::from_secs(2));
        let bytes = std::fs::read(t.0.join("b.mp4")).unwrap();
        assert!(bytes.windows(4).any(|w| w == b"moov"), "finished whole");
        // the window closed: the reason is kept
        let mut n = 0;
        let gone = || {
            n += 1;
            if n > 2 {
                Err("window 0x1234: no such window (closed?)".to_string())
            } else {
                Ok(Image::new(64, 64))
            }
        };
        let m = record_core(gone, None, &plan(10.0, 10), &t.0.join("c.mp4"), &|| false).unwrap();
        assert!(
            matches!(&m.end, End::Gone(w) if w.contains("closed")),
            "{m:?}"
        );
        assert!(m.end.said().contains("closed"));
    }

    #[test]
    fn a_recording_gives_stills_spread_over_it() {
        if !encoder("a_recording_gives_stills_spread_over_it") {
            return;
        }
        crate::util::process_setup();
        let t = Tmp::new();
        let plan = Plan {
            seconds: 2.0,
            fps: 10,
            max_bytes: VIDEO_MAX_BYTES,
            max_edge: Some(1280),
            stills: 3,
        };
        let mut n = 0u32;
        let grab = || {
            n += 1;
            let mut img = Image::new(1600, 900);
            img.fill(Rect::new(0, 0, 1600, 900), [(n * 10 % 255) as u8, 90, 200]);
            Ok(img)
        };
        let m = record_core(grab, None, &plan, &t.0.join("s.mp4"), &|| false).unwrap();
        assert_eq!((m.w, m.h), (1280, 720), "the long edge asked");
        assert_eq!(
            m.stills.len(),
            3,
            "{:?}",
            m.stills.iter().map(|s| s.0).collect::<Vec<_>>()
        );
        let times: Vec<f64> = m.stills.iter().map(|s| s.0).collect();
        assert!(
            times[0] < 0.05 && times[2] > 1.6 && times[0] < times[1] && times[1] < times[2],
            "{times:?}"
        );
        let still = capture::decode(&m.stills[1].1).unwrap();
        assert_eq!((still.w, still.h), (STILL_EDGE, 540));
    }

    #[test]
    fn stills_are_picked_first_last_and_evenly_between() {
        let times: Vec<f64> = (0..=10).map(f64::from).collect();
        assert_eq!(spread(&times, 1), vec![5]);
        assert_eq!(spread(&times, 2), vec![0, 10]);
        assert_eq!(spread(&times, 3), vec![0, 5, 10]);
        assert_eq!(spread(&times, 4), vec![0, 3, 7, 10]);
        assert_eq!(spread(&[0.0, 0.2], 4), vec![0, 1], "never one frame twice");
        assert!(spread(&[], 3).is_empty() && spread(&times, 0).is_empty());
    }

    #[test]
    fn a_frame_size_keeps_the_long_edge_asked_and_even_sides() {
        assert_eq!(frame_size(1920, 1080, Some(1280)), (1280, 720));
        assert_eq!(frame_size(1500, 1001, Some(1280)), (1280, 854));
        assert_eq!(frame_size(801, 601, Some(1280)), (800, 600), "never grown");
        assert_eq!(frame_size(3840, 2160, Some(1920)), (1920, 1080));
        assert_eq!(frame_size(1080, 1920, None), (720, 1280), "720p at most");
        assert!(bitrate(1920, 1080) > BITRATE && bitrate(1280, 720) == BITRATE);
        assert_eq!(bitrate(640, 360), BITRATE);
    }

    /// As built a recording's file in `%TEMP%` went by a `Drop` that runs on neither a kill nor
    /// an aborting panic, and only posting swept. The scratch folder is swept at every start of
    /// what a dead run left, never what a live one is writing.
    #[test]
    fn the_scratch_folder_keeps_live_recordings_and_sweeps_what_a_dead_run_left() {
        let old = SCRATCH_STALE + Duration::from_secs(1);
        let young = Duration::from_secs(30);
        let alive = |pid: u32, born: u64| (pid, born) == (500, 77);
        assert_eq!(scratch_owner("rec-500-77-0011aabb.mp4"), Some((500, 77)));
        assert_eq!(scratch_owner("holiday.mp4"), None);
        // another clippy that is still running: its file stays however old
        assert!(!scratch_stale("rec-500-77-ab.mp4", old, false, 42, alive));
        // that pid is a new process now (another birth): its maker is gone
        assert!(scratch_stale("rec-500-12-ab.mp4", old, false, 42, alive));
        // dead maker, but written just now: left (a moment's grace)
        assert!(!scratch_stale("rec-600-1-ab.mp4", young, false, 42, alive));
        // this process's own: kept while it records into it, swept once it is not
        assert!(!scratch_stale("rec-42-1-ab.mp4", old, true, 42, alive));
        assert!(scratch_stale("rec-42-1-ab.mp4", old, false, 42, alive));
        // a file of this process made through the real path is in the folder and named for it
        let p = scratch_file().unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert_eq!(scratch_owner(&name).map(|o| o.0), Some(std::process::id()));
        assert!(p.starts_with(scratch_dir()));
        // a recording in the making is named live while it is made, and not after
        let t = Tmp::new();
        let f = t.0.join("live.mp4");
        std::fs::write(&f, b"x").unwrap();
        let s = Scratch::new(&f);
        let is_live = || {
            LIVE.lock()
                .unwrap()
                .as_ref()
                .is_some_and(|l| l.contains(&f))
        };
        assert!(is_live());
        s.keep();
        assert!(!is_live() && f.exists(), "kept, and no longer live");
        // the panic hook's work: the live files go (a set of this test's own: other tests'
        // recordings run in parallel in this process)
        let mine = Mutex::new(Some(HashSet::from([f.clone()])));
        remove_live(&mine);
        assert!(!f.exists(), "removed by the hook's cleanup");
    }

    /// The sweep on real files: a dead run's old file goes, this process's own old one goes when
    /// it is not being recorded into, a live one, a young one and a running process's stay. A
    /// process that has exited is not running though a handle to it is still open (as built a
    /// handle kept its start time readable and it counted as alive).
    #[test]
    fn the_scratch_sweep_takes_what_dead_runs_left_and_nothing_live() {
        use std::os::windows::process::CommandExt;
        let t = Tmp::new();
        let old = SCRATCH_STALE + Duration::from_secs(5);
        let me = std::process::id();
        let mine = crate::private::created(me);
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 30 127.0.0.1 >nul"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .unwrap();
        let kid = child.id();
        let kid_born = crate::private::created(kid);
        assert!(alive(kid, kid_born) && alive(me, mine));
        let dead = t.0.join("rec-1-1-aa.mp4");
        let own_done = t.0.join(format!("rec-{me}-{mine}-bb.mp4"));
        let own_live = t.0.join(format!("rec-{me}-{mine}-cc.mp4"));
        let young = t.0.join("rec-1-1-dd.mp4");
        let running = t.0.join(format!("rec-{kid}-{kid_born}-ee.mp4"));
        for f in [&dead, &own_done, &own_live, &running] {
            aged(f, old);
        }
        aged(&young, Duration::from_secs(10));
        let live = HashSet::from([own_live.clone()]);
        assert_eq!(sweep_scratch_in(&t.0, &live, me, alive), 2);
        assert!(!dead.exists() && !own_done.exists());
        assert!(own_live.exists() && young.exists() && running.exists());
        // the program that made it exits; this test still holds a handle to it
        let _ = child.kill();
        let _ = child.wait();
        assert!(!alive(kid, kid_born), "an exited process is not alive");
        assert_eq!(sweep_scratch_in(&t.0, &live, me, alive), 1);
        assert!(!running.exists());
        drop(child);
    }

    fn aged(path: &Path, age: Duration) {
        std::fs::write(path, b"x").unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    #[test]
    fn what_a_killed_run_left_in_the_clear_goes_at_the_next_sweep() {
        let t = Tmp::new();
        let old = STALE + Duration::from_secs(60);
        let rec = rec_prefix();
        aged(&t.0.join(format!("{rec}0011.mp4")), old);
        aged(&t.0.join(format!("{rec}2233.mp4")), Duration::from_secs(30));
        aged(&t.0.join("holiday.mp4"), old);
        assert_eq!(sweep(&t.0, &rec, ".mp4"), 1);
        assert!(!t.0.join(format!("{rec}0011.mp4")).exists());
        assert!(t.0.join(format!("{rec}2233.mp4")).exists() && t.0.join("holiday.mp4").exists());
        assert_eq!(sweep(&t.0.join("nowhere"), "", ".bin"), 0);
    }

    /// What a recording costs this process: CPU of one core, peak private memory, the file's
    /// size. `CLIPPY_MEDIA_MEASURE=<seconds>`; `CLIPPY_MEDIA_SOURCE=screen` records the REAL screen
    /// (nothing is posted, the file is removed; fails while Windows is locked), `motion` a
    /// 1920 x 1080 picture that changes whole every frame (a game or a replay playing: the
    /// encoder's worst), anything else a still 1920 x 1080 desktop with one moving window. Run
    /// by hand: `cargo test --release -p clippy-desktop measure -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        crate::util::process_setup();
        let seconds: f64 = std::env::var("CLIPPY_MEDIA_MEASURE")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10.0);
        let source = std::env::var("CLIPPY_MEDIA_SOURCE").unwrap_or_default();
        let cpu = || {
            let (mut c, mut e, mut k, mut u) = (
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
                FILETIME::default(),
            );
            // SAFETY: four live out-pointers for this process's own times.
            unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }
                .unwrap();
            let t = |f: FILETIME| {
                (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e7
            };
            t(k) + t(u)
        };
        // pictures made before the clock starts: a desktop of text-like noise, and four whole
        // different frames to cycle through
        let noise = |seed: u32| {
            let mut img = Image::new(1920, 1080);
            let mut x = seed;
            for px in img.px.as_chunks_mut::<4>().0 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let v = if (x >> 24).is_multiple_of(5) { 30 } else { 235 };
                *px = [v, v, (x >> 16) as u8 | 0x80, 255];
            }
            img
        };
        let stills: Vec<Image> = (1..=4).map(noise).collect();
        let t = Tmp::new();
        let growing = t.0.join("m.mp4");
        let args = serde_json::json!({});
        let (mut grabs, mut in_grab, mut size) = (0u32, Duration::ZERO, (0, 0));
        let mut grab = || {
            let began = Instant::now();
            let img = match source.as_str() {
                "screen" => crate::tools::run::frame(&args)?,
                "motion" => stills[grabs as usize % stills.len()].clone(),
                _ => {
                    let mut img = stills[0].clone();
                    let x = (grabs as i32 * 37) % 1400;
                    img.fill(Rect::new(x, 300, x + 420, 620), [200, 120, 40]);
                    img
                }
            };
            in_grab += began.elapsed();
            grabs += 1;
            size = (img.w, img.h);
            if grabs % DEFAULT_FPS == 0 && grabs <= 30 {
                let on_disk = std::fs::metadata(&growing).map(|m| m.len()).unwrap_or(0);
                println!("  after {grabs} frames: {} KB on disk", on_disk / 1024);
            }
            Ok(img)
        };
        let (cpu0, began) = (cpu(), Instant::now());
        let (bytes, took) = record(&mut grab, seconds, DEFAULT_FPS, &t.0.join("m.mp4")).unwrap();
        let (used, wall) = (cpu() - cpu0, began.elapsed().as_secs_f64());
        let mut mem = PROCESS_MEMORY_COUNTERS::default();
        // SAFETY: a live out-struct of the size given.
        unsafe {
            GetProcessMemoryInfo(
                GetCurrentProcess(),
                &mut mem,
                size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            )
        }
        .unwrap();
        println!(
            "{} {} x {} -> {:?}, {took:.1} s of video in {wall:.1} s, {grabs} frames, a frame's picture {:.1} ms",
            if source.is_empty() {
                "desktop"
            } else {
                &source
            },
            size.0,
            size.1,
            video_size(size.0, size.1),
            in_grab.as_secs_f64() * 1000.0 / f64::from(grabs.max(1)),
        );
        println!(
            "CPU {used:.2} s = {:.1}% of one core; peak private {:.1} MB; file {} KB = {:.0} KB a second, {:.1} MB for 2 minutes",
            used / wall * 100.0,
            mem.PeakPagefileUsage as f64 / (1 << 20) as f64,
            bytes.len() / 1024,
            bytes.len() as f64 / 1024.0 / took,
            bytes.len() as f64 / took * 120.0 / (1 << 20) as f64,
        );
    }
}
