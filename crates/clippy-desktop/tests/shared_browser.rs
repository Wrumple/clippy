//! Clippy's browser, shared by several agents: the real program, a process per call, each call as
//! the agent `CLIPPY_AGENT` names. The browser is Edge on profiles and a hidden desktop of the
//! test run's own; the owner's screen is a stand-in desktop. Nothing shows, nothing leaves the PC.
#![cfg(all(windows, debug_assertions))]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

struct Run {
    dir: PathBuf,
    web: String,
    owner: String,
}

impl Run {
    fn new(name: &str) -> Run {
        let id = format!("{name}{}", std::process::id());
        let dir = std::env::temp_dir().join(format!("clippy-shared-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        Run {
            dir,
            web: format!("clippy-shared-web-{id}"),
            owner: format!("clippy-shared-owner-{id}"),
        }
    }

    /// `clippy <args>` as `agent`: what it printed.
    fn call(&self, agent: &str, args: &[&str]) -> String {
        let out = Command::new(env!("CARGO_BIN_EXE_clippy"))
            .args(args)
            .env("LOCALAPPDATA", &self.dir)
            .env("CLIPPY_AGENT", agent)
            .env("CLIPPY_DEBUG_WEB_DESK", &self.web)
            .env("CLIPPY_DEBUG_OWNER_DESK", &self.owner)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    fn open(&self, agent: &str, url: &str) -> String {
        let url = format!("url={url}");
        self.call(agent, &["web", "action=open", &url, "browser=edge"])
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        for a in ["ann", "ben", "cyd"] {
            self.call(a, &["web", "action=close"]);
        }
        self.call("ann", &["web", "action=close", "everywhere=true"]);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The ref after the first `needle`.
fn ref_on(text: &str, needle: &str) -> String {
    let at = text
        .find(needle)
        .unwrap_or_else(|| panic!("no {needle:?} in:\n{text}"));
    let rest = &text[at..];
    let at = rest.find("](e").expect("a ref") + 2;
    rest[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect()
}

const EDITOR: &str = "<!doctype html><title>Editor</title><h1>Editor</h1><div contenteditable=true role=textbox aria-label=Post style='width:400px;min-height:60px'></div><textarea aria-label=Note></textarea>";

/// A form as a page's script makes one: a plain list, and two boxes that are made anew (empty)
/// while the first letters come in, as a form still being put together does.
const FORM: &str = "<!doctype html><title>Form</title><h1>Form</h1><label>Kind <select><option>Blog<option>Book<option>Company page<option>Other</select></label><textarea aria-label=Description></textarea><div contenteditable=true role=textbox aria-label=Story style='width:400px;min-height:60px'></div><script>for(const [e,k] of [[document.querySelector('textarea'),'value'],[document.querySelector('div'),'textContent']]){let n=0;e.addEventListener('input',()=>{if(++n==20)e[k]=''})}</script>";

/// A page whose menus are there at once and whose main part comes 2.5 s later.
const LATE: &str = "<!doctype html><title>Late</title><nav></nav><main><h1>Education</h1></main><script>document.querySelector('nav').innerHTML=Array.from({length:60},(_,i)=>`<a href=#${i}>menu ${i}</a> `).join('');setTimeout(()=>{document.querySelector('main').innerHTML+=Array.from({length:12},(_,i)=>`<p>School number ${i}</p>`).join('')},2500)</script>";

/// `/page` is an editor; `/home` is for a visitor with the sign-in's cookie, any other goes to
/// `/login`, whose form sends itself after 6 s, as if the owner had.
fn site() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            std::thread::spawn(move || answer(s));
        }
    });
    port
}

fn answer(mut s: std::net::TcpStream) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    let (mut b, mut buf) = (Vec::new(), [0u8; 4096]);
    while !b.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) {
            Ok(n) if n > 0 => b.extend_from_slice(&buf[..n]),
            _ => return,
        }
    }
    let q = String::from_utf8_lossy(&b).to_string();
    let went = |to: &str, more: &str| {
        format!(
            "HTTP/1.1 302 Found\r\nLocation: {to}\r\n{more}Content-Length: 0\r\nConnection: close\r\n\r\n"
        )
    };
    let page = |body: &str| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let path = q.split(' ').nth(1).unwrap_or("");
    let out = if path.starts_with("/page") {
        page(EDITOR)
    } else if path.starts_with("/form") {
        page(FORM)
    } else if path.starts_with("/late") {
        page(LATE)
    } else if path.starts_with("/in") {
        went("/home", "Set-Cookie: in=1; Max-Age=86400; Path=/\r\n")
    } else if path.starts_with("/home") && q.contains("in=1") {
        page("<title>Feed</title><h1>Your feed</h1><button>Start a post</button>")
    } else if path.starts_with("/home") {
        went("/login", "")
    } else if path.starts_with("/login") {
        page(
            "<title>Sign in</title><h1>Sign in</h1><form action=/in><input aria-label=Email><input type=password aria-label=Password><button>Sign in</button></form><script>setTimeout(()=>document.forms[0].submit(),6000)</script>",
        )
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
    };
    let _ = s.write_all(out.as_bytes());
}

