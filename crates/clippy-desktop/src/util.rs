//! Small shared pieces: rectangles in screen pixels, argument readers, text trimming, and the
//! process setup (per-monitor DPI aware as a PROCESS, so every coordinate in and out is a
//! physical pixel on any monitor at any scale; COM in the multithreaded apartment, which UI
//! Automation needs for a client that doesn't pump messages).

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }
    pub fn xywh(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect::new(x, y, x.saturating_add(w), y.saturating_add(h))
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        Rect::new(
            self.l.max(o.l),
            self.t.max(o.t),
            self.r.min(o.r),
            self.b.min(o.b),
        )
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn center(&self) -> (i32, i32) {
        (self.l + self.w() / 2, self.t + self.h() / 2)
    }
    /// `[x, y, w, h]`, the form every answer uses.
    pub fn json(&self) -> Value {
        json!([self.l, self.t, self.w(), self.h()])
    }
    pub fn short(&self) -> String {
        format!("{},{} {}x{}", self.l, self.t, self.w(), self.h())
    }
    /// This rectangle with `cut` taken out: up to four pieces.
    pub fn minus(&self, cut: &Rect) -> Vec<Rect> {
        let i = self.intersect(cut);
        if i.empty() {
            return vec![*self];
        }
        let mut out = Vec::with_capacity(4);
        if i.t > self.t {
            out.push(Rect::new(self.l, self.t, self.r, i.t));
        }
        if i.b < self.b {
            out.push(Rect::new(self.l, i.b, self.r, self.b));
        }
        if i.l > self.l {
            out.push(Rect::new(self.l, i.t, i.l, i.b));
        }
        if i.r < self.r {
            out.push(Rect::new(i.r, i.t, self.r, i.b));
        }
        out
    }
}

/// Rectangles `rs` with every rectangle of `cuts` taken out.
pub fn minus_all(rs: Vec<Rect>, cuts: &[Rect]) -> Vec<Rect> {
    let mut cur = rs;
    for c in cuts {
        cur = cur.iter().flat_map(|r| r.minus(c)).collect();
        if cur.is_empty() {
            break;
        }
    }
    cur
}

pub fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn arg_i64(a: &Value, k: &str) -> Option<i64> {
    match a.get(k)? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn arg_f64(a: &Value, k: &str) -> Option<f64> {
    match a.get(k)? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn arg_bool(a: &Value, k: &str) -> Option<bool> {
    match a.get(k)? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" | "on" => Some(true),
            "false" | "no" | "0" | "off" => Some(false),
            _ => None,
        },
        Value::Number(n) => Some(n.as_i64() != Some(0)),
        _ => None,
    }
}

/// `[x, y, w, h]` (array, or "x,y,w,h") into a rectangle.
pub fn arg_rect(a: &Value, k: &str) -> Option<Rect> {
    let nums: Vec<i64> = match a.get(k)? {
        Value::Array(v) => v
            .iter()
            .filter_map(|x| x.as_f64().map(|f| f.round() as i64))
            .collect(),
        Value::String(s) => s
            .split([',', ' ', 'x'])
            .filter_map(|p| p.trim().parse().ok())
            .collect(),
        Value::Object(o) => ["x", "y", "w", "h"]
            .iter()
            .filter_map(|k| o.get(*k).and_then(Value::as_f64).map(|f| f.round() as i64))
            .collect(),
        _ => return None,
    };
    if nums.len() != 4 || nums[2] <= 0 || nums[3] <= 0 {
        return None;
    }
    let c = |v: i64| v.clamp(-100_000, 100_000) as i32;
    Some(Rect::xywh(c(nums[0]), c(nums[1]), c(nums[2]), c(nums[3])))
}

/// At most `n` characters, one line, with an ellipsis when cut.
pub fn clip(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.trim();
    if one.chars().count() <= n {
        return one.to_string();
    }
    let mut t: String = one.chars().take(n.saturating_sub(1)).collect();
    t.push('…');
    t
}

/// A string as a quoted token for the text answers (quotes inside escaped).
pub fn q(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn hwnd_hex(h: isize) -> String {
    format!("0x{:X}", h as usize)
}

/// Words that tend to follow a secret on a command line, in either `--flag value` or
/// `flag=value` form.
const SECRET_WORDS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "apikey",
    "api-key",
    "api_key",
    "auth",
    "cookie",
    "credential",
    "bearer",
    "key",
];

fn secretish(word: &str) -> bool {
    let w = word.trim_start_matches(['-', '/']).to_ascii_lowercase();
    SECRET_WORDS.iter().any(|s| {
        w == *s
            || w.ends_with(&format!("-{s}"))
            || w.ends_with(&format!("_{s}"))
            || w.contains("token")
            || w.contains("password")
            || w.contains("secret")
    })
}

