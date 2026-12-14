//! What tests of this crate and of a program built on it share: a real window on a desktop of
//! the test's own, and readers of a recording as the decoder gives it. Not an API.

use crate::audio::{self, AudioSource};
use crate::capture::Image;
use crate::util::Rect;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// What a test needs of the PC it runs on that a PC may lack (a service account or a CI
/// runner has no interactive desktop; an N edition has no H.264 encoder).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// A hidden desktop can be made, a window listed on it and read by UI Automation.
    Desktop,
    /// A Windows OCR language.
    Ocr,
    /// Microsoft Edge.
    Browser,
    /// A Media Foundation H.264 encoder.
    Encoder,
}

/// Whether this PC has `need`, checked once per run as `doctor` checks it. When it hasn't, says
/// on stderr that `test` is skipped and why: the test returns without asserting anything.
/// `CLIPPY_TEST_MISSING=Desktop,Encoder` (any of [`Need`]'s names) takes needs as missing, to
/// see which tests a PC without them skips.
pub fn has(need: Need, test: &str) -> bool {
    use crate::doctor::{Check, Status, os};
    use std::sync::OnceLock;
    static FOUND: [OnceLock<Option<String>>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    let missing = |c: Check| (c.status != Status::Ok).then_some(c.text);
    let why = FOUND[need as usize].get_or_init(|| {
        let named = std::env::var("CLIPPY_TEST_MISSING").unwrap_or_default();
        if named
            .split(',')
            .any(|n| n.trim().eq_ignore_ascii_case(&format!("{need:?}")))
        {
            return Some("CLIPPY_TEST_MISSING names it".into());
        }
        // on a thread of its own, with COM as the program has it
        std::thread::spawn(move || {
            crate::util::process_setup();
            match need {
                Need::Desktop => {
                    let (desk, uia) = os::desktop_and_uia();
                    missing(desk).or_else(|| missing(uia))
                }
                Need::Ocr => missing(os::ocr()),
                Need::Browser => missing(os::browser()),
                Need::Encoder => missing(os::encoder()),
            }
        })
        .join()
        .unwrap_or_else(|_| Some("the check itself failed".into()))
    });
    match why {
        None => true,
        Some(why) => {
            // past the test harness's capture (it takes only eprintln!): shown in every run
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "skipped {test}: {need:?} is missing here ({why})"
            );
            false
        }
    }
}

