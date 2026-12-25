//! A Chromium window's page, pictured by the browser itself (its DevTools port).
//!
//! Windows composes only the desktop that is shown, so a Chromium window (Edge, Chrome, an
//! Electron app, a WebView2 host) on a hidden desktop gives `PrintWindow` ONE picture, its
//! first, for as long as it runs (GPU on or off, with every PrintWindow flag, redrawn or
//! layered). The page itself keeps running there, and the browser
//! renders it into a picture when asked: `Page.captureScreenshot`, ~65 ms for 840x560 as
//! JPEG, and each one is what the page shows at that moment.
//!
//! What this talks to: a Chromium browser STARTED with a DevTools port on a profile folder of
//! its own (the wall refuses a browser on the owner's profile and holds a signed-in folder
//! private, `private.rs`). Clippy's own browser (`launch msedge.exe <page>`, `web`) is given a
//! named free port (`--remote-debugging-port=<n>`: 0 would make the page see
//! `navigator.webdriver`) while the owner's DevTools setting is on (`<program> devtools`), and
//! none while it is off; an agent's browser on a folder of its own may take `=0`, and the port
//! it took is read from `<folder>/DevToolsActivePort`. Chromium listens on 127.0.0.1 only
//! (no `--remote-debugging-address` is ever given, and an agent's line naming one is refused).
//!
//! The port asks for no password: while the browser runs, any program on this PC, under any
//! Windows account, can drive it, with the sign-ins its profile holds and without the purchase
//! question. Clippy itself sends two requests and nothing else: `/json/list` (which page the
//! window shows) and a picture of that page (`Page.captureScreenshot`). Nothing is evaluated,
//! opened or read in the browser through it.

use crate::capture::{self, Image};
use crate::util::Rect;
use base64::Engine;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the browser has to answer (a page that is not shown never draws: said, not waited on).
const WAIT: Duration = Duration::from_secs(4);
const MAX_MESSAGE: usize = 64 << 20;

/// The port in a profile folder's `DevToolsActivePort` (its first line), None when the browser
/// was started without one.
pub fn port_in(profile: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(profile.join("DevToolsActivePort")).ok()?;
    text.lines().next()?.trim().parse().ok().filter(|p| *p != 0)
}

/// The port a command line names outright (`--remote-debugging-port=9222`, the last one);
/// None for 0 ("pick one": the folder's file says which) and when there is none.
pub fn port_named(cmd: &str) -> Option<u16> {
    const KEY: &str = "--remote-debugging-port=";
    let lower = cmd.to_ascii_lowercase();
    let at = lower.rfind(KEY)? + KEY.len();
    let digits: String = lower[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok().filter(|p| *p != 0)
}

fn connect(port: u16) -> Result<TcpStream, String> {
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    // loopback: a browser that is there takes it at once (Windows spends the whole time on
    // one that is gone)
    let s = TcpStream::connect_timeout(&to, Duration::from_millis(400))
        .map_err(|e| format!("DevTools port {port}: {e}"))?;
    let _ = s.set_read_timeout(Some(WAIT));
    let _ = s.set_write_timeout(Some(WAIT));
    let _ = s.set_nodelay(true);
    Ok(s)
}

fn io(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            "the browser did not answer (a page that is not shown never draws)".into()
        }
        _ => format!("DevTools: {e}"),
    }
}

/// A response's head (to the empty line) and what was read past it.
fn read_head(s: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let rest = got.split_off(at + 4);
            return Ok((String::from_utf8_lossy(&got).into_owned(), rest));
        }
        if got.len() > 64 << 10 {
            return Err("DevTools: no end to the answer's head".into());
        }
        match s.read(&mut buf).map_err(io)? {
            0 => return Err("DevTools: the browser hung up".into()),
            n => got.extend_from_slice(&buf[..n]),
        }
    }
}