/// A URL's user part masked: `https://user:token@host` keeps the user, `https://token@host`
/// (a token given as the user) loses all of it. None when `word` holds no such URL.
fn redact_url_user(word: &str) -> Option<String> {
    let at_scheme = word.find("://")?;
    let rest = &word[at_scheme + 3..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let at = auth.rfind('@')?;
    let user = &auth[..at];
    if user.is_empty() {
        return None;
    }
    let shown = match user.split_once(':') {
        Some((name, _)) => format!("{name}:[hidden]"),
        None => "[hidden]".to_string(),
    };
    Some(format!("{}{shown}{}", &word[..at_scheme + 3], &rest[at..]))
}

/// Header names whose value is a secret (`-H "Authorization: Bearer x"`).
fn secret_header(word: &str) -> bool {
    let w = word
        .trim_start_matches(['"', '\''])
        .trim_end_matches(':')
        .to_ascii_lowercase();
    word.trim_start_matches(['"', '\'']).ends_with(':')
        && (matches!(
            w.as_str(),
            "authorization" | "proxy-authorization" | "cookie" | "set-cookie"
        ) || secretish(&w))
}

/// A command line with what looks like a secret masked: the value after a `--token`-like
/// flag (a quoted value with spaces whole), `x=y` where x is such a word, a URL's password,
/// a secret header's value, `mysql -p<password>`, `/p:<password>`, and long unbroken
/// hex/base64 runs.
pub fn redact_cmdline(cmd: &str) -> String {
    /// What the words after the current one are.
    enum State {
        Plain,
        /// The next word is a secret.
        MaskNext,
        /// Inside a quoted secret: the quote that ends it.
        Quoted(char),
        /// A secret header's value: the quote that ends it, or None (unquoted: its next word,
        /// after an auth scheme word).
        Header(Option<char>),
        /// After `-u` / `--user`: a `user:password` word loses its password.
        UserNext,
    }
    let scheme = |w: &str| {
        matches!(
            w.trim_matches(['"', '\'']).to_ascii_lowercase().as_str(),
            "bearer" | "basic" | "token" | "digest" | "negotiate"
        )
    };
    // a word that opens a quoted value: its quote, when the same word doesn't close it
    let opens = |v: &str| {
        v.chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
            .filter(|q| v.len() == 1 || !v[1..].ends_with(*q))
    };
    // the words and what separates each from the next (any whitespace: a tab too), so the line
    // comes back spaced as it was
    let mut parts: Vec<&str> = Vec::new();
    let mut seps: Vec<&str> = Vec::new();
    let mut from = 0;
    for (i, c) in cmd.char_indices() {
        if c.is_whitespace() {
            parts.push(&cmd[from..i]);
            seps.push(&cmd[i..i + c.len_utf8()]);
            from = i + c.len_utf8();
        }
    }
    parts.push(&cmd[from..]);
    seps.push("");
    let base = |p: &str| {
        let b = p
            .trim_matches(['"', '\''])
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        b.strip_suffix(".exe").map(str::to_string).unwrap_or(b)
    };
    // programs whose `-p` takes the password joined to it (`-pSecret`)
    let joined_p = parts.iter().any(|p| {
        let b = base(p);
        [
            "mysql", "mariadb", "7z", "rar", "unrar", "winrar", "sshpass",
        ]
        .iter()
        .any(|m| b.starts_with(m))
    });
    // `net use \\server\share <password>`: the word after the share
    let mut net_pass: Option<usize> = None;
    let words: Vec<(usize, &str)> = parts
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, p)| !p.is_empty())
        .collect();
    for (k, (_, p)) in words.iter().enumerate() {
        if matches!(base(p).as_str(), "net" | "net1")
            && words
                .get(k + 1)
                .is_some_and(|(_, u)| u.eq_ignore_ascii_case("use"))
            && let Some(share) = words[k + 2..]
                .iter()
                .position(|(_, w)| w.trim_matches('"').starts_with("\\\\"))
            && let Some((i, _)) = words[k + 2 + share + 1..]
                .iter()
                .find(|(_, w)| !w.starts_with('/'))
        {
            net_pass = Some(*i);
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut out_seps: Vec<&str> = Vec::with_capacity(parts.len());
    let mut state = State::Plain;
    for (idx, p) in parts.iter().copied().enumerate() {
        let before = out.len();
        'word: {
            if net_pass == Some(idx) {
                out.push("[hidden]".to_string());
                break 'word;
            }
            match state {
                State::Quoted(q) => {
                    // the words of the quoted secret go; its closing quote stays
                    if p.ends_with(q) {
                        state = State::Plain;
                        if let Some(last) = out.last_mut() {
                            last.push(q);
                        }
                    }
                    break 'word;
                }
                State::Header(q) => {
                    if scheme(p) {
                        out.push(p.to_string());
                        break 'word;
                    }
                    if p.is_empty() {
                        out.push(String::new());
                        break 'word;
                    }
                    match q {
                        Some(q) if p.ends_with(q) => {
                            out.push(format!("[hidden]{q}"));
                            state = State::Plain;
                        }
                        Some(q) => {
                            out.push(format!("[hidden]{q}"));
                            state = State::Quoted(q);
                            // the [hidden] stands for the rest: the quote is put back at its end
                            if let Some(last) = out.last_mut() {
                                last.pop();
                            }
                        }
                        None => {
                            out.push("[hidden]".to_string());
                            state = State::Plain;
                        }
                    }
                    break 'word;
                }
                State::MaskNext if !p.is_empty() => {
                    match opens(p) {
                        Some(q) => {
                            out.push(format!("{q}[hidden]"));
                            state = State::Quoted(q);
                        }
                        None => {
                            let q = p.chars().next().filter(|c| matches!(c, '"' | '\''));
                            out.push(match q {
                                Some(q) => format!("{q}[hidden]{q}"),
                                None => "[hidden]".to_string(),
                            });
                            state = State::Plain;
                        }
                    }
                    break 'word;
                }
                State::UserNext if !p.is_empty() => {
                    state = State::Plain;
                    if let Some((user, _)) = p.split_once(':') {
                        let q = user.chars().next().filter(|c| matches!(c, '"' | '\''));
                        out.push(match q {
                            Some(q) => format!("{user}:[hidden]{q}"),
                            None => format!("{user}:[hidden]"),
                        });
                        if let Some(q) = opens(p) {
                            // `"user:two words"`: the rest of the quoted run goes too
                            if let Some(last) = out.last_mut() {
                                last.pop();
                            }
                            state = State::Quoted(q);
                        }
                        break 'word;
                    }
                }
                _ => {}
            }
            if let Some(r) = redact_url_user(p) {
                out.push(r);
                break 'word;
            }
            if secret_header(p) {
                out.push(p.to_string());
                state = State::Header(p.chars().next().filter(|c| matches!(c, '"' | '\'')));
                break 'word;
            }
            let low = p.to_ascii_lowercase();
            // `http.extraheader="AUTHORIZATION: basic x"`: everything after `authorization:`
            if let Some(at) = low.find("authorization:") {
                let end = at + "authorization:".len();
                let (head, tail) = (&p[..end], &p[end..]);
                // the quote the header's value is inside, when this word opened it
                let q = ['"', '\'']
                    .into_iter()
                    .find(|q| head.matches(*q).count() % 2 == 1);
                if tail.is_empty() || q.is_some_and(|q| tail == q.to_string()) || scheme(tail) {
                    out.push(p.to_string());
                    state = State::Header(q);
                    if q.is_some_and(|q| tail.ends_with(q) && !scheme(tail)) {
                        state = State::Plain;
                    }
                } else {
                    match q {
                        Some(q) if tail.ends_with(q) => out.push(format!("{head}[hidden]{q}")),
                        Some(q) => {
                            out.push(format!("{head}[hidden]"));
                            state = State::Quoted(q);
                        }
                        None => out.push(format!("{head}[hidden]")),
                    }
                }
                break 'word;
            }
            // `--user=alice:pw`: the password after the user's name
            if let Some((k, v)) = p.split_once('=')
                && matches!(
                    k.to_ascii_lowercase().as_str(),
                    "--user" | "-u" | "--proxy-user"
                )
                && let Some((user, _)) = v.split_once(':')
            {
                out.push(format!("{k}={user}:[hidden]"));
                break 'word;
            }
            if let Some((k, v)) = p.split_once('=')
                && secretish(k)
            {
                match opens(v) {
                    Some(q) => {
                        out.push(format!("{k}={q}[hidden]"));
                        state = State::Quoted(q);
                    }
                    None => out.push(format!("{k}=[hidden]")),
                }
                break 'word;
            }
            // `/p:Secret`, `/pass:x`, `/password:x`; `/p:Name=Value` (msbuild) by the name
            if let Some((k, v)) = low.split_once(':')
                && matches!(k, "/p" | "/pass" | "/password" | "/pwd" | "-p" | "--p")
                && !v.is_empty()
            {
                let keep = match v.split_once('=') {
                    Some((name, _)) => !secretish(name),
                    None => false,
                };
                if keep {
                    out.push(p.to_string());
                } else {
                    out.push(format!("{}:[hidden]", &p[..k.len()]));
                }
                break 'word;
            }
            // `-pSecret` for the programs whose `-p` is the password, joined to the switch
            if joined_p && p.starts_with("-p") && p.len() > 2 && !p.starts_with("--") {
                out.push("-p[hidden]".to_string());
                break 'word;
            }
            // `-p x` / `/p x` / `/rp x` (psexec, sshpass, docker login, schtasks, net user...): the
            // password in the word after it, for any program
            if p == "-p" || matches!(low.as_str(), "/p" | "/rp" | "/pass" | "/pwd") {
                state = State::MaskNext;
                out.push(p.to_string());
                break 'word;
            }
            if (p.starts_with('-') || p.starts_with('/')) && secretish(p) {
                state = State::MaskNext;
                out.push(p.to_string());
                break 'word;
            }
            // curl's `-u user:password`, and `-ualice:pw` joined
            if matches!(p, "-u" | "--user") {
                state = State::UserNext;
                out.push(p.to_string());
                break 'word;
            }
            if let Some(rest) = p.strip_prefix("-u")
                && !rest.starts_with('-')
                && let Some((user, _)) = rest.split_once(':')
            {
                out.push(format!("-u{user}:[hidden]"));
                break 'word;
            }
            let bare = p.trim_matches(['"', '\'']);
            if bare.len() >= 32
                && bare
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c))
                && !bare.contains("\\")
            {
                let digits = bare.chars().filter(char::is_ascii_digit).count();
                if digits >= 4 {
                    out.push("[hidden]".to_string());
                    break 'word;
                }
            }
            out.push(p.to_string());
        }
        // a word that went (inside a quoted secret) takes its separator with it
        if out.len() > before {
            out_seps.push(seps[idx]);
        } else if let Some(last) = out_seps.last_mut() {
            *last = seps[idx];
        }
    }
    let mut line = String::with_capacity(cmd.len());
    for (w, s) in out.iter().zip(out_seps.iter()) {
        line.push_str(w);
        line.push_str(s);
    }
    line
}

