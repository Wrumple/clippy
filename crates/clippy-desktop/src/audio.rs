//! The sound of one app, for a recording: WASAPI PROCESS loopback of the app's own process tree
//! (Windows 10 2004+), never the whole PC's mix. 48 kHz, 16 bit, stereo PCM, read on a thread of
//! its own (the recorder polls once a frame; the device holds only 20 ms).
//!
//! Windows' process loopback offers only "this process and everything it started", so the sound
//! is the app's alone only when its whole tree is the app's own program ([`Family`]): processes
//! of the same program file, of the app's install folder, or ones this program started itself
//! (in its job, on the recording's hidden desktop, or a ghost app's). A tree that holds another
//! program (a File Explorer window's tree holds everything started from Start or the taskbar, a
//! terminal's every shell, a launcher's every game) is refused before anything is recorded
//! ([`sound_refusal`]); shells and launchers are refused by name ([`SHELLS`]), their children
//! come and go. The tree is checked again five times a second while the capture lives: a new
//! process outside the family ends the capture ([`AudioSource::ended`]), and the sound held
//! since the last good check is dropped (it may be that process's).
//!
//! The app is not heard on the owner's speakers meanwhile when asked ([`Hush`]): its audio
//! SESSIONS on every active output are muted while the capture lives, and only sessions of the
//! checked tree. Only where that is PROVEN to keep the sound in the recording ([`hush_proof`]): a
//! tone played from this very process on a session that is ALREADY muted (never heard) is captured
//! through the same loopback. In the capture: the app is muted while recorded. Not in it, or no
//! way to tell: nothing is muted, the recording keeps its sound and the answer says the app was
//! heard.
//!
//! Only what this program changed is put back: a session that was already muted is never
//! touched. Each mute is first written to a journal in the settings folder ([`journal_path`],
//! locked across processes) with the program's process, the app's process and the session's
//! INSTANCE identifier; the mute happens only once the entry is on disk. The next start of any
//! run of the program ([`restore_muted`]) unmutes the sessions a run no longer alive left muted,
//! by instance (one the owner muted themselves is a session clippy never journaled); a panic
//! unmutes this process's own ([`unmute_own`]).
//!
//! No process (a recording of a screen region, not an app) or a Windows that can't: no sound
//! track, and the answer says so.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
    IAudioRenderClient, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, IAgileObject, IAgileObject_Impl,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::BOOL;
use windows::core::{HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref};
use windows_core::implement;

pub const RATE: u32 = 48_000;
pub const CHANNELS: u16 = 2;
/// Bytes of one stereo 16-bit frame.
pub const FRAME: usize = 4;
const PATH: &str = "VAD\\Process_Loopback";
/// How often the app's process tree is checked again while its sound is captured.
const TREE_CHECK: Duration = Duration::from_millis(200);

/// Where a recording's sound comes from: PCM (48 kHz, s16le, stereo) that arrived since the
/// last call, empty when none did.
pub trait AudioSource: Send {
    fn take(&mut self) -> Vec<u8>;
    /// Why no more sound can be had (the recording ends there), None while it can.
    fn ended(&self) -> Option<String> {
        None
    }
    /// When the last sound `take` gave had been heard (None: just now). A source that holds its
    /// sound back a moment says how long ago its newest sample was.
    fn heard_until(&self) -> Option<Instant> {
        None
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler, IAgileObject)]
struct Activated {
    done: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        if let Some(tx) = self.done.lock().ok().and_then(|mut d| d.take()) {
            let _ = tx.send(());
        }
        Ok(())
    }
}
impl IAgileObject_Impl for Activated_Impl {}

fn e(what: &str, err: &windows::core::Error) -> String {
    format!("{what} failed (0x{:08X})", err.code().0 as u32)
}

fn activate(pid: u32) -> Result<IAudioClient, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Activated {
        done: Mutex::new(Some(tx)),
    }
    .into();
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // The blob points at `params` on this frame: never cleared by PropVariantClear.
    let blob = std::mem::ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&mut params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
                    },
                },
            }),
        },
    });
    let path: Vec<u16> = PATH.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the path, the blob and the handler outlive the call; Windows keeps its own
    // reference to the handler for as long as it needs it.
    let op = unsafe {
        ActivateAudioInterfaceAsync(
            PCWSTR(path.as_ptr()),
            &IAudioClient::IID,
            Some(&*blob as *const PROPVARIANT),
            &handler,
        )
    }
    .map_err(|err| e("Audio activation", &err))?;
    if rx.recv_timeout(Duration::from_secs(5)).is_err() {
        return Err("Windows did not open the app's sound.".into());
    }
    let mut result = HRESULT(0);
    let mut client: Option<IUnknown> = None;
    // SAFETY: the operation completed; the out-pointers are ours.
    unsafe { op.GetActivateResult(&mut result, &mut client) }
        .map_err(|err| e("Audio activation result", &err))?;
    result.ok().map_err(|err| e("Audio activation", &err))?;
    client
        .and_then(|c| c.cast::<IAudioClient>().ok())
        .ok_or_else(|| "Windows did not open the app's sound.".to_string())
}

// ---------------------------------------------------------------------------------------------
// Whose sound: the app's process tree, and only when all of it is the app's own program
// ---------------------------------------------------------------------------------------------

/// The process and everything it started, by Toolhelp's parent links (`procs`: pid, parent
/// pid). A "child" born before its parent is no child: its parent link names a pid that was
/// reused (a dead parent's pid now the app's), and following it pulled an unrelated program
/// in. A birth that can't be read (0) keeps the link.
pub fn tree_of(root: u32, procs: &[(u32, u32)], born: &mut impl FnMut(u32) -> u64) -> Vec<u32> {
    let mut out = vec![root];
    let mut births = vec![born(root)];
    let mut at = 0;
    while at < out.len() {
        let (parent, pb) = (out[at], births[at]);
        for &(pid, ppid) in procs {
            if ppid != parent || pid == parent || out.contains(&pid) {
                continue;
            }
            let cb = born(pid);
            if cb != 0 && pb != 0 && cb < pb {
                continue;
            }
            out.push(pid);
            births.push(cb);
        }
        at += 1;
    }
    out
}

/// Programs whose process tree is never recorded for sound: shells and launchers, whose
/// children (anything the owner starts from them) come and go.
pub const SHELLS: &[&str] = &[
    "explorer.exe",
    "WindowsTerminal.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "OpenConsole.exe",
    "steam.exe",
    "EpicGamesLauncher.exe",
    "Battle.net.exe",
    "GalaxyClient.exe",
    "EADesktop.exe",
    "upc.exe",
];

/// The console host a console program gets as its own child: it plays nothing and, with no
/// child of its own, holds nobody else's sound.
const HOSTS: &[&str] = &["conhost.exe", "OpenConsole.exe"];

/// One process of an app's tree, as [`outsiders`] judges it.
#[derive(Clone, Debug)]
pub struct Kin {
    pub name: String,
    /// Its program file (None: unreadable).
    pub image: Option<String>,
    /// Started by this program itself (its job, the recording's hidden desktop, a ghost app).
    pub launched: bool,
    /// It has no child in the tree.
    pub leaf: bool,
}