fn edge() -> bool {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|p| {
            Path::new(&p)
                .join(r"Microsoft\Edge\Application\msedge.exe")
                .is_file()
        })
}

#[test]
fn agents_work_in_one_browser_at_once_and_a_sign_in_stops_nobody() {
    if !edge() {
        eprintln!("skipped: no Edge here");
        return;
    }
    let run = Run::new("many");
    // the stand-in for the owner's screen, held for the whole test
    let _screen = clippy_desktop::desktop::Desk::create(&run.owner).unwrap();
    let at = format!("http://127.0.0.1:{}", site());
    let page = format!("{at}/page");
    let both = |f: &(dyn Fn(&str) -> String + Sync)| {
        std::thread::scope(|s| {
            let a = s.spawn(|| f("ann"));
            let b = s.spawn(|| f("ben"));
            (a.join().unwrap(), b.join().unwrap())
        })
    };

    // two agents open the browser at the same moment: a page each
    let (a, b) = both(&|who| run.open(who, &page));
    assert!(a.contains("# Editor") && b.contains("# Editor"), "{a}\n{b}");
    // and type at the same moment, by both ways of typing: nothing lands in the other's page
    let on = |who: &str, name: &str| {
        let page = if who == "ann" { &a } else { &b };
        format!("ref={}", ref_on(page, name))
    };
    let text = |who: &str| format!("{who} writes this. ").repeat(25).trim().to_string();
    let (x, y) = both(&|who| {
        let v = format!("value={}", text(who));
        let filled = run.call(who, &["web", "action=fill", &on(who, "Post"), &v]);
        let typed = run.call(
            who,
            &[
                "act",
                &on(who, "Note"),
                "action=type",
                &format!("text={}", text(who)),
            ],
        );
        format!("{filled}{typed}")
    });
    assert!(x.contains("typed") && y.contains("typed"), "{x}\n{y}");
    for who in ["ann", "ben"] {
        for r in [on(who, "Post"), on(who, "Note")] {
            let got = run.call(who, &["act", &r, "action=read"]);
            assert_eq!(
                got.split_whitespace().collect::<Vec<_>>().join(" "),
                text(who),
                "{who} {r}"
            );
        }
    }

    // each sees its own page only
    let list = run.call("ben", &["overview"]);
    assert_eq!(list.matches("\"Editor").count(), 1, "{list}");
    let h: String = list[list.find("Your pages").unwrap()..]
        .split_whitespace()
        .find(|w| w.starts_with("0x"))
        .unwrap()
        .into();
    let window = format!("window={h}");
    for call in [
        vec!["ui_tree", &window],
        vec!["screenshot", &window],
        vec!["window", &window, "action=close"],
        vec!["input", &window, "action=type", "text=x"],
        vec!["web", "action=read", &window],
    ] {
        let t = run.call("ann", &call);
        assert!(t.contains("another agent's page"), "{call:?}: {t}");
    }
    let t = run.call("ben", &["ui_tree", &window]);
    assert!(t.contains("Editor"), "{t}");
    // one can't end it under the other
    let t = run.call("ann", &["web", "action=close", "everywhere=true"]);
    assert!(t.contains("1 other agent(s) have pages open"), "{t}");

    // the owner signs in for one agent: the other works on meanwhile
    let home = format!("{at}/home");
    let url = format!("url={home}");
    let t = run.open("ben", &home);
    assert!(t.contains("web action=owner"), "{t}");
    let t = run.call("ben", &["web", "action=owner", &url]);
    assert!(t.contains("teal frame"), "{t}");
    let t = run.call(
        "ann",
        &["web", "action=fill", &on("ann", "Post"), "value=still here"],
    );
    assert!(t.contains("typed 10 characters"), "{t}");
    let t = run.call("ben", &["web", "action=signed_in", "wait_ms=60000"]);
    assert!(t.starts_with("signed in"), "{t}");
    // and then both are signed in, at once
    let (a, b) = both(&|who| run.open(who, &home));
    assert!(
        a.contains("Your feed") && b.contains("Your feed"),
        "{a}\n{b}"
    );

    // one goes, the other's page stays; the browser ends with the last
    let t = run.call("ben", &["web", "action=close"]);
    assert!(t.contains("1 other agent(s) work on"), "{t}");
    let t = run.call("ann", &["web", "action=read"]);
    assert!(t.contains("Your feed"), "{t}");
    let t = run.call("ann", &["web", "action=close"]);
    assert!(t.contains("closed clippy's browser"), "{t}");
}

