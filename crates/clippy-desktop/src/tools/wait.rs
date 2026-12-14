//! `wait_for`. What it waits on is found once, before the wait: a wait that can never end
//! (no such window, no screen to read) fails at once instead of at its timeout.

use super::look::{resolve, screen_image, window_arg, window_pic};
use super::*;
use crate::private;
use crate::uia;
use crate::win;
use std::time::Duration;
use windows::Win32::Foundation::HWND;

/// The property `wait_for ref= prop=` watches, as the element shows it now.
fn prop_now(n: &uia::Node, prop: &str) -> String {
    match prop {
        "enabled" => n.enabled.to_string(),
        "value" => n.value.clone().unwrap_or_default(),
        "name" => n.name.clone(),
        "toggle" => match n.toggle {
            Some(0) => "off".into(),
            Some(1) => "on".into(),
            Some(2) => "mixed".into(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// Whether a property's value is the one asked for (`enabled`: true/false; `toggle`: on/off/
/// mixed, or true/false; text compared whole, case kept).
fn prop_is(prop: &str, now: &str, want: &str) -> bool {
    let want = want.trim();
    match prop {
        "enabled" => now.eq_ignore_ascii_case(want),
        "toggle" => {
            let w = match want.to_ascii_lowercase().as_str() {
                "true" | "1" => "on".to_string(),
                "false" | "0" => "off".to_string(),
                o => o.to_string(),
            };
            now == w
        }
        _ => now == want,
    }
}

pub fn wait_for(ctx: &mut Ctx, a: &Value) -> R {
    let timeout = Duration::from_millis(
        arg_i64(a, "timeout_ms")
            .unwrap_or(10_000)
            .clamp(100, 120_000) as u64,
    );
    let start = std::time::Instant::now();
    let took = |s: std::time::Instant| format!("{:.1} s", s.elapsed().as_secs_f64());
    let hidden = crate::desktop::on_hidden() || crate::desktop::ghost();
    if let Some(r) = arg_str(a, "ref").map(str::to_string) {
        return wait_ref(ctx, a, &r, timeout);
    }
    if let Some(want) = window_arg(a).cloned() {
        let gone = arg_bool(a, "gone").unwrap_or(false);
        if gone {
            // the window to go is the one that matches NOW: a name that matches nothing would
            // be "gone" at once (as built a typo answered `gone` in 0.0 s)
            let p = private::scan();
            let w = win::resolve(&want, &p)
                .map_err(|e| format!("no window matched {want} ({e}): nothing to wait for"))?;
            let h = w.hwnd;
            let got = crate::wait::until(
                timeout,
                Duration::from_millis(100),
                Some(Duration::from_millis(500)),
                || (!win::is_window(HWND(h as *mut _))).then_some(()),
            );
            return Ok(match got {
                Some(()) => Res::text(format!("gone: {} (after {})", w.line(), took(start))),
                None => Res::err(format!("{} still there after {}", w.line(), took(start))),
            });
        }
        let got = crate::wait::until(
            timeout,
            Duration::from_millis(150),
            Some(Duration::from_millis(1000)),
            || {
                let p = private::scan();
                win::resolve(&want, &p).ok().map(|w| w.line())
            },
        );
        return Ok(match got {
            Some(l) => Res::text(format!("{l} (after {})", took(start))),
            None => Res::err(format!("not there after {}", took(start))),
        });
    }
    if let Some(fgq) = arg_str(a, "foreground") {
        if hidden {
            return Err("a hidden desktop has no window in front (the owner's keyboard never reaches it): wait_for window=... waits for a window to show, element=... in=... for a control in one".into());
        }
        let fq = fgq.to_lowercase();
        let got = crate::wait::until(timeout, Duration::from_millis(100), None, || {
            let p = private::scan();
            let w = win::resolve(&json!("foreground"), &p).ok()?;
            (w.title.to_lowercase().contains(&fq) || w.process.to_lowercase().contains(&fq))
                .then(|| w.line())
        });
        return Ok(match got {
            Some(l) => Res::text(format!("in front: {l} (after {})", took(start))),
            None => Res::err(format!("not in front after {}", took(start))),
        });
    }
    if let Some(name) = arg_str(a, "element").map(str::to_string) {
        let (w, p) = resolve(a, "in")?;
        let ctype = arg_str(a, "type").and_then(uia::type_id);
        let u = ctx.uia()?;
        let root = u.window(w.h())?;
        // a window that turns private while it is waited on (the owner's lent browser gone to
        // its own settings) is read no more
        let mut walled = None;
        let lent = p.granted.contains(&w.pid);
        let got = crate::wait::until(
            timeout,
            Duration::from_millis(250),
            Some(Duration::from_millis(1500)),
            || {
                if !win::is_window(w.h()) {
                    return Some(None);
                }
                if lent {
                    let now = private::scan();
                    if now.has(w.pid) || !now.granted.contains(&w.pid) {
                        walled = Some(now.refusal(w.pid));
                        return Some(None);
                    }
                }
                u.find(&root, &p, Some(&name), ctype, None, None, false, 1)
                    .ok()?
                    .into_iter()
                    .next()
                    .map(Some)
            },
        );
        if let Some(why) = walled {
            return Err(why);
        }
        return match got {
            Some(Some(n)) => Ok(Res::text(format!(
                "{} {} (after {})",
                ctx.refs.add(w.hwnd, &n),
                n.line(),
                took(start)
            ))),
            Some(None) => Err(format!(
                "{} closed after {} with no {} in it",
                w.line(),
                took(start),
                q(&name)
            )),
            None => Err(format!(
                "no {} in {} after {}",
                q(&name),
                w.line(),
                took(start)
            )),
        };
    }
    if let Some(text) = arg_str(a, "text").map(str::to_string) {
        let target = match a.get("in") {
            Some(t) => {
                let p = private::scan();
                Some(win::resolve(t, &p)?)
            }
            None if hidden => {
                return Err(
                    "a hidden desktop has no screen to read: give in=<window> (apps lists them)"
                        .into(),
                );
            }
            None => None,
        };
        // a window that turns private while it is waited on (the owner's lent browser gone to
        // its own settings) is read no more, and the wait says why
        let mut walled = None;
        let got = crate::wait::until(
            timeout,
            Duration::from_millis(600),
            Some(Duration::from_millis(1500)),
            || {
                let (img, origin) = match &target {
                    Some(w) => {
                        if !win::is_window(w.h()) {
                            return Some(None);
                        }
                        let w = match win::resolve(&json!(hwnd_hex(w.hwnd)), &private::scan()) {
                            Ok(w) => w,
                            Err(e) => {
                                walled = Some(e);
                                return Some(None);
                            }
                        };
                        let p = window_pic(&w, false).ok()?;
                        (p.img, p.origin)
                    }
                    None => {
                        let v = win::virtual_screen();
                        (screen_image(v).ok()?.0, (v.l, v.t))
                    }
                };
                let lines = crate::ocr::read(&img, origin, 1.0, None).ok()?;
                crate::ocr::find(&lines, &text).into_iter().next().map(Some)
            },
        );
        if let Some(why) = walled {
            return Err(why);
        }
        return match got {
            Some(Some((t, r))) => {
                let (cx, cy) = r.center();
                Ok(Res::text(format!(
                    "[{}] centre {cx},{cy} {} (after {})",
                    r.short(),
                    q(&clip(&t, 160)),
                    took(start)
                )))
            }
            Some(None) => Err(format!(
                "the window closed after {} before {} appeared",
                took(start),
                q(&text)
            )),
            None => Err(format!("{} didn't appear after {}", q(&text), took(start))),
        };
    }
    Err("give window, ref, foreground, element (with in) or text".into())
}

/// `wait_for ref=eN`: with `prop` and `equals`, until its property is that; with `gone`, until
/// it has left its window (or the window has closed).
fn wait_ref(ctx: &mut Ctx, a: &Value, r: &str, timeout: Duration) -> R {
    let start = std::time::Instant::now();
    let took = || format!("{:.1} s", start.elapsed().as_secs_f64());
    let gone = arg_bool(a, "gone").unwrap_or(false);
    let prop = arg_str(a, "prop").map(str::to_string);
    let want = match a.get("equals") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    if !gone && (prop.is_none() || want.is_none()) {
        return Err("with ref: give prop and equals (wait for a property), or gone=true".into());
    }
    if let Some(p) = &prop
        && !["enabled", "value", "name", "toggle"].contains(&p.as_str())
    {
        return Err(format!("prop {p:?}: enabled, value, name or toggle"));
    }
    let e = ctx.refs.get(r).cloned().ok_or_else(|| {
        format!("unknown ref {r} (refs come from ui_tree, find_elements or screenshot marks)")
    })?;
    let (p, pid) = (private::scan(), win::pid_of(HWND(e.hwnd as *mut _)));
    if p.has(pid) {
        return Err(p.refusal(pid));
    }
    let u = ctx.uia()?;
    // only "gone", "closed" or "changed" mean the element left: a hung app's timeout or an
    // access denied is said as it is (as built either one answered "eN is gone")
    let el = match u.resolve(&e) {
        Ok(el) => Some(el),
        Err(err) if gone && crate::uia::means_gone(&err) => None,
        Err(err) => return Err(err),
    };
    let Some(el) = el else {
        return Ok(Res::text(format!("{r} is gone (after {})", took())));
    };
    if gone {
        let got = crate::wait::until(
            timeout,
            Duration::from_millis(100),
            Some(Duration::from_millis(100)),
            || {
                let there = win::is_window(HWND(e.hwnd as *mut _))
                    && match u.current(&el) {
                        Ok(n) => n.pid != 0 && (e.rid.is_empty() || n.rid == e.rid),
                        // a read that timed out says nothing about whether it is there
                        Err(err) => !crate::uia::means_gone(&err),
                    };
                (!there).then_some(())
            },
        );
        return Ok(match got {
            Some(()) => Res::text(format!("{r} is gone (after {})", took())),
            None => Res::err(format!("{r} still there after {}", took())),
        });
    }
    let (prop, want) = (prop.unwrap_or_default(), want.unwrap_or_default());
    let mut last = String::new();
    let got = crate::wait::until(
        timeout,
        Duration::from_millis(100),
        Some(Duration::from_millis(100)),
        || {
            let n = u.current(&el).ok()?;
            last = prop_now(&n, &prop);
            prop_is(&prop, &last, &want).then(|| n.line())
        },
    );
    Ok(match got {
        Some(l) => Res::text(format!("{r} {prop} is {want} (after {}): {l}", took())),
        None => Res::err(format!(
            "{r} {prop} is still {} after {}",
            q(&clip(&last, 80)),
            took()
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::{prop_is, wait_for};
    use crate::tools::Ctx;
    use serde_json::json;

    #[test]
    fn a_property_is_compared_as_it_reads() {
        assert!(prop_is("enabled", "true", "TRUE"));
        assert!(!prop_is("enabled", "false", "true"));
        assert!(prop_is("toggle", "on", "true") && prop_is("toggle", "off", "off"));
        assert!(prop_is("value", "42", "42") && !prop_is("value", "42", "4"));
    }

    /// A wait that can never end fails at once, not at its timeout.
    #[test]
    fn an_impossible_wait_fails_at_once() {
        let mut ctx = Ctx::new(false);
        let t0 = std::time::Instant::now();
        let r = wait_for(
            &mut ctx,
            &json!({"window": "no window has this title 7a1e", "gone": true, "timeout_ms": 5000}),
        );
        assert!(
            r.as_ref().is_err_and(|e| e.contains("no window matched")),
            "{:?}",
            r.err()
        );
        let r = wait_for(
            &mut ctx,
            &json!({"text": "x", "in": "no window has this title 7a1e", "timeout_ms": 5000}),
        );
        assert!(r.is_err());
        let r = wait_for(&mut ctx, &json!({"ref": "e1", "timeout_ms": 5000}));
        assert!(r.is_err_and(|e| e.contains("prop")));
        assert!(t0.elapsed() < std::time::Duration::from_millis(1000));
    }
}