/// The folder an app's program lives in, as a prefix (lower case, `\` at the end), when it is
/// the app's own: never Windows' folder (System32 holds every shell) nor a drive's root.
pub fn install_folder(image: &str, windows_dir: &str) -> Option<String> {
    let image = image.to_lowercase();
    let cut = image.rfind('\\')?;
    let folder = format!("{}\\", &image[..cut]);
    let win = format!("{}\\", windows_dir.trim_end_matches('\\').to_lowercase());
    if windows_dir.is_empty() || folder.starts_with(&win) || folder.matches('\\').count() < 2 {
        return None;
    }
    Some(folder)
}

/// The programs of `kin` that are not the app's own (`image`, its install `folder`), once
/// each, in the tree's order.
pub fn outsiders(image: &str, folder: Option<&str>, kin: &[Kin]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in kin {
        let own = k.launched
            || k.image.as_deref().is_some_and(|i| {
                i.eq_ignore_ascii_case(image)
                    || folder.is_some_and(|f| i.to_lowercase().starts_with(f))
            })
            || (k.leaf && HOSTS.iter().any(|h| h.eq_ignore_ascii_case(&k.name)));
        if !own && !out.contains(&k.name) {
            out.push(k.name.clone());
        }
    }
    out
}

/// What a sound refused for its tree says: up to three of the other programs.
pub fn tree_refusal(app: &str, others: &[String]) -> String {
    let mut named = others
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if others.len() > 3 {
        named.push_str(&format!(" and {} more", others.len() - 3));
    }
    format!(
        "sound: {app}'s process tree also holds {named} (their sound would be recorded too): record without sound, or start the app with launch"
    )
}

/// What a sound refused for a shell or launcher says.
pub fn shell_refusal(app: &str) -> String {
    format!(
        "sound: {app} is a shell or launcher, and what it starts joins its process tree (their sound would be recorded too): record without sound, or start the app with launch"
    )
}

/// The app whose sound is recorded and how its process tree is judged. Made on the thread of
/// the recording (its desktop names the hidden desktop the app was launched on); checked from
/// any thread.
pub struct Family {
    root: u32,
    pub name: String,
    image: String,
    folder: Option<String>,
    /// The hidden desktop the recording is on: a process with a window there was started there.
    desk: Option<String>,
    /// Verdicts already reached, by process (pid, birth).
    known: HashMap<(u32, u64), bool>,
}

fn in_own_job(pid: u32) -> bool {
    use windows::Win32::System::JobObjects::IsProcessInJob;
    let (Some(job), Some(h)) = (crate::desktop::job(), crate::private::open_query(pid)) else {
        return false;
    };
    let mut yes = BOOL(0);
    // SAFETY: two live handles and an out-pointer to a local.
    unsafe { IsProcessInJob(h.0, Some(job), &mut yes) }.is_ok() && yes.as_bool()
}

impl Family {
    /// The family of process `root`. Err: a shell or launcher, or a program that can't be read.
    pub fn of(root: u32) -> Result<Family, String> {
        let image = crate::private::image_path(root)
            .ok_or("sound: the app's program can't be read, so whose sound it would be can't be told: record without sound")?;
        let name = image.rsplit('\\').next().unwrap_or(&image).to_string();
        if SHELLS.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
            return Err(shell_refusal(&name));
        }
        let windows_dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let desk = (crate::desktop::on_hidden() && !crate::desktop::ghost())
            .then(crate::desktop::thread_desktop)
            .flatten();
        Ok(Family {
            root,
            folder: install_folder(&image, &windows_dir),
            name,
            image,
            desk,
            known: HashMap::new(),
        })
    }

    /// The tree now: its processes, all of the family, or the programs in it that are not.
    pub fn check(&mut self) -> Result<Vec<u32>, Vec<String>> {
        let snap = crate::private::snapshot();
        let pairs: Vec<(u32, u32)> = snap.iter().map(|p| (p.pid, p.ppid)).collect();
        let mut births: HashMap<u32, u64> = HashMap::new();
        let mut born = |p: u32| {
            *births
                .entry(p)
                .or_insert_with(|| crate::private::created(p))
        };
        let pids = tree_of(self.root, &pairs, &mut born);
        let mut launched: Option<HashSet<u32>> = None;
        let mut kin = Vec::new();
        for &pid in &pids {
            let b = born(pid);
            let name = snap
                .iter()
                .find(|p| p.pid == pid)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| format!("pid {pid}"));
            let host = HOSTS.iter().any(|h| h.eq_ignore_ascii_case(&name));
            if !host && let Some(&own) = self.known.get(&(pid, b)) {
                if !own {
                    kin.push(Kin {
                        name,
                        image: None,
                        launched: false,
                        leaf: false,
                    });
                }
                continue;
            }
            let leaf = !pairs
                .iter()
                .any(|&(c, pp)| pp == pid && c != pid && pids.contains(&c));
            let ours = launched.get_or_insert_with(|| self.launched_now());
            let k = Kin {
                image: crate::private::image_path(pid),
                launched: ours.contains(&pid) || in_own_job(pid),
                leaf,
                name,
            };
            let own = outsiders(
                &self.image,
                self.folder.as_deref(),
                std::slice::from_ref(&k),
            )
            .is_empty();
            if !host && b != 0 {
                self.known.insert((pid, b), own);
            }
            if !own {
                kin.push(k);
            }
        }
        let others = outsiders(&self.image, self.folder.as_deref(), &kin);
        if others.is_empty() {
            Ok(pids)
        } else {
            Err(others)
        }
    }

    /// The processes this program started that show a window: on the recording's hidden
    /// desktop, and the ghost apps.
    fn launched_now(&self) -> HashSet<u32> {
        let pid = |h: isize| crate::win::pid_of(HWND(h as *mut _));
        let mut out: HashSet<u32> = HashSet::new();
        if let Some(d) = &self.desk {
            out.extend(crate::win::windows_of(d).into_iter().map(pid));
        }
        out.extend(
            crate::win::windows_of("Default")
                .into_iter()
                .filter(|h| crate::ghost::is_ghost(HWND(*h as *mut _)))
                .map(pid),
        );
        out
    }
}

/// Why the sound of process `pid`'s window can't be recorded as that app's alone (None: it
/// can). Asked on the recording's thread, before anything is recorded.
pub fn sound_refusal(pid: u32) -> Option<String> {
    let mut f = match Family::of(pid) {
        Ok(f) => f,
        Err(why) => return Some(why),
    };
    f.check().err().map(|others| tree_refusal(&f.name, &others))
}

// ---------------------------------------------------------------------------------------------
// Muting: only sessions of the checked tree, only ones that were not muted, journaled first
// ---------------------------------------------------------------------------------------------

/// One audio session as the mute code sees it (the real one: [`Real`]; tests: stand-ins).
pub trait Session {
    fn pid(&self) -> Option<u32>;
    /// Its instance identifier: this session of this process, never another's.
    fn inst(&self) -> Option<String>;
    fn muted(&self) -> Option<bool>;
    fn set_mute(&self, on: bool) -> bool;
}