fn http_get(port: u16, path: &str) -> Result<String, String> {
    let mut s = connect(port)?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .map_err(io)?;
    let (head, mut body) = read_head(&mut s)?;
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(format!(
            "DevTools: {}",
            head.lines().next().unwrap_or_default()
        ));
    }
    let length = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("content-length")
            .then(|| v.trim().parse::<usize>().ok())?
    });
    let mut buf = [0u8; 16384];
    while length.is_none_or(|n| body.len() < n) && body.len() <= 4 << 20 {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
        }
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The page a window shows, out of the browser's list (`/json/list`), as the path its DevTools
/// socket is at. A browser window's title begins with its page's title (an app window's IS
/// it); with one page open that page is it; several pages and none in the title: None (a
/// wrong page's picture would pass for this window). Several when two pages have one title and
/// one address: [`Page::open`] tells them apart by where their windows are.
pub fn pick(list: &str, title: &str, url: impl FnOnce() -> Option<String>) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(list).ok()?;
    let pages: Vec<(&str, &str)> = v
        .as_array()?
        .iter()
        .filter(|t| t["type"] == "page")
        .filter_map(|t| Some((t["id"].as_str()?, t["title"].as_str().unwrap_or_default())))
        .filter(|(id, _)| {
            !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .collect();
    // the window's title is the page's, or the page's and what the browser adds after it
    let shows = |t: &str| {
        !t.is_empty()
            && title.strip_prefix(t).is_some_and(|rest| {
                rest.is_empty()
                    || rest.starts_with(" - ")
                    || rest.starts_with(" \u{2014} ")
                    || rest.starts_with(" and ")
            })
    };
    let best = pages
        .iter()
        .filter(|(_, t)| shows(t))
        .map(|(_, t)| t.len())
        .max()?;
    let alike: Vec<&str> = pages
        .iter()
        .filter(|(_, t)| shows(t) && t.len() == best)
        .map(|(id, _)| *id)
        .collect();
    // two pages of one title (another agent's in the shared browser among them): the window's
    // own address says which, and with none it is not guessed
    let alike = match alike.as_slice() {
        [one] => vec![*one],
        many => {
            let at = url()?;
            let of = |id: &str| {
                v.as_array().is_some_and(|a| {
                    a.iter()
                        .any(|t| t["id"] == id && t["url"].as_str() == Some(at.as_str()))
                })
            };
            many.iter().copied().filter(|id| of(id)).collect()
        }
    };
    (!alike.is_empty()).then(|| {
        alike
            .iter()
            .map(|id| format!("/devtools/page/{id}"))
            .collect()
    })
}

/// The process listening on loopback `port` (IPv4 or IPv6), None when none is.
#[cfg(windows)]
pub fn listener_pid(port: u16) -> Option<u32> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    let table = |family: u16| -> Vec<u8> {
        let mut size = 0u32;
        // SAFETY: the first call only sizes; the second fills a buffer of that size (grown
        // between calls when the table grew).
        unsafe {
            let _ = GetExtendedTcpTable(
                None,
                &mut size,
                false,
                u32::from(family),
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            for _ in 0..3 {
                let mut buf = vec![0u8; size as usize + 1024];
                size = buf.len() as u32;
                let r = GetExtendedTcpTable(
                    Some(buf.as_mut_ptr().cast()),
                    &mut size,
                    false,
                    u32::from(family),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                );
                if r == 0 {
                    buf.truncate(size as usize);
                    return buf;
                }
            }
        }
        Vec::new()
    };
    // where each row starts: after the count (the rows' members are all 4-byte aligned)
    let rows = |buf: &[u8], row: usize| -> Vec<usize> {
        if buf.len() < 4 {
            return Vec::new();
        }
        let n = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        (0..n)
            .map(|i| 4 + i * row)
            .take_while(|at| at + row <= buf.len())
            .collect()
    };
    let v4 = table(AF_INET.0);
    for at in rows(&v4, size_of::<MIB_TCPROW_OWNER_PID>()) {
        // SAFETY: `at` is a whole row inside the buffer; read unaligned.
        let r: MIB_TCPROW_OWNER_PID = unsafe { std::ptr::read_unaligned(v4[at..].as_ptr().cast()) };
        if u16::from_be(r.dwLocalPort as u16) == port {
            return Some(r.dwOwningPid);
        }
    }
    let v6 = table(AF_INET6.0);
    for at in rows(&v6, size_of::<MIB_TCP6ROW_OWNER_PID>()) {
        // SAFETY: as above.
        let r: MIB_TCP6ROW_OWNER_PID =
            unsafe { std::ptr::read_unaligned(v6[at..].as_ptr().cast()) };
        if u16::from_be(r.dwLocalPort as u16) == port {
            return Some(r.dwOwningPid);
        }
    }
    None
}

/// Whether process `a` and process `b` are one process tree: the same, or one an ancestor of
/// the other (each born after its parent, so a reused pid breaks the chain).
pub fn same_tree(a: u32, b: u32, procs: &[(u32, u32)], born: &dyn Fn(u32) -> u64) -> bool {
    if a == b {
        return true;
    }
    let parent: std::collections::HashMap<u32, u32> = procs.iter().copied().collect();
    let up = |from: u32, to: u32| {
        let mut at = from;
        for _ in 0..16 {
            let Some(&p) = parent.get(&at) else {
                return false;
            };
            if p == at || p == 0 {
                return false;
            }
            let (bp, ba) = (born(p), born(at));
            if bp == 0 || ba == 0 || bp > ba {
                return false;
            }
            if p == to {
                return true;
            }
            at = p;
        }
        false
    };
    up(a, b) || up(b, a)
}

/// A WebSocket to the browser: what RFC 6455 asks of a client and no more (text out, masked;
/// whole messages in, pings answered).
struct Ws {
    s: TcpStream,
    held: Vec<u8>,
}

impl Ws {
    fn open(port: u16, path: &str) -> Result<Ws, String> {
        let mut s = connect(port)?;
        let mut key = [0u8; 16];
        let _ = getrandom::fill(&mut key);
        let key = base64::engine::general_purpose::STANDARD.encode(key);
        // no Origin: the browser takes a socket from a program, and refuses one from a web page
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .map_err(io)?;
        let (head, held) = read_head(&mut s)?;
        if !head.starts_with("HTTP/1.1 101") {
            return Err(format!(
                "DevTools: {}",
                head.lines().next().unwrap_or_default()
            ));
        }
        Ok(Ws { s, held })
    }

    fn send(&mut self, op: u8, payload: &[u8]) -> Result<(), String> {
        let n = payload.len();
        let mut f = Vec::with_capacity(n + 14);
        f.push(0x80 | op);
        match n {
            0..=125 => f.push(0x80 | n as u8),
            126..=0xFFFF => {
                f.push(0x80 | 126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
            _ => {
                f.push(0x80 | 127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        let mut mask = [0u8; 4];
        let _ = getrandom::fill(&mut mask);
        f.extend_from_slice(&mask);
        f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.s.write_all(&f).map_err(io)
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        let mut buf = [0u8; 65536];
        while self.held.len() < n {
            match self.s.read(&mut buf).map_err(io)? {
                0 => return Err("DevTools: the browser hung up".into()),
                got => self.held.extend_from_slice(&buf[..got]),
            }
        }
        let rest = self.held.split_off(n);
        Ok(std::mem::replace(&mut self.held, rest))
    }

    /// The next whole message (its frames joined).
    fn message(&mut self) -> Result<Vec<u8>, String> {
        let mut whole = Vec::new();
        loop {
            let h = self.take(2)?;
            let (fin, op, masked) = (h[0] & 0x80 != 0, h[0] & 0x0F, h[1] & 0x80 != 0);
            let n = match h[1] & 0x7F {
                126 => u64::from(u16::from_be_bytes(
                    self.take(2)?.try_into().unwrap_or_default(),
                )),
                127 => u64::from_be_bytes(self.take(8)?.try_into().unwrap_or_default()),
                n => u64::from(n),
            };
            if n > MAX_MESSAGE as u64 || whole.len() + n as usize > MAX_MESSAGE {
                return Err("DevTools: an answer too large to be a picture".into());
            }
            let mask = if masked { Some(self.take(4)?) } else { None };
            let mut p = self.take(n as usize)?;
            if let Some(m) = mask {
                p.iter_mut().enumerate().for_each(|(i, b)| *b ^= m[i % 4]);
            }
            match op {
                0x9 => self.send(0xA, &p)?,
                0xA => {}
                0x8 => return Err("DevTools: the browser closed the connection".into()),
                0x0..=0x2 => {
                    whole.extend_from_slice(&p);
                    if fin {
                        return Ok(whole);
                    }
                }
                _ => return Err("DevTools: a frame of no known kind".into()),
            }
        }
    }
}

/// One page of a browser, open for pictures.
pub struct Page {
    ws: Ws,
    id: u64,
}

impl Page {
    /// The page the window titled `title` shows, in the browser listening on loopback `port`.
    pub fn open(
        port: u16,
        title: &str,
        url: impl FnOnce() -> Option<String>,
        corner: impl FnOnce() -> Option<(i64, i64)>,
    ) -> Result<Page, String> {
        let list = http_get(port, "/json/list")?;
        let paths = pick(&list, title, url)
            .ok_or("the browser has several pages open and none is named in this window's title")?;
        let page = |path: &str| -> Result<Page, String> {
            Ok(Page {
                ws: Ws::open(port, path)?,
                id: 0,
            })
        };
        if let [one] = paths.as_slice() {
            return page(one);
        }
        // the same page open twice, maybe another agent's: the one in this window
        const ALIKE: &str = "the same page is open in another window too, and the browser didn't say which is this one's: read it with web action=read, or go to another address first";
        let (x, y) = corner().ok_or(ALIKE)?;
        let mut here: Vec<(i64, Page)> = Vec::new();
        for path in &paths {
            let mut p = page(path)?;
            let v = p.ask("Browser.getWindowForTarget", json!({}))?;
            let n = |k: &str| v.pointer(k).and_then(Value::as_i64);
            if let (Some(id), Some(l), Some(t)) =
                (n("/windowId"), n("/bounds/left"), n("/bounds/top"))
                && (l - x).abs() <= 2
                && (t - y).abs() <= 2
            {
                here.push((id, p));
            }
        }
        // (two tabs of one window are one agent's: either is the page)
        let one = here.iter().all(|(id, _)| *id == here[0].0);
        here.into_iter()
            .next()
            .filter(|_| one)
            .map(|(_, p)| p)
            .ok_or_else(|| ALIKE.into())
    }

    /// One question to the page's browser and its answer.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        let ask = json!({"id": self.id, "method": method, "params": params});
        self.ws.send(0x1, ask.to_string().as_bytes())?;
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            let mut v: Value = serde_json::from_slice(&self.ws.message()?)
                .map_err(|e| format!("DevTools: {e}"))?;
            if v["id"].as_u64() == Some(self.id) {
                return Ok(v["result"].take());
            }
        }
        Err(format!("the browser did not answer {method}"))
    }

    /// The page as it shows NOW. `exact`: PNG (every pixel as drawn, a screenshot); else JPEG
    /// (a recording's frame: a third of the time and a tenth of the bytes).
    pub fn shot(&mut self, exact: bool) -> Result<Image, String> {
        self.id += 1;
        let params = if exact {
            json!({"format": "png"})
        } else {
            json!({"format": "jpeg", "quality": 90})
        };
        let ask = json!({"id": self.id, "method": "Page.captureScreenshot", "params": params});
        self.ws.send(0x1, ask.to_string().as_bytes())?;
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            let v: Value = serde_json::from_slice(&self.ws.message()?)
                .map_err(|e| format!("DevTools: {e}"))?;
            if v["id"].as_u64() != Some(self.id) {
                continue; // an event, or the answer to a frame given up on
            }
            if let Some(e) = v.get("error") {
                return Err(format!(
                    "the browser would not picture the page: {}",
                    e["message"].as_str().unwrap_or("no reason given")
                ));
            }
            let data = v
                .pointer("/result/data")
                .and_then(Value::as_str)
                .ok_or("DevTools: an answer with no picture")?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| format!("DevTools: {e}"))?;
            return capture::decode(&bytes);
        }
        Err("the browser did not answer (a page that is not shown never draws)".into())
    }
}

/// The page's live picture laid into the window's own picture (its frame and title bar, which
/// are the still) where the page shows: `at`, in the window picture's pixels. With no place
/// known it sits at the bottom, centred (a browser's page fills its window below the bars). A
/// page larger than the window's picture is the whole picture.
pub fn lay(mut window: Image, page: &Image, at: Option<Rect>) -> Image {
    if page.w > window.w || page.h > window.h {
        return page.clone();
    }
    let (x, y, fitted) = match at {
        Some(r) if !r.empty() => {
            // a pixel or two apart (rounding at a display scale): laid in as it is, clipped
            let near = |a: u32, b: i32| (i64::from(a) - i64::from(b)).abs() <= 24;
            if near(page.w, r.w()) && near(page.h, r.h()) {
                (r.l, r.t, None)
            } else {
                (
                    r.l,
                    r.t,
                    capture::resize(page, r.w() as u32, r.h() as u32).ok(),
                )
            }
        }
        _ => {
            let side = (window.w - page.w) as i32 / 2;
            (
                side,
                (window.h - page.h) as i32 - side.min((window.h - page.h) as i32),
                None,
            )
        }
    };
    window.paste(fitted.as_ref().unwrap_or(page), x, y);
    window
}

#[cfg(windows)]
pub use live::{picture, port_of};

#[cfg(windows)]
mod live {
    use super::*;
    use crate::win::Win;
    use std::cell::RefCell;

    /// The DevTools port of the browser whose window `w` is, None when it has none: a Chromium
    /// window whose process was started with a port on a profile folder of its own (a port
    /// named outright, as clippy's browser and an Electron app are, or `=0` and the folder's
    /// file says which).
    ///
    /// The port is this window's only when the process listening on it is the window's own
    /// process or of its tree: another program can name any port in its own command line (or
    /// leave a stale `DevToolsActivePort` file) and answer there with another browser's page.
    pub fn port_of(w: &Win) -> Option<u16> {
        if !crate::win::still_on_hidden(&w.class) {
            return None;
        }
        let cmd = crate::private::command_line(w.pid)?;
        let port = port_named(&cmd).or_else(|| {
            // the folder's file is the port only of a browser told to take one
            if !cmd
                .to_ascii_lowercase()
                .contains("--remote-debugging-port=")
            {
                return None;
            }
            let folder = crate::private::own_profile_folder(&w.process, &cmd)?;
            port_in(Path::new(&folder))
        })?;
        let owner = listener_pid(port)?;
        if owner == w.pid {
            return Some(port);
        }
        let procs: Vec<(u32, u32)> = crate::private::snapshot()
            .iter()
            .map(|p| (p.pid, p.ppid))
            .collect();
        same_tree(owner, w.pid, &procs, &crate::private::created).then_some(port)
    }

    /// A recording asks ten times a second: the page stays open between frames, for as long as
    /// frames keep coming (a window's page can change between two looks further apart).
    const KEEP: Duration = Duration::from_secs(2);

    thread_local! {
        static OPEN: RefCell<Option<(isize, u16, Instant, Page)>> = const { RefCell::new(None) };
    }

    /// The window's corner as the browser counts it (at 100 % scale).
    fn corner(w: &Win) -> Option<(i64, i64)> {
        // SAFETY: a pure query on a window handle.
        let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(w.h()) } as i64;
        let r = crate::win::outer_of(w.h());
        (dpi > 0).then(|| (i64::from(r.l) * 96 / dpi, i64::from(r.t) * 96 / dpi))
    }

    /// The page window `w` shows, as the browser draws it now. None: this window has no
    /// DevTools port (its picture is the window's own). Err: it has one and gave no picture.
    pub fn picture(w: &Win, exact: bool) -> Option<Result<Image, String>> {
        let port = port_of(w)?;
        Some(OPEN.with(|open| {
            let mut open = open.borrow_mut();
            if let Some((h, p, at, page)) = open.as_mut()
                && *h == w.hwnd
                && *p == port
                && at.elapsed() < KEEP
                && let Ok(img) = page.shot(exact)
            {
                *at = Instant::now();
                return Ok(img);
            }
            *open = None;
            let mut page = Page::open(
                port,
                &w.title,
                || crate::web::address_of(w.h()),
                || corner(w),
            )?;
            let img = page.shot(exact)?;
            *open = Some((w.hwnd, port, Instant::now(), page));
            Ok(img)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_port_is_the_one_the_browser_wrote_or_the_one_named_outright() {
        let dir = std::env::temp_dir().join(format!("clippy-cdp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(port_in(&dir), None, "started without a port");
        std::fs::write(
            dir.join("DevToolsActivePort"),
            "52522\n/devtools/browser/0b84c102\n",
        )
        .unwrap();
        assert_eq!(port_in(&dir), Some(52522));
        std::fs::write(dir.join("DevToolsActivePort"), "0\n").unwrap();
        assert_eq!(port_in(&dir), None);
        std::fs::write(dir.join("DevToolsActivePort"), "not a port").unwrap();
        assert_eq!(port_in(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            port_named("app.exe --remote-debugging-port=9222 --x"),
            Some(9222)
        );
        assert_eq!(
            port_named("app.exe --remote-debugging-port=1 --Remote-Debugging-Port=9333"),
            Some(9333)
        );
        assert_eq!(
            port_named("msedge.exe --remote-debugging-port=0"),
            None,
            "0: the folder's file says which"
        );
        assert_eq!(port_named("msedge.exe --app=http://x"), None);
    }

    #[test]
    fn the_page_picked_is_the_one_the_window_shows() {
        let list = json!([
            {"type": "background_page", "id": "B1", "title": "Demo"},
            {"type": "page", "id": "AAA-1", "title": "Demo"},
            {"type": "page", "id": "BBB-2", "title": "Demo page two"},
            {"type": "service_worker", "id": "S1", "title": "Service Worker"},
            {"type": "page", "id": "../../json/close", "title": "Demo page two and more"},
        ])
        .to_string();
        // an app window's title IS its page's; a browser window's begins with it
        assert_eq!(
            pick(&list, "Demo", || None).map(|v| v.join(" ")).as_deref(),
            Some("/devtools/page/AAA-1")
        );
        assert_eq!(
            pick(&list, "Demo page two - Profile 1 - Microsoft Edge", || None)
                .map(|v| v.join(" "))
                .as_deref(),
            Some("/devtools/page/BBB-2")
        );
        // several pages and none in the title: no picture of a wrong page
        assert_eq!(pick(&list, "Something else", || None), None);
        // one page is it only when the window shows it: a browser answering on a port it was
        // never this window's gives a page of its own (a decoy's)
        let one = json!([{"type": "page", "id": "ONLY", "title": "t5"}, {"type": "iframe", "id": "F", "title": "t5"}]).to_string();
        assert_eq!(pick(&one, "t4", || None), None);
        assert_eq!(
            pick(&one, "t5", || None).map(|v| v.join(" ")).as_deref(),
            Some("/devtools/page/ONLY")
        );
        // a page title that is only the start of a word of the window's is not it
        let decoy = json!([{"type": "page", "id": "D", "title": "Bank"}]).to_string();
        assert_eq!(pick(&decoy, "Banking - Microsoft Edge", || None), None);
        assert_eq!(
            pick(&decoy, "Bank - Microsoft Edge", || None)
                .map(|v| v.join(" "))
                .as_deref(),
            Some("/devtools/page/D")
        );
        // two agents at pages of one title: the window's address says which, or none is taken
        let two = r#"[{"id":"A","type":"page","title":"Home","url":"https://a.example/"},{"id":"B","type":"page","title":"Home","url":"https://b.example/"}]"#;
        assert_eq!(pick(two, "Home - Microsoft Edge", || None), None);
        assert_eq!(
            pick(two, "Home - Microsoft Edge", || Some(
                "https://b.example/".into()
            ))
            .map(|v| v.join(" "))
            .as_deref(),
            Some("/devtools/page/B")
        );
        assert_eq!(pick("[]", "x", || None), None);
        assert_eq!(pick("not json", "x", || None), None);
    }

    /// The port is a window's only when its own process tree listens on it.
    #[test]
    fn a_port_is_a_windows_only_when_its_own_process_listens_there() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        assert_eq!(listener_pid(port), Some(std::process::id()));
        drop(l);
        assert_eq!(listener_pid(port), None);
        // 1 <- 10 <- 11 (each born after its parent); 20 is another tree; 30's parent 10 is
        // younger than it (a reused pid)
        let procs = [(1, 0), (10, 1), (11, 10), (20, 1), (30, 10)];
        let born = |pid: u32| match pid {
            1 => 1,
            10 => 10,
            11 => 11,
            20 => 20,
            30 => 5,
            _ => 0,
        };
        assert!(same_tree(11, 11, &procs, &born));
        assert!(same_tree(11, 10, &procs, &born));
        assert!(same_tree(10, 11, &procs, &born));
        assert!(!same_tree(11, 20, &procs, &born));
        assert!(!same_tree(30, 10, &procs, &born));
    }

    /// One WebSocket frame as a SERVER sends it (not masked).
    fn frame(fin: bool, op: u8, p: &[u8]) -> Vec<u8> {
        let mut f = vec![if fin { 0x80 } else { 0 } | op];
        match p.len() {
            n @ 0..=125 => f.push(n as u8),
            n @ 126..=0xFFFF => {
                f.push(126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                f.push(127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        f.extend_from_slice(p);
        f
    }

    /// What a client sent, unmasked: (opcode, payload).
    fn client_frame(s: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut h = [0u8; 2];
        s.read_exact(&mut h).unwrap();
        assert!(h[1] & 0x80 != 0, "a client's frame is masked");
        let n = match h[1] & 0x7F {
            126 => {
                let mut b = [0u8; 2];
                s.read_exact(&mut b).unwrap();
                usize::from(u16::from_be_bytes(b))
            }
            127 => {
                let mut b = [0u8; 8];
                s.read_exact(&mut b).unwrap();
                u64::from_be_bytes(b) as usize
            }
            n => usize::from(n),
        };
        let mut m = [0u8; 4];
        s.read_exact(&mut m).unwrap();
        let mut p = vec![0u8; n];
        s.read_exact(&mut p).unwrap();
        p.iter_mut().enumerate().for_each(|(i, b)| *b ^= m[i % 4]);
        (h[0] & 0x0F, p)
    }

    /// A browser's DevTools port, standing in: its page list, and a socket that pictures the
    /// page in `colours`, one per request - each answer after an event and a ping, in two frames.
    fn browser(colours: Vec<[u8; 3]>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let mut asked = Vec::new();
            // the list
            let (mut s, _) = l.accept().unwrap();
            let (head, _) = read_head(&mut s).unwrap();
            asked.push(head.lines().next().unwrap().to_string());
            let body = json!([{"type": "page", "id": "P-1", "title": "Demo", "webSocketDebuggerUrl": "ws://evil.example/x"}]).to_string();
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length:{}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            drop(s);
            // the socket
            let (mut s, _) = l.accept().unwrap();
            let (head, _) = read_head(&mut s).unwrap();
            asked.push(head.lines().next().unwrap().to_string());
            assert!(!head.to_ascii_lowercase().contains("origin:"), "{head}");
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n")
                .unwrap();
            for colour in colours {
                let (op, p) = client_frame(&mut s);
                assert_eq!(op, 1);
                let ask: Value = serde_json::from_slice(&p).unwrap();
                asked.push(format!(
                    "{} {}",
                    ask["method"].as_str().unwrap(),
                    ask["params"]["format"].as_str().unwrap()
                ));
                let mut img = Image::new(300, 200);
                img.fill(Rect::new(0, 0, 300, 200), colour);
                let fmt = if ask["params"]["format"] == "png" {
                    capture::Format::Png
                } else {
                    capture::Format::Jpeg(90)
                };
                let data = base64::engine::general_purpose::STANDARD
                    .encode(capture::encode(&img, fmt).unwrap());
                let answer = json!({"id": ask["id"], "result": {"data": data}}).to_string();
                let (a, b) = answer.as_bytes().split_at(answer.len() / 2);
                s.write_all(&frame(
                    true,
                    1,
                    br#"{"method":"Page.frameNavigated","params":{}}"#,
                ))
                .unwrap();
                s.write_all(&frame(true, 9, b"hi")).unwrap();
                s.write_all(&frame(false, 1, a)).unwrap();
                s.write_all(&frame(true, 0, b)).unwrap();
                assert_eq!(
                    client_frame(&mut s),
                    (0xA, b"hi".to_vec()),
                    "the ping is answered"
                );
            }
            asked
        });
        (port, t)
    }

    #[test]
    fn a_page_is_pictured_over_the_browsers_own_port_each_time_anew() {
        crate::util::process_setup();
        let (port, served) = browser(vec![[200, 30, 10], [10, 30, 200]]);
        let mut page = Page::open(port, "Demo", || None, || None).unwrap();
        let first = page.shot(true).unwrap();
        assert_eq!((first.w, first.h), (300, 200));
        assert_eq!(&first.px[..3], &[200, 30, 10], "PNG: every pixel as drawn");
        let second = page.shot(false).unwrap();
        assert_eq!((second.w, second.h), (300, 200));
        let p = &second.px[(100 * 300 + 150) * 4..];
        assert!(
            p[0] < 40 && p[2] > 170,
            "the page as it is NOW, not the first picture: {:?}",
            &p[..3]
        );
        let asked = served.join().unwrap();
        assert_eq!(
            asked,
            [
                "GET /json/list HTTP/1.1",
                // the socket is the one on OUR port for the page's id: the address the list
                // names is not followed
                "GET /devtools/page/P-1 HTTP/1.1",
                "Page.captureScreenshot png",
                "Page.captureScreenshot jpeg",
            ]
        );
    }

    #[test]
    fn a_browser_that_is_not_there_or_does_not_answer_is_said_not_waited_on() {
        // a port nothing listens on
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert!(
            Page::open(port, "x", || None, || None)
                .err()
                .unwrap()
                .contains("DevTools port")
        );
        // a browser that refuses the page
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            read_head(&mut s).unwrap();
            let body = json!([{"type": "page", "id": "P", "title": "x"}]).to_string();
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let (mut s, _) = l.accept().unwrap();
            read_head(&mut s).unwrap();
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                .unwrap();
            let (_, p) = client_frame(&mut s);
            let ask: Value = serde_json::from_slice(&p).unwrap();
            let answer =
                json!({"id": ask["id"], "error": {"message": "Unable to capture screenshot"}})
                    .to_string();
            s.write_all(&frame(true, 1, answer.as_bytes())).unwrap();
            let _ = client_frame(&mut s);
            s.write_all(&frame(true, 8, b"")).unwrap();
        });
        let mut page = Page::open(port, "x", || None, || None).unwrap();
        assert!(
            page.shot(false)
                .err()
                .unwrap()
                .contains("Unable to capture screenshot")
        );
        assert!(
            page.shot(false)
                .err()
                .unwrap()
                .contains("closed the connection")
        );
        t.join().unwrap();
    }

    #[test]
    fn the_live_page_is_laid_into_the_windows_own_picture_where_it_shows() {
        crate::util::process_setup();
        let at = |img: &Image, x: u32, y: u32| {
            let i = ((y * img.w + x) * 4) as usize;
            [img.px[i], img.px[i + 1], img.px[i + 2]]
        };
        let (frame_c, page_c) = ([90, 90, 90], [10, 200, 30]);
        let mut window = Image::new(400, 300);
        window.fill(Rect::new(0, 0, 400, 300), frame_c);
        let mut page = Image::new(380, 250);
        page.fill(Rect::new(0, 0, 380, 250), page_c);
        // where the page's child window is: the title bar and the frame stay the window's own
        let out = lay(window.clone(), &page, Some(Rect::new(10, 40, 390, 290)));
        assert_eq!(
            (out.w, out.h),
            (400, 300),
            "the window's size and coordinates are kept"
        );
        assert_eq!(at(&out, 200, 20), frame_c, "the title bar");
        assert_eq!(at(&out, 5, 150), frame_c, "the frame");
        assert_eq!(at(&out, 10, 40), page_c);
        assert_eq!(at(&out, 389, 289), page_c);
        assert_eq!(at(&out, 200, 295), frame_c);
        // a display scale apart (the page's picture at 2x): fitted to its place
        let mut big = Image::new(760, 500);
        big.fill(Rect::new(0, 0, 760, 500), page_c);
        let mut small_window = Image::new(800, 600);
        small_window.fill(Rect::new(0, 0, 800, 600), frame_c);
        let out = lay(small_window, &big, Some(Rect::new(10, 40, 390, 290)));
        assert_eq!(at(&out, 200, 150), page_c);
        assert_eq!(
            at(&out, 500, 400),
            frame_c,
            "fitted to its place, not spilled past it"
        );
        // no place known: below the bars, centred
        let out = lay(window.clone(), &page, None);
        assert_eq!(at(&out, 200, 20), frame_c);
        assert_eq!(at(&out, 10, 45), page_c);
        assert_eq!(at(&out, 389, 150), page_c);
        // a page larger than the window's picture is the picture
        let out = lay(Image::new(100, 100), &page, None);
        assert_eq!((out.w, out.h), (380, 250));
    }
}