#[cfg(windows)]
pub fn process_setup() {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    // SAFETY: plain process-wide setup calls made once, before any window or COM object exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minus_leaves_the_frame_around_a_hole() {
        let r = Rect::new(0, 0, 100, 100);
        let parts = r.minus(&Rect::new(25, 25, 75, 75));
        let area: i32 = parts.iter().map(|p| p.w() * p.h()).sum();
        assert_eq!(area, 100 * 100 - 50 * 50);
        assert_eq!(r.minus(&Rect::new(200, 200, 300, 300)), vec![r]);
        assert!(r.minus(&Rect::new(-1, -1, 101, 101)).is_empty());
    }

    #[test]
    fn minus_all_takes_every_cut() {
        let left = minus_all(
            vec![Rect::new(0, 0, 10, 10)],
            &[Rect::new(0, 0, 5, 10), Rect::new(5, 0, 10, 5)],
        );
        assert_eq!(left, vec![Rect::new(5, 5, 10, 10)]);
    }

    #[test]
    fn rect_arguments_in_every_form() {
        let a = serde_json::json!({"a": [1, 2, 3, 4], "b": "1,2,3,4", "c": {"x":1,"y":2,"w":3,"h":4}, "d": [1, 2, 0, 4]});
        for k in ["a", "b", "c"] {
            assert_eq!(arg_rect(&a, k), Some(Rect::xywh(1, 2, 3, 4)), "{k}");
        }
        assert_eq!(arg_rect(&a, "d"), None);
    }

    #[test]
    fn clip_cuts_and_flattens() {
        assert_eq!(clip("a\nb", 10), "a b");
        assert_eq!(clip("abcdefghij", 5), "abcd…");
    }

    #[test]
    fn redaction_masks_flag_values_and_tokens() {
        let r = redact_cmdline(
            "app.exe --token abc123 --name x key=hunter2 --api-key=zz 0123456789abcdef0123456789abcdef9 C:\\Program Files\\x",
        );
        assert!(!r.contains("abc123"), "{r}");
        assert!(!r.contains("hunter2"), "{r}");
        assert!(!r.contains("zz"), "{r}");
        assert!(!r.contains("0123456789abcdef0123456789abcdef9"), "{r}");
        assert!(r.contains("--name x"), "{r}");
        assert!(r.contains("Program"), "{r}");
    }

    /// What passed as built: a URL's password, a header's token, mysql's joined password,
    /// `/p:`, and a quoted value with a space in it (only its first word went).
    #[test]
    fn redaction_masks_url_passwords_headers_joined_and_quoted_values() {
        let cases = [
            (
                "git clone https://user:ghp_tok3n@github.com/x/y.git",
                "ghp_tok3n",
                "https://user:[hidden]@github.com/x/y.git",
            ),
            (
                "git push https://ghp_s3cr3ttokenvalue@github.com/x/y",
                "ghp_s3cr3ttokenvalue",
                "https://[hidden]@github.com/x/y",
            ),
            (
                r#"curl -H "Authorization: Bearer abc123def" https://api.example.com"#,
                "abc123def",
                r#"-H "Authorization: Bearer [hidden]" https://api.example.com"#,
            ),
            (
                r#"curl -H "Cookie: session=s3cr3t; other=two" -s"#,
                "s3cr3t",
                r#""Cookie: [hidden]" -s"#,
            ),
            ("mysql -u root -pS3cret mydb", "S3cret", "-p[hidden] mydb"),
            ("tool.exe /p:Secret /q", "Secret", "/p:[hidden] /q"),
            (
                r#"app.exe --password "two words" --name x"#,
                "words",
                r#"--password "[hidden]" --name x"#,
            ),
            (
                r#"app.exe password="two words here" next"#,
                "here",
                r#"password="[hidden]" next"#,
            ),
            (
                "curl -u alice:wonderland https://x",
                "wonderland",
                "-u alice:[hidden] https://x",
            ),
        ];
        for (cmd, secret, shown) in cases {
            let r = redact_cmdline(cmd);
            assert!(!r.contains(secret), "{cmd} -> {r}");
            assert!(r.contains(shown), "{cmd} -> {r}");
        }
        // what is no secret stays
        for keep in [
            "msbuild /p:Configuration=Release x.sln",
            "curl -u alice https://x",
            "net use Z: \\\\srv\\share",
            "git -c core.autocrlf=false status",
            "tool.exe\t--name\tx",
            "python -u script.py",
            "git clone https://github.com/x/y.git",
            r#"curl -H "Content-Type: application/json" https://x"#,
            "mysqlsh --uri root@localhost",
            "notepad C:\\notes.txt",
        ] {
            assert_eq!(redact_cmdline(keep), keep);
        }
    }

    /// What passed the review: passwords after `-p` / `/rp` / `-pX` in other programs, `-u` and
    /// `--user=` with a password, `net use`'s password, a git extra header, a tab before a value.
    #[test]
    fn redaction_masks_the_other_programs_passwords() {
        let cases = [
            (
                "7z x -pS3cretPass archive.7z",
                "S3cretPass",
                "-p[hidden] archive.7z",
            ),
            (
                "psexec \\\\host -u admin -p S3cretPass cmd",
                "S3cretPass",
                "-p [hidden] cmd",
            ),
            (
                "sshpass -p S3cretPass ssh host",
                "S3cretPass",
                "-p [hidden] ssh",
            ),
            (
                "docker login -u bob -p S3cretPass",
                "S3cretPass",
                "-p [hidden]",
            ),
            (
                "curl -ualice:S3cretPass https://x",
                "S3cretPass",
                "-ualice:[hidden] https://x",
            ),
            (
                "curl --user=alice:S3cretPass https://x",
                "S3cretPass",
                "--user=alice:[hidden]",
            ),
            (
                "net use \\\\srv\\share S3cretPass /user:bob",
                "S3cretPass",
                "\\\\srv\\share [hidden] /user:bob",
            ),
            (
                "net use Z: \\\\srv\\share S3cretPass",
                "S3cretPass",
                "Z: \\\\srv\\share [hidden]",
            ),
            (
                "schtasks /create /tn x /ru bob /rp S3cretPass",
                "S3cretPass",
                "/rp [hidden]",
            ),
            (
                "git -c http.extraheader=\"AUTHORIZATION: basic dXNlcjpwYXNz\" clone x",
                "dXNlcjpwYXNz",
                "http.extraheader=\"AUTHORIZATION: basic [hidden]\" clone x",
            ),
            (
                "git -c http.extraheader=\"Authorization:dXNlcjpwYXNz\" fetch",
                "dXNlcjpwYXNz",
                "\"Authorization:[hidden]\" fetch",
            ),
            (
                "app.exe --password\tS3cretPass --name x",
                "S3cretPass",
                "--password\t[hidden] --name x",
            ),
        ];
        for (cmd, secret, shown) in cases {
            let r = redact_cmdline(cmd);
            assert!(!r.contains(secret), "{cmd} -> {r}");
            assert!(r.contains(shown), "{cmd} -> {r}");
        }
    }
}