/// Where mutes are written before they are made (the real one: the journal file).
pub trait Journal {
    /// Written whole: true. False: nothing is muted.
    fn add(&mut self, e: &Entry) -> bool;
    fn remove(&mut self, inst: &str);
}

/// A session this capture muted: its instance and the session.
pub type Held<S> = Vec<(String, S)>;

/// One pass: every session of `pids` that is playing unmuted is journaled, then muted (not
/// written: not muted). One already held is muted again if something unmuted it, never
/// journaled twice; one that was muted before is left as it is.
pub fn mute_pass<S: Session>(
    pids: &[u32],
    app_born: &mut impl FnMut(u32) -> u64,
    held: &mut Held<S>,
    sessions: Vec<S>,
    journal: &mut dyn Journal,
) {
    let (me, me_born) = me();
    for s in sessions {
        let Some(pid) = s.pid().filter(|p| pids.contains(p)) else {
            continue;
        };
        let Some(inst) = s.inst() else { continue };
        if let Some((_, h)) = held.iter().find(|(i, _)| *i == inst) {
            if h.muted() == Some(false) {
                h.set_mute(true);
            }
            continue;
        }
        if s.muted() != Some(false) {
            continue;
        }
        let entry = Entry {
            pid: me,
            born: me_born,
            secs: now_secs(),
            app_pid: pid,
            app_born: app_born(pid),
            inst: inst.clone(),
        };
        if !journal.add(&entry) {
            continue;
        }
        if s.set_mute(true) {
            held.push((inst, s));
        } else {
            journal.remove(&inst);
        }
    }
}

/// Give back what `held` muted, and take it out of the journal.
pub fn unmute_pass<S: Session>(held: Held<S>, journal: &mut dyn Journal) {
    for (inst, s) in held {
        s.set_mute(false);
        journal.remove(&inst);
    }
}

/// A real session on an output device.
pub struct Real {
    two: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
}

fn take_wide(p: windows::core::Result<PWSTR>) -> Option<String> {
    let p = p.ok()?;
    // SAFETY: the string is Windows' CoTaskMem allocation, read then freed once.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

impl Session for Real {
    fn pid(&self) -> Option<u32> {
        // SAFETY: a COM call on an interface the walk holds.
        unsafe { self.two.GetProcessId() }.ok()
    }
    fn inst(&self) -> Option<String> {
        // SAFETY: as above.
        take_wide(unsafe { self.two.GetSessionInstanceIdentifier() })
    }
    fn muted(&self) -> Option<bool> {
        // SAFETY: as above.
        unsafe { self.volume.GetMute() }.ok().map(|b| b.as_bool())
    }
    fn set_mute(&self, on: bool) -> bool {
        // SAFETY: as above.
        unsafe { self.volume.SetMute(on, std::ptr::null()) }.is_ok()
    }
}

/// Every audio session on every ACTIVE output device (speakers, a headset, HDMI). Err: no
/// device list at all.
fn sessions() -> Result<Vec<Real>, String> {
    let mut out = Vec::new();
    // SAFETY: COM on this thread (the caller initialised it); the interfaces are ours.
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|err| e("Audio devices", &err))?;
        let all = devices
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .map_err(|err| e("Audio outputs", &err))?;
        for d in 0..all.GetCount().unwrap_or(0) {
            let Ok(device) = all.Item(d) else {
                continue;
            };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                continue;
            };
            let Ok(list) = manager.GetSessionEnumerator() else {
                continue;
            };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(control) = list.GetSession(i) else {
                    continue;
                };
                if let (Ok(two), Ok(volume)) = (
                    control.cast::<IAudioSessionControl2>(),
                    control.cast::<ISimpleAudioVolume>(),
                ) {
                    out.push(Real { two, volume });
                }
            }
        }
    }
    Ok(out)
}

/// The journal file as a [`Journal`].
struct FileJournal;
impl Journal for FileJournal {
    fn add(&mut self, entry: &Entry) -> bool {
        journal_edit(|v| v.push(entry.clone()))
    }
    fn remove(&mut self, inst: &str) {
        let (pid, _) = me();
        journal_edit(|v| v.retain(|e| !(e.pid == pid && e.inst == inst)));
    }
}

// ---------------------------------------------------------------------------------------------
// The journal of what is muted: what a run that died mid-recording left muted is put right
// ---------------------------------------------------------------------------------------------

/// One session this program muted: the program's process that muted it (pid and birth: a pid
/// alone can name another process later), when (seconds since 1970), the app's process, and the
/// session's instance identifier.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub pid: u32,
    pub born: u64,
    pub secs: u64,
    pub app_pid: u32,
    pub app_born: u64,
    pub inst: String,
}

/// How long an entry is kept when its app's process can't be told alive or gone.
pub const JOURNAL_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// The journal's file: `muted-apps.txt` in the settings folder. None: no settings folder.
pub fn journal_path() -> Option<std::path::PathBuf> {
    crate::media::settings_root().map(|d| d.join("muted-apps.txt"))
}

pub fn parse_journal(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|l| {
            let mut p = l.splitn(6, ' ');
            Some(Entry {
                pid: p.next()?.parse().ok()?,
                born: p.next()?.parse().ok()?,
                secs: p.next()?.parse().ok()?,
                app_pid: p.next()?.parse().ok()?,
                app_born: p.next()?.parse().ok()?,
                inst: p.next().filter(|s| !s.is_empty())?.to_string(),
            })
        })
        .collect()
}

fn journal_text(entries: &[Entry]) -> String {
    entries
        .iter()
        .map(|e| {
            format!(
                "{} {} {} {} {} {}\n",
                e.pid, e.born, e.secs, e.app_pid, e.app_born, e.inst
            )
        })
        .collect()
}

/// The journal's readers and writers in this process take turns ([`JournalLock`] makes other
/// processes wait their turn too).
static JOURNAL: Mutex<()> = Mutex::new(());

/// The journal locked across processes: a file beside it, open with no sharing, while this
/// lives. Several servers run at once (one per agent), each reading, changing and writing the
/// journal: two at once lost one's entry.
struct JournalLock(#[allow(dead_code)] std::fs::File);

impl JournalLock {
    fn take(path: &std::path::Path) -> Option<JournalLock> {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = path.with_extension("lock");
        if let Some(dir) = lock.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            match std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .share_mode(0)
                .open(&lock)
            {
                Ok(f) => return Some(JournalLock(f)),
                Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => return None,
            }
        }
    }
}

