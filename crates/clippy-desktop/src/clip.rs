//! The clipboard: read text (or what kinds of thing it holds), write text. A copy its app
//! marked private - any password manager's password copies, anything kept out
//! of Windows' clipboard history or cloud clipboard - is never read, nor one a private
//! process owns.

use crate::util::wide;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::core::PCWSTR;

const PRIVATE_FORMATS: &[&str] = &[
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
    "Clipboard Viewer Ignore",
];

struct Open;
impl Open {
    fn new() -> Result<Open, String> {
        crate::desktop::guard_real("the clipboard")?;
        for _ in 0..10 {
            // SAFETY: opened for this thread, closed in Drop.
            if unsafe { OpenClipboard(Some(HWND::default())) }.is_ok() {
                return Ok(Open);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err("another app holds the clipboard open; try again".into())
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: closes what `new` opened.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn format_id(name: &str) -> u32 {
    let w = wide(name);
    // SAFETY: a NUL-terminated name.
    unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
}

fn has(fmt: u32) -> bool {
    // SAFETY: a pure query.
    unsafe { IsClipboardFormatAvailable(fmt) }.is_ok()
}

/// Whether the clipboard holds files (copied in a folder) or a picture: a paste of it into a
/// page would upload it. Only looked at, never opened or read (the clipboard is the owner's, one
/// for the session, the hidden desktops' too).
pub fn holds_file_or_picture() -> bool {
    // CF_BITMAP 2, CF_DIB 8, CF_DIBV5 17
    has(u32::from(CF_HDROP.0))
        || [2u32, 8, 17].into_iter().any(has)
        || [
            "PNG",
            "image/png",
            "FileName",
            "FileNameW",
            "Shell IDList Array",
        ]
        .into_iter()
        .any(|n| has(format_id(n)))
}

fn text() -> Option<String> {
    // SAFETY: the clipboard is open; the handle's memory is locked only while copied.
    unsafe {
        let h = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?;
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return None;
        }
        let max = GlobalSize(g) / 2;
        let n = (0..max).position(|i| *p.add(i) == 0).unwrap_or(max);
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let _ = GlobalUnlock(g);
        Some(s)
    }
}

fn files() -> Vec<String> {
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    let mut out = Vec::new();
    // SAFETY: the clipboard is open; DragQueryFileW reads the HDROP it holds.
    unsafe {
        let Ok(h) = GetClipboardData(u32::from(CF_HDROP.0)) else {
            return out;
        };
        let drop = HDROP(h.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        for i in 0..n.min(200) {
            let mut buf = vec![0u16; 1024];
            let len = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            out.push(String::from_utf16_lossy(&buf[..len]));
        }
    }
    out
}

pub fn read(private: &crate::private::Private, max: usize) -> Result<serde_json::Value, String> {
    let _o = Open::new()?;
    if PRIVATE_FORMATS.iter().any(|f| has(format_id(f))) {
        return Err("the clipboard holds something its app marked private (a password copy, most likely): not read".into());
    }
    // SAFETY: a pure query of the clipboard's owner window.
    let owner = unsafe { GetClipboardOwner() }.unwrap_or_default();
    if !owner.0.is_null() && private.has(crate::win::pid_of(owner)) {
        return Err(format!(
            "the clipboard was filled by {}: not read",
            crate::ext::brand().private_kind()
        ));
    }
    if has(u32::from(CF_UNICODETEXT.0))
        && let Some(t) = text()
    {
        if let Some(why) = ownerless_text_refusal(owner.0.is_null(), &t) {
            return Err(why);
        }
        let n = t.chars().count();
        let shown: String = t.chars().take(max).collect();
        return Ok(
            serde_json::json!({"kind": "text", "characters": n, "text": shown, "cut": n > max}),
        );
    }
    if has(u32::from(CF_HDROP.0)) {
        return Ok(serde_json::json!({"kind": "files", "files": files()}));
    }
    if has(8) || has(2) || has(17) {
        // CF_DIB / CF_BITMAP / CF_DIBV5
        return Ok(
            serde_json::json!({"kind": "image", "note": "an image (take a screenshot to see the screen instead)"}),
        );
    }
    Ok(serde_json::json!({"kind": "empty"}))
}

/// Text on the clipboard with no window behind it (`bw get password x | clip`: a console tool
/// that has ended by the time it is read) that looks like ONE secret: not read (pure).
pub fn ownerless_text_refusal(no_owner: bool, text: &str) -> Option<String> {
    (no_owner && looks_like_secret(text)).then(|| {
        "the clipboard holds one word of mixed letters, digits or symbols that no window put there (what a command-line password manager copies): not read. Text copied from a window is read as usual".to_string()
    })
}

/// Whether text looks like one secret (a password, a token): a single word with no space in it,
/// 8 to 200 characters, mixing at least two of lower case, upper case, digits and symbols; not
/// a path and not a web address (unless it carries a user and password) (pure).
pub fn looks_like_secret(text: &str) -> bool {
    let t = text.trim();
    let n = t.chars().count();
    if !(8..=200).contains(&n) || t.chars().any(char::is_whitespace) {
        return false;
    }
    let low = t.to_ascii_lowercase();
    if let Some(rest) = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"))
    {
        // an address is read, unless it carries a user and password
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        return authority.contains('@');
    }
    let b = t.as_bytes();
    let drive =
        b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    let prefixed = ["\\\\", "/", "./", "../", ".\\", "..\\", "~/", "~\\", "%"]
        .iter()
        .any(|p| t.starts_with(p));
    // `src\main.rs`, `docs/notes.md`: parts with a file's extension at the end
    let file_like = t.contains(['\\', '/']) && {
        let last = t.rsplit(['\\', '/']).next().unwrap_or("");
        last.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
    };
    if drive || prefixed || file_like || t.contains('\\') {
        return false;
    }
    let kinds = [
        t.chars().any(|c| c.is_lowercase()),
        t.chars().any(|c| c.is_uppercase()),
        t.chars().any(|c| c.is_ascii_digit()),
        t.chars().any(|c| !c.is_alphanumeric()),
    ];
    kinds.iter().filter(|k| **k).count() >= 2
}

pub fn write(text: &str) -> Result<(), String> {
    let _o = Open::new()?;
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the clipboard is open; the moveable block is filled then handed to the clipboard,
    // which owns it from SetClipboardData on.
    unsafe {
        EmptyClipboard().map_err(|e| e.message())?;
        let g = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(|e| e.message())?;
        let p = GlobalLock(g) as *mut u16;
        if p.is_null() {
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(g.0)))
            .map_err(|e| e.message())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{looks_like_secret, ownerless_text_refusal};

    /// Text no window put there that looks like one secret is not read, whatever program is
    /// running now (`bw` has ended by the time it is read); ordinary text is.
    #[test]
    fn ownerless_text_that_looks_like_one_secret_is_not_read() {
        for secret in [
            "Tr0ub4dor&3",
            "hunter2hunter2",
            "ghp_abcdEFGH1234ijkl5678",
            "S3cretPass\r\n",
            "correct-horse-battery-staple",
            "https://user:pw123@host.example/x",
        ] {
            assert!(looks_like_secret(secret), "{secret:?}");
            let why = ownerless_text_refusal(true, secret).expect("refused");
            assert!(
                why.contains("password manager") && why.contains("from a window"),
                "{why}"
            );
            // copied from a window: read
            assert_eq!(ownerless_text_refusal(false, secret), None);
        }
        for text in [
            "several words of ordinary text",
            "line one\nline two",
            "short1",
            "password",
            "C:\\Users\\x\\notes.txt",
            "src/main.rs",
            "https://example.com/a/b?q=1",
            "\\\\server\\share",
            "./build.sh",
            "",
        ] {
            assert!(!looks_like_secret(text), "{text:?}");
            assert_eq!(ownerless_text_refusal(true, text), None, "{text:?}");
        }
    }
}