/// What a real site's forms did to an agent: a list that kept its choice, a box that lost the
/// letters typed into it, a page read before it was there.
#[test]
fn a_form_holds_what_it_was_given_and_a_late_page_is_waited_for() {
    if !edge() {
        return;
    }
    let run = Run::new("form");
    let at = format!("http://127.0.0.1:{}", site());
    let t = run.open("ann", &format!("{at}/late"));
    assert!(t.contains("School number 11"), "{t}");
    let t = run.open("ann", &format!("{at}/form"));
    let fill = |name: &str, value: &str| {
        let r = format!("ref={}", ref_on(&t, name));
        let said = run.call(
            "ann",
            &["web", "action=fill", &r, &format!("value={value}")],
        );
        (said, run.call("ann", &["act", &r, "action=read"]))
    };
    let (said, holds) = fill("Kind", "Company page");
    assert!(holds.contains("Company page"), "{said}\n{holds}");
    let (said, _) = fill("Kind", "Newspaper");
    assert!(said.contains("no choice"), "{said}");
    let text = "Built a robot that sorts parts by colour and reports what it saw. ".repeat(3);
    for name in ["Description", "Story"] {
        let (said, holds) = fill(name, text.trim());
        assert_eq!(holds.trim(), text.trim(), "{name}: {said}");
    }
}

/// An agent whose session ends, or is killed, leaves no page behind.
#[test]
fn a_gone_agents_page_goes() {
    if !edge() {
        return;
    }
    let run = Run::new("gone");
    let page = format!("http://127.0.0.1:{}/page", site());
    for kill in [false, true] {
        let mut p = Command::new(env!("CARGO_BIN_EXE_clippy"))
            .arg("serve")
            .env("LOCALAPPDATA", &run.dir)
            .env("CLIPPY_AGENT", "mcp")
            .env("CLIPPY_DEBUG_WEB_DESK", &run.web)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let ask = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"web\",\"arguments\":{{\"action\":\"open\",\"url\":\"{page}\",\"browser\":\"edge\"}}}}}}\n"
        );
        p.stdin.as_mut().unwrap().write_all(ask.as_bytes()).unwrap();
        let mut line = String::new();
        let mut out = std::io::BufReader::new(p.stdout.take().unwrap());
        std::io::BufRead::read_line(&mut out, &mut line).unwrap();
        assert!(line.contains("Editor"), "{line}");
        if kill {
            p.kill().unwrap();
        } else {
            drop(p.stdin.take());
        }
        p.wait().unwrap();
        // (killed: the helper sees it at its next look)
        let t0 = Instant::now();
        loop {
            let t = run.call("ann", &["web", "action=close"]);
            if t.contains("isn't open") {
                break;
            }
            assert!(t0.elapsed() < Duration::from_secs(30), "kill {kill}: {t}");
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