/// Read, change and write the journal under its lock. False: it could not be written (no
/// settings folder, the lock not had, the disk refused).
fn journal_edit(f: impl FnOnce(&mut Vec<Entry>)) -> bool {
    let Some(path) = journal_path() else {
        return false;
    };
    let _turn = JOURNAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(_lock) = JournalLock::take(&path) else {
        return false;
    };
    let mut entries = parse_journal(&std::fs::read_to_string(&path).unwrap_or_default());
    let before = entries.clone();
    f(&mut entries);
    if entries == before {
        return true;
    }
    if entries.is_empty() {
        return std::fs::remove_file(&path).is_ok() || !path.exists();
    }
    // written whole beside it, then put in its place: a reader never sees half a file
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, journal_text(&entries)).is_ok() && std::fs::rename(&tmp, &path).is_ok()
    {
        return true;
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn me() -> (u32, u64) {
    static BORN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let pid = std::process::id();
    (pid, *BORN.get_or_init(|| crate::private::created(pid)))
}

/// The journal's entries split: the ones to put right now (`ours`: this process's own, for a
/// panic; else every one whose program run is no longer alive) and the rest, left as they are.
pub fn to_restore(
    entries: Vec<Entry>,
    ours: bool,
    me: u32,
    alive: impl Fn(u32, u64) -> bool,
) -> (Vec<Entry>, Vec<Entry>) {
    entries.into_iter().partition(|e| {
        if ours {
            e.pid == me
        } else {
            e.pid != me && !alive(e.pid, e.born)
        }
    })
}

/// Unmute the sessions `todo` names by instance, where they are still muted: how many, and the
/// instances found.
pub fn restore_pass<S: Session>(todo: &[Entry], sessions: Vec<S>) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let mut n = 0;
    for s in sessions {
        let Some(inst) = s.inst() else { continue };
        if !todo.iter().any(|e| e.inst == inst) {
            continue;
        }
        if s.muted() == Some(true) && s.set_mute(false) {
            n += 1;
        }
        found.push(inst);
    }
    (n, found)
}

/// After a restore pass: the entries kept for a later start. One whose session was found is
/// done; one whose app's process is gone is done too (an instance never comes back); one that
/// can't be told is kept up to [`JOURNAL_KEEP`].
pub fn still_to_restore(
    restored: Vec<Entry>,
    found: &[String],
    now: u64,
    alive: impl Fn(u32, u64) -> bool,
) -> Vec<Entry> {
    restored
        .into_iter()
        .filter(|e| {
            !found.contains(&e.inst)
                && e.app_born != 0
                && alive(e.app_pid, e.app_born)
                && now.saturating_sub(e.secs) < JOURNAL_KEEP.as_secs()
        })
        .collect()
}

/// Unmute what the journal names (`ours`: this process's own entries; else those of runs no
/// longer alive): how many sessions were unmuted.
fn restore(ours: bool) -> usize {
    let Some(path) = journal_path() else { return 0 };
    // the usual start: no journal, nothing to look at (one file query)
    if !path.exists() {
        return 0;
    }
    let (pid, _) = me();
    let entries = {
        let _turn = JOURNAL.lock().unwrap_or_else(|p| p.into_inner());
        let Some(_lock) = JournalLock::take(&path) else {
            return 0;
        };
        parse_journal(&std::fs::read_to_string(&path).unwrap_or_default())
    };
    let (todo, _) = to_restore(entries, ours, pid, crate::media::alive);
    if todo.is_empty() {
        return 0;
    }
    // SAFETY: COM for this thread (S_FALSE when it has it already; a thread in another
    // apartment can still use these objects through their proxies).
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let (n, found) = restore_pass(&todo, sessions().unwrap_or_default());
    let keep = still_to_restore(todo.clone(), &found, now_secs(), crate::media::alive);
    journal_edit(|v| {
        v.retain(|e| !todo.contains(e) || keep.contains(e));
    });
    n
}

/// At the start of any run of the program (`serve` or a CLI call): unmute what a run that died
/// mid-recording left muted. Costs one file query when there is nothing to do.
pub fn restore_muted() -> usize {
    restore(false)
}

/// This process's own muted sessions, unmuted (a panic: the release build aborts, and the `Drop`
/// that unmutes never runs).
pub fn unmute_own() -> usize {
    restore(true)
}

/// Keeps the app's own sound off the owner's speakers while a capture lives: the audio sessions
/// of its checked tree on every active output are muted (looked for every 100 ms: a stream
/// starts when the app first plays) and given back at the end.
pub struct Hush {
    stop: Arc<AtomicBool>,
    #[cfg_attr(not(test), allow(dead_code))]
    muted: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Hush {
    /// Mutes the sessions of the processes `tree` names (kept up to date by the capture's
    /// checks: a process outside the app's family is never in it).
    fn start(tree: Arc<Mutex<Vec<u32>>>) -> Hush {
        // the panic hook unmutes what an aborting panic leaves muted
        crate::media::guard();
        let stop = Arc::new(AtomicBool::new(false));
        let muted = Arc::new(AtomicBool::new(false));
        let (st, mu) = (stop.clone(), muted.clone());
        let thread = std::thread::Builder::new()
            .name("clippy-app-hush".into())
            .spawn(move || {
                // SAFETY: COM on this thread for its whole life, balanced by `Com`.
                let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
                let mut held: Held<Real> = Vec::new();
                let mut births: HashMap<u32, u64> = HashMap::new();
                let mut born = |p: u32| {
                    *births
                        .entry(p)
                        .or_insert_with(|| crate::private::created(p))
                };
                while !st.load(Ordering::SeqCst) {
                    let pids = tree.lock().unwrap_or_else(|p| p.into_inner()).clone();
                    if let Ok(all) = sessions() {
                        mute_pass(&pids, &mut born, &mut held, all, &mut FileJournal);
                    }
                    if !held.is_empty() {
                        mu.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                unmute_pass(held, &mut FileJournal);
            })
            .ok();
        Hush {
            stop,
            muted,
            thread,
        }
    }

    /// Whether any session was muted so far.
    #[cfg(test)]
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::SeqCst)
    }
}

impl Drop for Hush {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What the reader thread keeps for the recorder.
#[derive(Default)]
struct Shared {
    pcm: Mutex<Vec<u8>>,
    /// When the sound in `pcm` had been heard by.
    until: Mutex<Option<Instant>>,
    /// The app's tree as last checked: what [`Hush`] mutes.
    tree: Arc<Mutex<Vec<u32>>>,
    /// Why the capture ended early.
    ended: Mutex<Option<String>>,
}

/// The sound of process `pid` and everything it started, captured until this is dropped.
pub struct AppAudio {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// Mutes the app on the owner's speakers; dropped (unmuted) after the capture ends.
    hush: Option<Hush>,
}

impl AppAudio {
    /// Starts capturing; Err with the reason when this Windows or that process can't, or when
    /// its process tree holds another program ([`sound_refusal`]). The app is muted on the
    /// speakers meanwhile only where that keeps its sound ([`hush_proof`]).
    pub fn open(pid: u32) -> Result<AppAudio, String> {
        AppAudio::open_with(pid, true)
    }

    /// [`AppAudio::open`]; `mute` false: the app is heard on the speakers as before (nothing is
    /// muted and this PC is never asked [`hush_proof`]).
    pub fn open_with(pid: u32, mute: bool) -> Result<AppAudio, String> {
        let mut family = Family::of(pid)?;
        let tree = family
            .check()
            .map_err(|others| tree_refusal(&family.name, &others))?;
        AppAudio::start(pid, Some(family), tree, mute)
    }