/// Set when a [`TestWindow`]'s button is pressed.
pub static CLICKED: AtomicBool = AtomicBool::new(false);
/// Set when a [`TestWindow::open_with`] window's extra button is pressed.
pub static EXTRA_CLICKED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn proc_(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_COMMAND && (wp.0 & 0xFFFF) == 101 && ((wp.0 >> 16) & 0xFFFF) == 0 {
        CLICKED.store(true, Ordering::SeqCst);
    }
    if m == WM_COMMAND && (wp.0 & 0xFFFF) == 103 && ((wp.0 >> 16) & 0xFFFF) == 0 {
        EXTRA_CLICKED.store(true, Ordering::SeqCst);
    }
    if m == WM_DESTROY {
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// A classic Win32 window with a text box, a button and a check box, on a thread of its own.
pub struct TestWindow {
    pub main: isize,
    stop: std::sync::Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TestWindow {
    /// The window of a test, on a desktop of the test's own: never the owner's.
    pub fn open(title: &'static str, desk: Option<&'static str>, at: i32) -> TestWindow {
        Self::open_with(title, desk, at, None)
    }

    /// [`Self::open`] with one more push button, captioned `extra` (id 103, below the others).
    pub fn open_with(
        title: &'static str,
        desk: Option<&'static str>,
        at: i32,
        extra: Option<&'static str>,
    ) -> TestWindow {
        let (tx, rx) = mpsc::channel();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::spawn(move || {
            let d = desk.map(|n| {
                let d = crate::desktop::Desk::create(n).unwrap();
                d.enter().unwrap();
                d
            });
            // SAFETY: a window, its children and a message loop owned by this thread.
            unsafe {
                let inst = GetModuleHandleW(None).unwrap();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc_),
                    hInstance: inst.into(),
                    lpszClassName: w!("ClippyTest"),
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let t = crate::util::wide(title);
                let main = CreateWindowExW(
                    if at < 0 {
                        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE
                    } else {
                        WS_EX_NOACTIVATE
                    },
                    w!("ClippyTest"),
                    PCWSTR(t.as_ptr()),
                    WS_OVERLAPPED | WS_CAPTION,
                    at,
                    at,
                    520,
                    260,
                    None,
                    None,
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                let child =
                    |cls: PCWSTR, text: PCWSTR, style: u32, x: i32, y: i32, wd: i32, id: usize| {
                        CreateWindowExW(
                            WINDOW_EX_STYLE(0),
                            cls,
                            text,
                            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                            x,
                            y,
                            wd,
                            40,
                            Some(main),
                            Some(HMENU(id as *mut _)),
                            Some(inst.into()),
                            None,
                        )
                        .unwrap()
                    };
                let edit = child(w!("Edit"), w!("hello"), WS_BORDER.0 | 0x80, 10, 10, 480, 1); // ES_AUTOHSCROLL
                child(w!("Button"), w!("Press me"), 0, 10, 70, 160, 101); // BS_PUSHBUTTON
                let check = child(w!("Button"), w!("Check this"), 3, 200, 70, 200, 102); // BS_AUTOCHECKBOX
                if let Some(cap) = extra {
                    let c = crate::util::wide(cap);
                    child(w!("Button"), PCWSTR(c.as_ptr()), 0, 10, 130, 200, 103);
                }
                let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
                // its handle goes out once its picture shows it drawn (3 s at most): Windows
                // composes a window's picture a while after it paints, and under a busy CPU (a
                // browser drawing in software beside the tests) a recording's first frame
                // taken at once was its title over black
                let mut msg = MSG::default();
                let shown = Instant::now();
                loop {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let whole = crate::win::outer_of(main);
                    let body = crate::capture::client_in(main, (whole.l, whole.t));
                    let drawn = crate::capture::grab_window(main, whole)
                        .is_ok_and(|img| !img.black_body_in(body));
                    if drawn || shown.elapsed() > std::time::Duration::from_secs(3) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                tx.send((main.0 as isize, edit.0 as isize, check.0 as isize))
                    .unwrap();
                while !stop2.load(Ordering::SeqCst) {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let _ = DestroyWindow(main);
            }
            drop(d);
        });
        let (main, _edit, _check) = rx.recv().unwrap();
        TestWindow {
            main,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A window on desktop `desk` showing a page of small text (Windows' default GUI font, about
/// 11 px): what OCR is measured on.
pub struct TextPage {
    pub main: isize,
    /// Its thread, ended (and the window closed) when this goes.
    _window: TestWindow,
}

/// The text of a [`TextPage`].
pub const PAGE: &str = "The quick brown fox jumps over the lazy dog while seven wizards quickly judge the boxing match.\r\n\
Windows draws this page with its default dialog font, small and close set, as settings pages and lists do.\r\n\
Recording 12 frames at 5 a second gives 2.4 seconds of video in a file of about 120 KB.\r\n\
Open the File menu, choose Save As, type report-final.txt and press Enter to keep a copy.\r\n\
Character Map shows every glyph of a font: select one, press Copy, and paste it where you need it.\r\n\
Model numbers like XJ-9000 and A113 sit beside prices of $14.99 and dates such as 2026-12-13.\r\n\
The system summary lists the processor, the installed memory, the BIOS version and the boot device.\r\n\
Small text is where optical recognition makes most of its mistakes: one and ell, zero and oh.\r\n\
A line at the end of the page closes it, with a full stop and nothing after.";

impl TextPage {
    pub fn open(desk: &'static str) -> TextPage {
        let (tx, rx) = mpsc::channel();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let thread = std::thread::spawn(move || {
            let d = crate::desktop::Desk::create(desk).unwrap();
            d.enter().unwrap();
            // SAFETY: a window, its child and a message loop owned by this thread.
            unsafe {
                let inst = GetModuleHandleW(None).unwrap();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc_),
                    hInstance: inst.into(),
                    lpszClassName: w!("ClippyTextPage"),
                    hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                        windows::Win32::Graphics::Gdi::GetStockObject(
                            windows::Win32::Graphics::Gdi::WHITE_BRUSH,
                        )
                        .0,
                    ),
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let main = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("ClippyTextPage"),
                    w!("clippy text page"),
                    WS_OVERLAPPED | WS_CAPTION,
                    100,
                    100,
                    900,
                    300,
                    None,
                    None,
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                let text = crate::util::wide(PAGE);
                let st = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Static"),
                    PCWSTR(text.as_ptr()),
                    WS_CHILD | WS_VISIBLE,
                    10,
                    10,
                    870,
                    240,
                    Some(main),
                    None,
                    Some(inst.into()),
                    None,
                )
                .unwrap();
                let font = windows::Win32::Graphics::Gdi::GetStockObject(
                    windows::Win32::Graphics::Gdi::DEFAULT_GUI_FONT,
                );
                SendMessageW(
                    st,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
                let _ = ShowWindow(main, SW_SHOWNOACTIVATE);
                tx.send(main.0 as isize).unwrap();
                let mut msg = MSG::default();
                while !stop2.load(Ordering::SeqCst) {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let _ = DestroyWindow(main);
            }
            drop(d);
        });
        let main = rx.recv().unwrap();
        TextPage {
            main,
            _window: TestWindow {
                main,
                stop,
                thread: Some(thread),
            },
        }
    }
}

/// Windows' own Open dialog (the common item dialog: Explorer's items view, a list that builds
/// only the rows it shows) over `folder`, on desktop `desk`, on a thread of its own. Cancelled
/// and its thread ended when this goes.
pub struct FileDialog {
    pub main: isize,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FileDialog {
    pub fn open(desk: &'static str, folder: &Path, title: &'static str) -> FileDialog {
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        };
        use windows::Win32::UI::Shell::{
            FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName,
        };
        let keep = crate::desktop::Desk::create(desk).unwrap();
        let folder = crate::util::wide(&folder.display().to_string());
        let thread = std::thread::spawn(move || {
            let d = crate::desktop::Desk::open(desk).unwrap();
            // the desktop first: the apartment makes a window of its own
            d.enter().unwrap();
            // SAFETY: an apartment and a modal dialog owned by this thread, in order.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
                {
                    let dlg: IFileOpenDialog =
                        CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).unwrap();
                    let item: IShellItem =
                        SHCreateItemFromParsingName(PCWSTR(folder.as_ptr()), None).unwrap();
                    dlg.SetFolder(&item).unwrap();
                    let t = crate::util::wide(title);
                    dlg.SetTitle(PCWSTR(t.as_ptr())).unwrap();
                    // cancelled by Drop: an error, the dialog's own answer
                    let _ = dlg.Show(None);
                }
                CoUninitialize();
            }
            drop(d);
        });
        let until = Instant::now() + std::time::Duration::from_secs(10);
        let mut main = 0;
        while main == 0 && Instant::now() < until {
            main = crate::win::windows_of(desk)
                .into_iter()
                .find(|h| crate::win::text_of(HWND(*h as *mut _)) == title)
                .unwrap_or(0);
            if main == 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        drop(keep);
        assert_ne!(main, 0, "the Open dialog didn't show");
        FileDialog {
            main,
            thread: Some(thread),
        }
    }
}

impl Drop for FileDialog {
    fn drop(&mut self) {
        // SAFETY: IDCANCEL posted to the dialog this owns.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.main as *mut _)),
                WM_COMMAND,
                WPARAM(2),
                LPARAM(0),
            );
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The DLLs a PE image (an exe or a DLL, 32- or 64-bit) imports: `(at load time, delay-loaded)`,
/// as its import and delay-import directories name them. None: not a PE image this reads.
pub fn pe_imports(pe: &[u8]) -> Option<(Vec<String>, Vec<String>)> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(pe.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(pe.get(o..o + 4)?.try_into().ok()?));
    let nt = u32_at(0x3C)? as usize;
    if pe.get(nt..nt + 4)? != b"PE\0\0" {
        return None;
    }
    let coff = nt + 4;
    let sections = u16_at(coff + 2)? as usize;
    let opt = coff + 20;
    let opt_size = u16_at(coff + 16)? as usize;
    let dirs = match u16_at(opt)? {
        0x20b => opt + 112,
        0x10b => opt + 96,
        _ => return None,
    };
    let table = opt + opt_size;
    // a relative virtual address to its offset in the file, by the section that holds it
    let at = |rva: u32| -> Option<usize> {
        (0..sections).find_map(|i| {
            let s = table + i * 40;
            let (size, va, raw) = (
                u32_at(s + 8)?.max(u32_at(s + 16)?),
                u32_at(s + 12)?,
                u32_at(s + 20)?,
            );
            (rva >= va && rva < va + size).then_some((rva - va + raw) as usize)
        })
    };
    let name = |rva: u32| -> Option<String> {
        let o = at(rva)?;
        let end = o + pe.get(o..)?.iter().position(|&b| b == 0)?;
        Some(String::from_utf8_lossy(&pe[o..end]).into_owned())
    };
    // (directory, descriptor size, offset of the DLL name's address in a descriptor)
    let read = |dir: usize, size: usize, name_at: usize| -> Option<Vec<String>> {
        let mut out = Vec::new();
        let rva = u32_at(dirs + dir * 8)?;
        if rva == 0 {
            return Some(out);
        }
        let mut d = at(rva)?;
        loop {
            let n = u32_at(d + name_at)?;
            if n == 0 {
                return Some(out);
            }
            out.push(name(n)?);
            d += size;
        }
    };
    Some((read(1, 20, 12)?, read(13, 32, 4)?))
}

/// The first frame of an MP4 as the decoder itself gives it: NV12, `(w, h, stride, bytes)`.
/// NV12 is top-down by definition (the luma rows first, top row first, then the chroma
/// rows), so which way up the picture was ENCODED is read here with nothing to guess: an
/// RGB32 read-back would have its own bottom-up question, and a wrong answer to it would
/// hide a recording written upside down.
pub fn first_frame(path: &Path) -> (u32, u32, usize, Vec<u8>) {
    frame_of(path, false)
}

/// [`first_frame`] for the LAST frame: what the recording shows at its end (a window just
/// opened can be recorded before the compositor has its first picture when the PC is busy;
/// by the end of a 1 s recording it has).
pub fn last_frame(path: &Path) -> (u32, u32, usize, Vec<u8>) {
    frame_of(path, true)
}

fn frame_of(path: &Path, last: bool) -> (u32, u32, usize, Vec<u8>) {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: Media Foundation's source reader used on this thread in order.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None).unwrap();
        let want = MFCreateMediaType().unwrap();
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
        want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).unwrap();
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        reader.SetCurrentMediaType(video, None, &want).unwrap();
        let mut found = None;
        for _ in 0..if last { 10_000 } else { 50 } {
            let mut sample = None;
            let mut flags = 0u32;
            reader
                .ReadSample(video, 0, None, Some(&mut flags), None, Some(&mut sample))
                .unwrap();
            if sample.is_some() {
                found = sample;
                if !last {
                    break;
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        // (read after the first sample: the decoder has said its real output by then)
        let got = reader.GetCurrentMediaType(video).unwrap();
        let size = got.GetUINT64(&MF_MT_FRAME_SIZE).unwrap();
        let (w, h) = ((size >> 32) as u32, size as u32);
        let buf = found.expect("a frame").ConvertToContiguousBuffer().unwrap();
        let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
        buf.Lock(&mut p, None, Some(&mut len)).unwrap();
        let data = std::slice::from_raw_parts(p, len as usize).to_vec();
        buf.Unlock().unwrap();
        drop((buf, got, want, reader));
        let _ = MFShutdown();
        // luma h rows + chroma h/2 rows, each `stride` wide
        let rows = h as usize * 3 / 2;
        assert_eq!(data.len() % rows, 0, "{} bytes for {w} x {h}", data.len());
        let stride = data.len() / rows;
        assert!(stride >= w as usize);
        (w, h, stride, data)
    }
}

/// The video track of an MP4 as the decoder reads it: how many frames, and where the last one
/// ends (seconds).
pub fn video_frames(path: &Path) -> (u32, f64) {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: Media Foundation's source reader used on this thread in order.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None).unwrap();
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let (mut n, mut end) = (0u32, 0i64);
        loop {
            let (mut sample, mut flags, mut at) = (None, 0u32, 0i64);
            reader
                .ReadSample(
                    video,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut at),
                    Some(&mut sample),
                )
                .unwrap();
            if let Some(s) = sample {
                n += 1;
                end = end.max(at + s.GetSampleDuration().unwrap_or(0));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        drop(reader);
        let _ = MFShutdown();
        (n, end as f64 / 1e7)
    }
}

/// A sound source for tests: a 440 Hz tone, as much of it as the clock says has passed.
pub struct Tone {
    pub began: Instant,
    pub made: u64,
    pub loud: bool,
}
impl AudioSource for Tone {
    fn take(&mut self) -> Vec<u8> {
        let due = (self.began.elapsed().as_secs_f64() * f64::from(audio::RATE)) as u64;
        let mut out = Vec::new();
        while self.made < due {
            let t = self.made as f64 / f64::from(audio::RATE);
            let v = if self.loud {
                ((t * 440.0 * std::f64::consts::TAU).sin() * 12_000.0) as i16
            } else {
                0
            };
            out.extend_from_slice(&v.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
            self.made += 1;
        }
        out
    }
}

/// A source like an app's loopback: NOTHING arrives while it is quiet, then its sound.
pub struct Late {
    pub began: Instant,
    pub quiet: f64,
    pub made: u64,
}
impl AudioSource for Late {
    fn take(&mut self) -> Vec<u8> {
        let t = self.began.elapsed().as_secs_f64() - self.quiet;
        if t <= 0.0 {
            return Vec::new();
        }
        let due = (t * f64::from(audio::RATE)) as u64;
        let mut out = Vec::new();
        while self.made < due {
            let v = ((self.made as f64 / f64::from(audio::RATE) * 440.0 * std::f64::consts::TAU)
                .sin()
                * 12_000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
            out.extend_from_slice(&v.to_le_bytes());
            self.made += 1;
        }
        out
    }
}

/// The sound of an MP4 as the decoder gives it: `(seconds, peak, mean square)` of the PCM.
/// None: the file has no sound track.
pub fn decoded_sound(path: &Path) -> Option<(f64, i32, f64)> {
    decoded_sound_from(path).map(|(s, p, m, _)| (s, p, m))
}

/// [`decoded_sound`], and the time of the first loud sample (None: it is never loud).
pub fn decoded_sound_from(path: &Path) -> Option<(f64, i32, f64, Option<f64>)> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: Media Foundation's source reader used on this thread in order.
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None).unwrap();
        let want = MFCreateMediaType().unwrap();
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).unwrap();
        let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        if reader.SetCurrentMediaType(stream, None, &want).is_err() {
            drop(reader);
            let _ = MFShutdown();
            return None;
        }
        let (mut bytes, mut peak, mut sum) = (0usize, 0i32, 0f64);
        let mut loud_at: Option<usize> = None;
        loop {
            let (mut sample, mut flags) = (None, 0u32);
            reader
                .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
                .unwrap();
            if let Some(sample) = sample {
                let buf = sample.ConvertToContiguousBuffer().unwrap();
                let (mut p, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
                buf.Lock(&mut p, None, Some(&mut len)).unwrap();
                for (i, c) in std::slice::from_raw_parts(p, len as usize)
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .enumerate()
                {
                    let v = i32::from(i16::from_le_bytes([c[0], c[1]]));
                    if v.abs() > 3_000 && loud_at.is_none() {
                        loud_at = Some(bytes / 2 + i);
                    }
                    peak = peak.max(v.abs());
                    sum += f64::from(v) * f64::from(v);
                }
                bytes += len as usize;
                buf.Unlock().unwrap();
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let got = reader.GetCurrentMediaType(stream).unwrap();
        let ch = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap() as usize;
        let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap() as f64;
        drop((got, want, reader));
        let _ = MFShutdown();
        let samples = bytes / 2;
        Some((
            samples as f64 / ch as f64 / rate,
            peak,
            sum / samples.max(1) as f64,
            loud_at.map(|i| i as f64 / ch as f64 / rate),
        ))
    }
}

/// Frames of one green picture.
pub fn green() -> impl FnMut() -> Result<Image, String> {
    || {
        let mut img = Image::new(640, 360);
        img.fill(Rect::new(0, 0, 640, 360), [10, 200, 30]);
        Ok(img)
    }
}

/// A picture of noise: what an encoder can do least with.
pub fn noise(w: u32, h: u32, seed: u32) -> Image {
    let mut img = Image::new(w, h);
    let mut x = seed;
    for px in img.px.as_chunks_mut::<4>().0 {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *px = [(x >> 8) as u8, (x >> 16) as u8, (x >> 24) as u8, 255];
    }
    img
}