    /// The capture of `tree` (checked as it runs by `family`), muted on the speakers when asked
    /// and this PC keeps the sound then.
    fn start(
        pid: u32,
        family: Option<Family>,
        tree: Vec<u32>,
        mute: bool,
    ) -> Result<AppAudio, String> {
        let mut audio = AppAudio::open_raw(pid, family, tree)?;
        if mute && mute_allowed(hush_proof()) {
            audio.hush = Some(Hush::start(audio.shared.tree.clone()));
        }
        Ok(audio)
    }

    /// Whether the app is muted on the speakers while this capture lives.
    pub fn hushed(&self) -> bool {
        self.hush.is_some()
    }

    /// The capture alone: nothing is muted. `family`: its tree checked as it runs (None: this
    /// process's own sound, the proof's).
    fn open_raw(pid: u32, family: Option<Family>, tree: Vec<u32>) -> Result<AppAudio, String> {
        let shared = Arc::new(Shared::default());
        *shared.tree.lock().unwrap_or_else(|p| p.into_inner()) = tree;
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let (s, st) = (shared.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("clippy-app-audio".into())
            .spawn(move || run(pid, family, &s, &st, &ready_tx))
            .map_err(|err| format!("sound thread: {err}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(())) => Ok(AppAudio {
                shared,
                stop,
                thread: Some(thread),
                hush: None,
            }),
            Ok(Err(why)) => {
                let _ = thread.join();
                Err(why)
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err("Windows did not open the app's sound.".into())
            }
        }
    }
}

impl AudioSource for AppAudio {
    fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut *self.shared.pcm.lock().unwrap_or_else(|p| p.into_inner()))
    }
    fn ended(&self) -> Option<String> {
        self.shared
            .ended
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn heard_until(&self) -> Option<Instant> {
        *self.shared.until.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for AppAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.hush = None; // the app is heard again only now
    }
}

struct Com(bool);
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances this thread's CoInitializeEx.
            unsafe { CoUninitialize() };
        }
    }
}

fn run(
    pid: u32,
    mut family: Option<Family>,
    shared: &Shared,
    stop: &AtomicBool,
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
) {
    // SAFETY: COM on this thread for its whole life, balanced by `Com`.
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    let opened = (|| -> Result<(IAudioClient, IAudioCaptureClient, HANDLE), String> {
        let client = activate(pid).map_err(|_| {
            "This PC's Windows can't share app sound (Windows 10 2004 or later is needed)."
                .to_string()
        })?;
        let fmt = WAVEFORMATEX {
            wFormatTag: 1,
            nChannels: CHANNELS,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * FRAME as u32,
            nBlockAlign: FRAME as u16,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        // SAFETY: COM objects used on this thread; the format outlives the call.
        unsafe {
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None)
                .map_err(|err| e("Audio setup", &err))?;
            let event =
                CreateEventW(None, false, false, None).map_err(|err| e("Audio event", &err))?;
            client
                .SetEventHandle(event)
                .map_err(|err| e("Audio event", &err))?;
            let service = client
                .GetService::<IAudioCaptureClient>()
                .map_err(|err| e("Audio service", &err))?;
            client.Start().map_err(|err| e("Audio start", &err))?;
            Ok((client, service, event))
        }
    })();
    let (client, service, event) = match opened {
        Ok(v) => v,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    // sound read since the last tree check: given to the recorder only once a check after it
    // has passed (a program that joined the tree meanwhile may be what it is)
    let mut pending: Vec<u8> = Vec::new();
    let mut checked = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        // SAFETY: our own event handle and COM objects, used on this thread.
        unsafe {
            let _ = WaitForSingleObject(event, 50) == WAIT_OBJECT_0;
            loop {
                let Ok(n) = service.GetNextPacketSize() else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let (mut frames, mut flags) = (0u32, 0u32);
                if service
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }
                let count = frames as usize * FRAME;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    let at = pending.len();
                    pending.resize(at + count, 0);
                } else {
                    pending.extend_from_slice(std::slice::from_raw_parts(data, count));
                }
                let _ = service.ReleaseBuffer(frames);
            }
        }
        let Some(f) = family.as_mut() else {
            // this process's own sound (the proof): nothing to check
            shared
                .pcm
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .append(&mut pending);
            continue;
        };
        if checked.elapsed() < TREE_CHECK {
            continue;
        }
        let held = std::mem::take(&mut pending);
        let at = Instant::now();
        checked = at;
        match f.check() {
            Ok(tree) => {
                *shared.tree.lock().unwrap_or_else(|p| p.into_inner()) = tree;
                shared
                    .pcm
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .extend_from_slice(&held);
                *shared.until.lock().unwrap_or_else(|p| p.into_inner()) = Some(at);
            }
            Err(others) => {
                *shared.ended.lock().unwrap_or_else(|p| p.into_inner()) = Some(format!(
                    "another program joined the app's process tree ({}): its sound would have been recorded too",
                    others.join(", ")
                ));
                break;
            }
        }
    }
    // SAFETY: stops and releases what this thread made.
    unsafe {
        let _ = client.Stop();
        drop(service);
        drop(client);
        let _ = CloseHandle(event);
    }
}

/// What this PC said when asked whether a muted app still records ([`hush_proof`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HushProof {
    /// A tone on a muted session came through the process loopback: muting is safe.
    Works,
    /// This PC has no sound output: nothing is heard, nothing to mute.
    NoOutput,
    /// The muted tone was not in the capture, or it could not be told: nothing is muted.
    Not,
}

/// Whether captured PCM (s16le) carries a played sound: a peak well over what dither and
/// resampling leave in a silent stream. The probe's tone peaks near 9,800 at full app volume.
pub fn carries_sound(pcm: &[u8]) -> bool {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b).unsigned_abs())
        .max()
        .unwrap_or(0)
        > 1000
}

/// The app is muted on the speakers only on this proof (where muting would silence the
/// recording the app is heard; no virtual sound device is installed).
pub fn mute_allowed(proof: HushProof) -> bool {
    proof == HushProof::Works
}

/// Asked once per process, on a thread of its own (COM is this thread's alone).
pub fn hush_proof() -> HushProof {
    static PROOF: std::sync::OnceLock<HushProof> = std::sync::OnceLock::new();
    *PROOF.get_or_init(|| {
        std::thread::Builder::new()
            .name("clippy-hush-proof".into())
            .spawn(probe)
            .ok()
            .and_then(|t| t.join().ok())
            .unwrap_or(HushProof::Not)
    })
}

/// The proof: this process plays into a session that is muted BEFORE any sound is made, then a
/// tone for 0.6 s, and looks for it in its own process loopback. Nothing is heard either way.
fn probe() -> HushProof {
    // SAFETY: COM on this thread for its whole life, balanced by `Com`.
    let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
    crate::media::guard();
    let me = std::process::id();
    let Ok(player) = Player::start() else {
        return HushProof::NoOutput;
    };
    let Ok(mut rec) = AppAudio::open_raw(me, None, vec![me]) else {
        return HushProof::Not;
    };
    let mut held: Held<Real> = Vec::new();
    let mut born = |p: u32| crate::private::created(p);
    let began = std::time::Instant::now();
    while own_session_muted() != Some(true) && began.elapsed() < Duration::from_secs(2) {
        if let Ok(all) = sessions() {
            mute_pass(&[me], &mut born, &mut held, all, &mut FileJournal);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut proof = HushProof::Not;
    // the tone is played only into a session that IS muted: never a beep on the speakers
    if own_session_muted() == Some(true) {
        let _ = rec.take();
        player.tone.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(600));
        if carries_sound(&rec.take()) {
            proof = HushProof::Works;
        }
        player.tone.store(false, Ordering::SeqCst);
    }
    // the stream ends (what is still buffered is never played) before the session is given back
    drop(player);
    drop(rec);
    unmute_pass(held, &mut FileJournal);
    proof
}

/// Renders a tone from THIS process on the default output (shared mode, the mix format).
/// Silence until `tone` is set: the session exists (and can be muted) before anything is heard.
struct Player {
    stop: Arc<AtomicBool>,
    tone: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Player {
    fn start() -> Result<Player, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let tone = Arc::new(AtomicBool::new(false));
        let (st, to) = (stop.clone(), tone.clone());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let thread = std::thread::spawn(move || {
            // SAFETY: COM on this thread, balanced by `Com`.
            let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
            let r = (|| unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                        .map_err(|x| e("devices", &x))?;
                let device = devices
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|x| e("no output device", &x))?;
                let client: IAudioClient = device
                    .Activate(CLSCTX_ALL, None)
                    .map_err(|x| e("client", &x))?;
                let fmt = client.GetMixFormat().map_err(|x| e("format", &x))?;
                let (rate, ch, bits) = (
                    (*fmt).nSamplesPerSec,
                    (*fmt).nChannels as usize,
                    (*fmt).wBitsPerSample,
                );
                if bits != 32 {
                    return Err(format!("mix format is {bits} bit"));
                }
                client
                    .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, fmt, None)
                    .map_err(|x| e("init", &x))?;
                let frames_total = client.GetBufferSize().map_err(|x| e("size", &x))?;
                let render: IAudioRenderClient =
                    client.GetService().map_err(|x| e("render", &x))?;
                client.Start().map_err(|x| e("start", &x))?;
                Ok((client, render, rate, ch, frames_total))
            })();
            let (client, render, rate, ch, total) = match r {
                Ok(v) => v,
                Err(why) => {
                    let _ = ready_tx.send(Err(why));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(()));
            let mut phase = 0f32;
            while !st.load(Ordering::SeqCst) {
                // SAFETY: our own client/render objects, on this thread.
                unsafe {
                    let used = client.GetCurrentPadding().unwrap_or(total);
                    // at most ~150 ms ahead: a full one-second buffer played the tone a
                    // second after it was asked for (and went on a second after it was stopped)
                    let room = if used >= rate / 10 {
                        0
                    } else {
                        total.saturating_sub(used).min(rate / 20)
                    };
                    if room > 0 {
                        #[allow(clippy::collapsible_if)]
                        if let Ok(buf) = render.GetBuffer(room) {
                            let out = std::slice::from_raw_parts_mut(
                                buf.cast::<f32>(),
                                room as usize * ch,
                            );
                            for frame in out.chunks_mut(ch) {
                                let v = if to.load(Ordering::SeqCst) {
                                    (phase * std::f32::consts::TAU).sin() * 0.3
                                } else {
                                    0.0
                                };
                                phase = (phase + 440.0 / rate as f32).fract();
                                frame.fill(v);
                            }
                            let _ = render.ReleaseBuffer(room, 0);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            // SAFETY: stops our own client.
            unsafe {
                let _ = client.Stop();
            }
        });
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Player {
                stop,
                tone,
                thread: Some(thread),
            }),
            Ok(Err(why)) => Err(why),
            Err(_) => Err("the player did not start".into()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Whether this process's sessions on the default output are muted (None: no session).
fn own_session_muted() -> Option<bool> {
    // SAFETY: COM on this (test) thread, initialised by the caller.
    unsafe {
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
        let list = manager.GetSessionEnumerator().ok()?;
        let mut out = None;
        for i in 0..list.GetCount().ok()? {
            let control = list.GetSession(i).ok()?;
            if control
                .cast::<IAudioSessionControl2>()
                .ok()?
                .GetProcessId()
                .ok()?
                == std::process::id()
            {
                let m = control
                    .cast::<ISimpleAudioVolume>()
                    .ok()?
                    .GetMute()
                    .ok()?
                    .as_bool();
                out = Some(out.unwrap_or(true) && m);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn a_tone_is_a_sound_and_silence_or_dither_is_not() {
        let pcm = |amp: f32| -> Vec<u8> {
            (0..4800)
                .flat_map(|i| {
                    let v =
                        ((i as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU).sin() * amp) as i16;
                    v.to_le_bytes()
                })
                .collect()
        };
        assert!(carries_sound(&pcm(9830.0)), "the probe's tone");
        assert!(
            carries_sound(&pcm(2000.0)),
            "the tone with the app turned down"
        );
        assert!(!carries_sound(&pcm(0.0)), "silence");
        assert!(!carries_sound(&pcm(40.0)), "dither");
        assert!(!carries_sound(&[]), "nothing captured");
    }

    /// The process loopback takes the whole tree: as built `tree` followed every parent link,
    /// so a stale one (a dead parent's pid reused by the app) pulled an older, unrelated program
    /// in, and its sound (and mute) with it.
    #[test]
    fn a_child_born_before_its_parent_is_not_in_the_tree() {
        // 10 the app (born 100); 11 its renderer (born 150); 12 an owner's program born at 50
        // whose dead parent's pid was 10; 13 a child of 11 (born 160); 14 unknown birth
        let procs = [(10, 1), (11, 10), (12, 10), (13, 11), (14, 11), (20, 1)];
        let births: HashMap<u32, u64> =
            [(10, 100), (11, 150), (12, 50), (13, 160), (14, 0), (20, 10)].into();
        let mut born = |p: u32| births[&p];
        assert_eq!(tree_of(10, &procs, &mut born), vec![10, 11, 13, 14]);
    }

    fn kin(name: &str, image: Option<&str>, launched: bool, leaf: bool) -> Kin {
        Kin {
            name: name.into(),
            image: image.map(str::to_string),
            launched,
            leaf,
        }
    }

    /// As built `record window=<File Explorer> sound=true mute=true` recorded and silenced
    /// everything the owner had started from Start or the taskbar. The sound is the app's
    /// only when its whole tree is the app's own program.
    #[test]
    fn the_sound_is_recorded_only_when_the_whole_tree_is_the_apps_own() {
        let win = r"C:\Windows";
        let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
        let folder = install_folder(edge, win);
        assert_eq!(
            folder.as_deref(),
            Some(r"c:\program files (x86)\microsoft\edge\application\")
        );
        assert_eq!(
            install_folder(r"C:\Windows\System32\notepad.exe", win),
            None
        );
        assert_eq!(install_folder(r"C:\app.exe", win), None, "a drive's root");
        // the app, its helpers in its folder, a process clippy started, a console host
        let ok = [
            kin("msedge.exe", Some(edge), false, false),
            kin(
                "msedge_pwa_launcher.exe",
                Some(r"C:\Program Files (x86)\Microsoft\Edge\Application\131.0\x.exe"),
                false,
                true,
            ),
            kin("python.exe", Some(r"C:\Python312\python.exe"), true, true),
            kin(
                "conhost.exe",
                Some(r"C:\Windows\System32\conhost.exe"),
                false,
                true,
            ),
        ];
        assert!(outsiders(edge, folder.as_deref(), &ok).is_empty());
        // another program, one that can't be read, a console host that started something
        let bad = [
            kin("msedge.exe", Some(edge), false, false),
            kin(
                "Spotify.exe",
                Some(r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe"),
                false,
                true,
            ),
            kin(
                "Spotify.exe",
                Some(r"C:\Users\x\AppData\Roaming\Spotify\Spotify.exe"),
                false,
                true,
            ),
            kin("game.exe", None, false, true),
            kin(
                "conhost.exe",
                Some(r"C:\Windows\System32\conhost.exe"),
                false,
                false,
            ),
            kin("vlc.exe", Some(r"C:\VLC\vlc.exe"), false, true),
        ];
        let others = outsiders(edge, folder.as_deref(), &bad);
        assert_eq!(
            others,
            ["Spotify.exe", "game.exe", "conhost.exe", "vlc.exe"]
        );
        let said = tree_refusal("msedge.exe", &others);
        assert!(
            said.starts_with("sound: msedge.exe's process tree also holds Spotify.exe, game.exe, conhost.exe and 1 more (their sound would be recorded too)")
                && said.ends_with("record without sound, or start the app with launch"),
            "{said}"
        );
        // Notepad: only Notepad itself counts as its own (System32 is no install folder)
        let np = r"C:\Windows\System32\notepad.exe";
        let cmd = [kin(
            "cmd.exe",
            Some(r"C:\Windows\System32\cmd.exe"),
            false,
            true,
        )];
        assert_eq!(
            outsiders(np, install_folder(np, win).as_deref(), &cmd),
            ["cmd.exe"]
        );
        // shells and launchers are refused by name, whatever their tree holds now
        for s in [
            "explorer.exe",
            "WindowsTerminal.exe",
            "cmd.exe",
            "pwsh.exe",
            "steam.exe",
        ] {
            assert!(SHELLS.iter().any(|x| x.eq_ignore_ascii_case(s)), "{s}");
        }
        assert!(shell_refusal("explorer.exe").contains("shell or launcher"));
    }

    /// Live: File Explorer is refused by name, and a program this process starts (another
    /// program than its own) is found in its tree and named.
    #[test]
    fn a_shell_is_refused_and_another_program_in_the_tree_is_named() {
        let explorer = crate::private::snapshot()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case("explorer.exe"));
        if let Some(x) = explorer {
            let why = sound_refusal(x.pid).expect("explorer refused");
            assert!(why.contains("shell or launcher"), "{why}");
        }
        use std::os::windows::process::CommandExt;
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 30 127.0.0.1 >nul"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .unwrap();
        let mut f = Family::of(std::process::id()).unwrap();
        let got = f.check();
        let _ = child.kill();
        let _ = child.wait();
        let others = got.expect_err("cmd.exe is in this process's tree");
        assert!(
            others.iter().any(|o| o.eq_ignore_ascii_case("cmd.exe")),
            "{others:?}"
        );
    }

    /// What the stand-in sessions and journal did, in order.
    type Log = Rc<RefCell<Vec<String>>>;

    #[derive(Clone)]
    struct Fake {
        pid: u32,
        inst: String,
        muted: Rc<RefCell<bool>>,
        log: Log,
        refuse: bool,
    }
    impl Session for Fake {
        fn pid(&self) -> Option<u32> {
            Some(self.pid)
        }
        fn inst(&self) -> Option<String> {
            Some(self.inst.clone())
        }
        fn muted(&self) -> Option<bool> {
            Some(*self.muted.borrow())
        }
        fn set_mute(&self, on: bool) -> bool {
            if self.refuse {
                return false;
            }
            self.log.borrow_mut().push(format!(
                "{} {}",
                if on { "mute" } else { "unmute" },
                self.inst
            ));
            *self.muted.borrow_mut() = on;
            true
        }
    }
    struct FakeJournal {
        log: Log,
        entries: Vec<Entry>,
        writable: bool,
    }
    impl Journal for FakeJournal {
        fn add(&mut self, e: &Entry) -> bool {
            if !self.writable {
                return false;
            }
            self.log.borrow_mut().push(format!("journal {}", e.inst));
            self.entries.push(e.clone());
            true
        }
        fn remove(&mut self, inst: &str) {
            self.log.borrow_mut().push(format!("forget {inst}"));
            self.entries.retain(|e| e.inst != inst);
        }
    }

    fn fake(log: &Log, pid: u32, inst: &str, muted: bool) -> Fake {
        Fake {
            pid,
            inst: inst.into(),
            muted: Rc::new(RefCell::new(muted)),
            log: log.clone(),
            refuse: false,
        }
    }

    /// As built: a mute happened though its journal entry was not written (a kill then left it
    /// muted for good); a session already muted by the owner was journaled and later unmuted;
    /// a held session something unmuted was journaled again every 100 ms (thousands over a long
    /// recording); a session of a process outside the checked tree was muted too.
    #[test]
    fn a_mute_is_journaled_first_and_only_what_clippy_changed_is_given_back() {
        let log: Log = Rc::default();
        let app = fake(&log, 10, "app#1", false);
        let owners = fake(&log, 10, "app#2", true); // muted by the owner before
        let other = fake(&log, 99, "music#1", false); // not in the tree
        let all = || vec![app.clone(), owners.clone(), other.clone()];
        let mut j = FakeJournal {
            log: log.clone(),
            entries: Vec::new(),
            writable: true,
        };
        let mut born = |_| 7u64;
        let mut held: Held<Fake> = Vec::new();
        mute_pass(&[10, 11], &mut born, &mut held, all(), &mut j);
        assert_eq!(*log.borrow(), ["journal app#1", "mute app#1"]);
        assert_eq!(j.entries.len(), 1);
        assert_eq!((j.entries[0].app_pid, j.entries[0].app_born), (10, 7));
        // something unmutes it: muted again, not journaled again, held once
        *app.muted.borrow_mut() = false;
        for _ in 0..5 {
            mute_pass(&[10, 11], &mut born, &mut held, all(), &mut j);
        }
        assert_eq!(held.len(), 1);
        assert_eq!(j.entries.len(), 1);
        assert_eq!(*log.borrow(), ["journal app#1", "mute app#1", "mute app#1"]);
        // the end: only clippy's own mute is given back
        unmute_pass(held, &mut j);
        assert!(!*app.muted.borrow() && *owners.muted.borrow() && !*other.muted.borrow());
        assert!(j.entries.is_empty());
        // a journal that can't be written: nothing is muted
        log.borrow_mut().clear();
        let mut ro = FakeJournal {
            log: log.clone(),
            entries: Vec::new(),
            writable: false,
        };
        let mut held: Held<Fake> = Vec::new();
        mute_pass(&[10], &mut born, &mut held, all(), &mut ro);
        assert!(log.borrow().is_empty() && held.is_empty() && !*app.muted.borrow());
        // a mute Windows refuses: its entry goes again
        let mut stuck = fake(&log, 10, "app#3", false);
        stuck.refuse = true;
        mute_pass(&[10], &mut born, &mut held, vec![stuck], &mut j);
        assert_eq!(*log.borrow(), ["journal app#3", "forget app#3"]);
        assert!(j.entries.is_empty() && held.is_empty());
    }

    /// As built the restore unmuted every muted session whose program matched, within a week:
    /// one the OWNER muted themselves too. It unmutes only the instances clippy journaled.
    #[test]
    fn what_a_dead_run_left_muted_is_unmuted_at_the_next_start_and_nothing_else() {
        let e = |pid: u32, born: u64, app_pid: u32, inst: &str| Entry {
            pid,
            born,
            secs: 1_000,
            app_pid,
            app_born: 5,
            inst: inst.into(),
        };
        let journal = vec![
            e(100, 7, 10, "game#1"),  // its run is gone: unmute
            e(200, 9, 11, "edge#1"),  // its run is recording now: leave it
            e(300, 4, 12, "music#1"), // pid 300 is a NEW process (another birth): gone
            e(42, 1, 13, "mine#1"),   // this process's own
        ];
        // the text form reads back the same (an identifier with spaces included)
        let spaced = vec![e(
            1,
            2,
            3,
            r"{0.0.0}.{a}|\Device\Program Files\x.exe%b{x}|1%b3",
        )];
        assert_eq!(parse_journal(&journal_text(&spaced)), spaced);
        assert_eq!(parse_journal(&journal_text(&journal)), journal);
        assert!(parse_journal("garbage\n12 x 3 y\n1 2 3 4 5\n").is_empty());
        let alive = |pid: u32, born: u64| (pid, born) == (200, 9) || (pid, born) == (300, 5);
        let (todo, left) = to_restore(journal.clone(), false, 42, alive);
        assert_eq!(todo, vec![journal[0].clone(), journal[2].clone()]);
        assert_eq!(left, vec![journal[1].clone(), journal[3].clone()]);
        let (todo_own, _) = to_restore(journal.clone(), true, 42, alive);
        assert_eq!(todo_own, vec![journal[3].clone()]);
        // the sessions now: the game's (still muted by the dead run), the owner's own muted
        // copy of the game (another instance), the music app not running
        let log: Log = Rc::default();
        let game = fake(&log, 10, "game#1", true);
        let owners = fake(&log, 15, "game#2", true);
        let (n, found) = restore_pass(&todo, vec![game.clone(), owners.clone()]);
        assert_eq!((n, found.clone()), (1, vec!["game#1".to_string()]));
        assert!(!*game.muted.borrow() && *owners.muted.borrow());
        // the music app: kept while its process lives, dropped once it is gone
        let app_alive = |pid: u32, _| pid == 12;
        assert_eq!(
            still_to_restore(todo.clone(), &found, 2_000, app_alive),
            vec![journal[2].clone()]
        );
        assert!(still_to_restore(todo.clone(), &found, 2_000, |_, _| false).is_empty());
        let week = JOURNAL_KEEP.as_secs();
        assert!(still_to_restore(todo, &found, 1_000 + week + 1, app_alive).is_empty());
    }

    /// The journal file itself: its turns are taken across processes (a lock file no other
    /// process can open meanwhile), and it lives in the test's own settings folder.
    #[test]
    fn the_journal_is_locked_across_processes_and_kept_in_the_test_folder() {
        let path = journal_path().unwrap();
        assert!(
            path.starts_with(std::env::temp_dir()),
            "tests never touch the real journal: {}",
            path.display()
        );
        let held = JournalLock::take(&path).unwrap();
        // another process opening the lock (no sharing) is refused while it is held
        use std::os::windows::fs::OpenOptionsExt;
        let other = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(path.with_extension("lock"));
        assert!(other.is_err(), "the lock is open to another opener");
        drop(held);
        let inst = format!("test#{}", crate::media::hex8());
        let mut j = FileJournal;
        let entry = Entry {
            pid: me().0,
            born: me().1,
            secs: now_secs(),
            app_pid: 1,
            app_born: 1,
            inst: inst.clone(),
        };
        assert!(j.add(&entry));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(parse_journal(&text).contains(&entry));
        j.remove(&inst);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(!parse_journal(&text).iter().any(|e| e.inst == inst));
    }

    #[test]
    fn muting_needs_the_proof_and_nothing_else_mutes() {
        assert!(mute_allowed(HushProof::Works));
        assert!(
            !mute_allowed(HushProof::Not),
            "loopback follows the mute: the app is heard"
        );
        assert!(!mute_allowed(HushProof::NoOutput));
    }

    /// This process's own sound, as [`AppAudio::open_with`] captures an app's (the test process's
    /// tree is not checked: parallel tests start programs under it).
    fn own(mute: bool) -> Result<AppAudio, String> {
        let me = std::process::id();
        AppAudio::start(me, None, vec![me], mute)
    }

    /// The owner's two asks together: a recording HAS the app's sound, and the app is not
    /// heard while it is made - the second only where this PC shows it keeps the first.
    #[test]
    fn an_app_is_muted_only_where_that_keeps_its_sound_in_the_recording() {
        // SAFETY: COM for this test thread.
        let _com = Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok());
        let proof = hush_proof();
        let player = match Player::start() {
            Ok(p) => p,
            Err(why) => {
                // a PC with no sound output: no proof, so nothing is muted
                assert_eq!(proof, HushProof::NoOutput, "no sound output: {why}");
                if let Ok(rec) = own(true) {
                    assert!(!rec.hushed(), "nothing is muted without the proof");
                }
                eprintln!("no sound output here ({why}): the muted half runs on a PC with one");
                return;
            }
        };
        assert_ne!(proof, HushProof::NoOutput);
        let mut rec = match own(true) {
            Ok(r) => r,
            Err(why) => {
                eprintln!("skipped: no process loopback here ({why})");
                return;
            }
        };
        assert_eq!(rec.hushed(), proof == HushProof::Works);
        if rec.hushed() {
            // the (silent) stream's session is found and muted BEFORE anything is played
            let t = std::time::Instant::now();
            while rec.hush.as_ref().is_some_and(|h| !h.muted())
                && t.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(own_session_muted(), Some(true), "muted while recording");
            let _ = rec.take();
            player.tone.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(800));
            let pcm = rec.take();
            player.tone.store(false, Ordering::SeqCst);
            assert!(
                carries_sound(&pcm),
                "the muted app's tone is in the recording ({} bytes)",
                pcm.len()
            );
            assert_eq!(own_session_muted(), Some(true));
            drop(player);
            drop(rec);
            assert_eq!(
                own_session_muted(),
                Some(false),
                "heard again once the recording ended"
            );
        } else {
            // this PC's loopback follows the mute (or could not be asked): the app is left
            // as it is, and no tone is played here - it would be heard
            assert_ne!(own_session_muted(), Some(true), "nothing was muted");
            eprintln!("this PC: {proof:?} - a recorded app is heard while it is recorded");
        }
    }
}
