//! Windows' own OCR (Windows.Media.Ocr, on the device, nothing sent anywhere): lines and words
//! with their boxes, mapped back to screen pixels. Read at the picture's own size, and again at
//! twice the size only when the text is small ([`read`]).

use crate::capture::{self, Image};
use crate::util::Rect;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::core::HSTRING;

#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub rect: Rect,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub rect: Rect,
    pub words: Vec<Word>,
}

fn engine(lang: Option<&str>) -> Result<OcrEngine, String> {
    let e = match lang {
        Some(tag) => {
            let l = Language::CreateLanguage(&HSTRING::from(tag)).map_err(|e| e.message())?;
            OcrEngine::TryCreateFromLanguage(&l)
        }
        None => OcrEngine::TryCreateFromUserProfileLanguages(),
    };
    e.map_err(|_| "Windows OCR has no language pack for that (Settings > Time & language > Language: add one with OCR)".to_string())
}

/// The most pixels a pass reads (about 4 MP): the engine's memory grows with the picture, and a
/// screen of two monitors at twice the size was 22 MP.
pub const MAX_PIXELS: f64 = 4_000_000.0;
/// Below this median line height (picture pixels) text is small enough that a second pass at
/// twice the size may read more. Windows' 9 pt UI font measures 12 px, and read at 1x it comes
/// back as "8ase80ard" and "31.6 GS" (System Information): it gets the second pass.
pub const SMALL_LINE: i32 = 13;
/// Fewer words than this from the first pass: a second pass at twice the size is tried.
pub const FEW_WORDS: usize = 10;

/// The scale a pass at `want` x reads `w` x `h` at: within [`MAX_PIXELS`] and the engine's
/// longest side `max_dim`, never below what fits.
pub fn pass_scale(w: u32, h: u32, want: f64, max_dim: u32) -> f64 {
    let (w, h) = (f64::from(w.max(1)), f64::from(h.max(1)));
    want.min((MAX_PIXELS / (w * h)).sqrt())
        .min(f64::from(max_dim) / w.max(h))
}

/// Read `img`, whose top-left sits at `origin` on the screen and whose pixels are `1/k` screen
/// pixels (k = image px per screen px). Lines come top to bottom, then left to right.
///
/// One pass at the picture's own size; a second at twice the size only when the text is small
/// (median line under [`SMALL_LINE`] px) or few words came back, the two merged by where their
/// lines lie, each place keeping the reading with more words. Measured on Character Map, the
/// old single pass at 2x read 13 words where 1x read 21, in twice the time.
pub fn read(
    img: &Image,
    origin: (i32, i32),
    k: f64,
    lang: Option<&str>,
) -> Result<Vec<Line>, String> {
    let eng = engine(lang)?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600).max(256);
    let one = pass_scale(img.w, img.h, 1.0, max);
    let first = pass(&eng, img, origin, k, one)?;
    let lines = if wants_second(&first, k) {
        let two = pass_scale(img.w, img.h, 2.0, max);
        if two > one * 1.25 {
            merge(first, pass(&eng, img, origin, k, two)?)
        } else {
            first
        }
    } else {
        first
    };
    Ok(in_reading_order(lines))
}

/// [`read`] at one fixed scale, one pass (measurements: the old behaviour is `grow = 2`).
pub fn read_at(
    img: &Image,
    origin: (i32, i32),
    k: f64,
    grow: f64,
    lang: Option<&str>,
) -> Result<Vec<Line>, String> {
    let eng = engine(lang)?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600).max(256);
    let g = grow.min(f64::from(max) / f64::from(img.w.max(img.h).max(1)));
    pass(&eng, img, origin, k, g)
}

/// Whether the first pass asks for a second at twice the size.
pub fn wants_second(lines: &[Line], k: f64) -> bool {
    let words: usize = lines.iter().map(|l| l.words.len()).sum();
    if words < FEW_WORDS {
        return true;
    }
    let mut hs: Vec<i32> = lines
        .iter()
        .map(|l| (f64::from(l.rect.h()) * k).round() as i32)
        .collect();
    hs.sort_unstable();
    hs[hs.len() / 2] < SMALL_LINE
}

/// Whether two boxes are the same place: they share over half of the smaller one.
fn same_place(a: &Rect, b: &Rect) -> bool {
    let i = a.intersect(b);
    if i.empty() {
        return false;
    }
    let area = |r: &Rect| i64::from(r.w()) * i64::from(r.h());
    area(&i) * 2 > area(a).min(area(b))
}

/// Two readings of one picture as one: where a line of `second` (the pass at twice the size)
/// lies on lines of `first`, the one with more words is kept, and on a tie the second's (small
/// text read at twice the size: "BaseBoard" where 1x read "8ase80ard", measured on System
/// Information); a line found by one pass only is kept as it is.
pub fn merge(first: Vec<Line>, second: Vec<Line>) -> Vec<Line> {
    let mut out = first;
    for line in second {
        let hits: Vec<usize> = (0..out.len())
            .filter(|&i| same_place(&out[i].rect, &line.rect))
            .collect();
        let theirs: usize = hits.iter().map(|&i| out[i].words.len()).sum();
        if hits.is_empty() || line.words.len() >= theirs {
            for &i in hits.iter().rev() {
                out.remove(i);
            }
            out.push(line);
        }
    }
    out
}

/// Lines top to bottom, and lines side by side (their middles within each other's height)
/// left to right. Windows' OCR gives them in its own order (a line at y=75 after one at y=347).
pub fn in_reading_order(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by_key(|l| (l.rect.t, l.rect.l));
    let mut row = 0usize;
    let mut band: Option<Rect> = None;
    let mut keyed: Vec<(usize, i32, Line)> = Vec::with_capacity(lines.len());
    for l in lines {
        let mid = l.rect.t + l.rect.h() / 2;
        match band {
            Some(b) if mid >= b.t && mid < b.b => {}
            _ => {
                if band.is_some() {
                    row += 1;
                }
                band = Some(l.rect);
            }
        }
        keyed.push((row, l.rect.l, l));
    }
    keyed.sort_by_key(|(r, x, _)| (*r, *x));
    keyed.into_iter().map(|(_, _, l)| l).collect()
}

/// One pass of the engine over `img` scaled by `grow`, boxes mapped to the screen.
fn pass(
    eng: &OcrEngine,
    img: &Image,
    origin: (i32, i32),
    k: f64,
    grow: f64,
) -> Result<Vec<Line>, String> {
    let scaled = (grow - 1.0).abs() > 0.05;
    let grow = if scaled { grow } else { 1.0 };
    let (w, h) = (
        ((img.w as f64) * grow).round().max(1.0) as u32,
        ((img.h as f64) * grow).round().max(1.0) as u32,
    );
    let resized;
    let work = if scaled {
        resized = capture::resize(img, w, h)?;
        &resized
    } else {
        img
    };
    let kk = k * grow;
    let bmp = {
        let dw = DataWriter::new().map_err(|e| e.message())?;
        dw.WriteBytes(&work.px).map_err(|e| e.message())?;
        let buf = dw.DetachBuffer().map_err(|e| e.message())?;
        SoftwareBitmap::CreateCopyFromBuffer(
            &buf,
            BitmapPixelFormat::Bgra8,
            work.w as i32,
            work.h as i32,
        )
        .map_err(|e| e.message())?
    };
    let res = eng
        .RecognizeAsync(&bmp)
        .map_err(|e| e.message())?
        .join()
        .map_err(|e| e.message())?;
    let to_screen = |x: f32, y: f32, w: f32, h: f32| {
        let l = origin.0 + (f64::from(x) / kk).floor() as i32;
        let t = origin.1 + (f64::from(y) / kk).floor() as i32;
        let r = origin.0 + (f64::from(x + w) / kk).ceil() as i32;
        let b = origin.1 + (f64::from(y + h) / kk).ceil() as i32;
        Rect::new(l, t, r, b)
    };
    let mut out = Vec::new();
    for line in res.Lines().map_err(|e| e.message())? {
        let mut words = Vec::new();
        let mut bound: Option<Rect> = None;
        for wd in line.Words().map_err(|e| e.message())? {
            let br = wd.BoundingRect().map_err(|e| e.message())?;
            let r = to_screen(br.X, br.Y, br.Width, br.Height);
            bound = Some(match bound {
                None => r,
                Some(b) => Rect::new(b.l.min(r.l), b.t.min(r.t), b.r.max(r.r), b.b.max(r.b)),
            });
            words.push(Word {
                text: wd.Text().map(|s| s.to_string()).unwrap_or_default(),
                rect: r,
            });
        }
        let text = line.Text().map(|s| s.to_string()).unwrap_or_default();
        if let Some(rect) = bound {
            out.push(Line { text, rect, words });
        }
    }
    Ok(out)
}

/// Lines (or runs of words inside a line) that contain `query`, case-insensitive, each with the
/// box of just the matching words when it can be told.
pub fn find(lines: &[Line], query: &str) -> Vec<(String, Rect)> {
    let ql = query.to_lowercase();
    let qwords: Vec<&str> = ql.split_whitespace().collect();
    let mut out = Vec::new();
    if qwords.is_empty() {
        return out;
    }
    for l in lines {
        if !l.text.to_lowercase().contains(&ql) {
            continue;
        }
        let lw: Vec<String> = l.words.iter().map(|w| w.text.to_lowercase()).collect();
        let mut hit = None;
        'scan: for i in 0..lw.len() {
            if i + qwords.len() > lw.len() {
                break;
            }
            for (j, q) in qwords.iter().enumerate() {
                let ok = if qwords.len() == 1 {
                    lw[i].contains(q)
                } else {
                    lw[i + j] == *q
                        || (j == 0 && lw[i].ends_with(q))
                        || (j + 1 == qwords.len() && lw[i + j].starts_with(q))
                };
                if !ok {
                    continue 'scan;
                }
            }
            let (a, b) = (&l.words[i].rect, &l.words[i + qwords.len() - 1].rect);
            hit = Some(Rect::new(
                a.l.min(b.l),
                a.t.min(b.t),
                a.r.max(b.r),
                a.b.max(b.b),
            ));
            break;
        }
        out.push((l.text.clone(), hit.unwrap_or(l.rect)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(words: &[(&str, i32)]) -> Line {
        let ws: Vec<Word> = words
            .iter()
            .map(|(t, x)| Word {
                text: t.to_string(),
                rect: Rect::xywh(*x, 0, 10, 10),
            })
            .collect();
        Line {
            text: words.iter().map(|w| w.0).collect::<Vec<_>>().join(" "),
            rect: Rect::xywh(0, 0, 100, 10),
            words: ws,
        }
    }

    fn at(text: &str, r: Rect) -> Line {
        Line {
            text: text.into(),
            rect: r,
            words: text
                .split_whitespace()
                .map(|w| Word {
                    text: w.into(),
                    rect: r,
                })
                .collect(),
        }
    }

    /// As built: one pass at 2x for every picture (Character Map: 13 words where 1x read 21,
    /// in twice the time), lines in the engine's own order.
    #[test]
    fn two_passes_merge_by_place_keeping_the_reading_with_more_words() {
        let a = Rect::xywh(10, 10, 200, 14);
        let b = Rect::xywh(10, 40, 200, 14);
        let c = Rect::xywh(10, 100, 200, 14);
        let first = vec![
            at("Font: Arial", a),
            at("Select all", b),
            at("8ase80ard Product", c),
        ];
        let second = vec![
            at("Font Arial Help", Rect::xywh(11, 10, 199, 14)), // more words: it wins
            at("Select", Rect::xywh(12, 41, 60, 13)),           // fewer: the first pass's stays
            at("Copy", Rect::xywh(300, 70, 40, 14)),            // only here: added
            at("BaseBoard Product", Rect::xywh(10, 100, 198, 14)), // a tie: the 2x reading
        ];
        let got = in_reading_order(merge(first, second));
        let texts: Vec<&str> = got.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Font Arial Help", "Select all", "Copy", "BaseBoard Product"]
        );
    }

    #[test]
    fn lines_come_top_to_bottom_then_left_to_right() {
        let got = in_reading_order(vec![
            at("bottom", Rect::xywh(0, 347, 50, 14)),
            at("right", Rect::xywh(300, 76, 50, 14)),
            at("left", Rect::xywh(10, 75, 50, 16)),
            at("middle", Rect::xywh(0, 200, 50, 14)),
        ]);
        let texts: Vec<&str> = got.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["left", "right", "middle", "bottom"]);
    }

    #[test]
    fn a_second_pass_only_for_small_text_or_few_words_and_never_past_4_mp() {
        let words = |n: usize, h: i32| vec![at(&vec!["w"; n].join(" "), Rect::xywh(0, 0, 400, h))];
        assert!(!wants_second(&words(20, 16), 1.0), "plain UI text at 1x");
        assert!(wants_second(&words(20, 10), 1.0), "small text");
        assert!(wants_second(&words(20, 12), 1.0), "the 9 pt UI font");
        assert!(wants_second(&words(3, 16), 1.0), "few words");
        assert!(wants_second(&[], 1.0), "nothing read");
        // the picture is half size (k = 0.5): 20 screen px lines are 10 picture px
        assert!(wants_second(&words(20, 20), 0.5));
        // 2x of a 1500 x 1000 window would be 6 MP: capped near 4
        let g = pass_scale(1500, 1000, 2.0, 10_000);
        assert!((g * g * 1500.0 * 1000.0 - MAX_PIXELS).abs() < 1.0, "{g}");
        assert_eq!(pass_scale(400, 300, 2.0, 10_000), 2.0);
        // and within the engine's longest side
        assert!((pass_scale(4000, 100, 2.0, 2600) - 0.65).abs() < 1e-9);
        // a two-monitor screen is read below its own size rather than at 5.7 MP
        assert!(pass_scale(3000, 1920, 1.0, 10_000) < 1.0);
    }

    /// Words read and time, the old single 2x pass against [`read`], on Character Map, System
    /// Information (a dense list) and a page of small text, each on a private hidden desktop.
    /// By hand: `cargo test --release -p clippy-desktop measure_ocr -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn measure_ocr() {
        use crate::tools::{self, Ctx};
        use serde_json::json;
        crate::util::process_setup();
        const D: &str = "clippy-ocr-measure";
        let mut ctx = Ctx::new(false);
        let mut pids = Vec::new();
        let mut handles = Vec::new();
        for cmd in ["charmap.exe", "msinfo32.exe"] {
            let r = tools::call(
                &mut ctx,
                "launch",
                json!({"command": cmd, "wait_ms": 15000, "fallback": false, "desktop": D}),
            );
            let t = tools::text_of(&r);
            let pid: u32 = t
                .split("started pid ")
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("{t}"));
            pids.push(pid);
            let h = t
                .split("window ")
                .nth(1)
                .and_then(|s| s.split_whitespace().next());
            handles.push((
                cmd.to_string(),
                h.unwrap_or_else(|| panic!("{t}")).to_string(),
            ));
        }
        // msinfo32 fills its list a moment after its window shows
        std::thread::sleep(std::time::Duration::from_secs(4));
        let page = crate::testkit::TextPage::open(D);
        handles.push((
            "a page of small text".into(),
            crate::util::hwnd_hex(page.main),
        ));
        std::thread::spawn(move || {
            crate::desktop::Desk::open(D).unwrap().enter().unwrap();
            crate::util::process_setup();
            for (what, h) in handles {
                let img = crate::tools::run::frame(&json!({"window": h})).unwrap();
                let count = |l: &[Line]| l.iter().map(|l| l.words.len()).sum::<usize>();
                let time = |f: &dyn Fn() -> Vec<Line>| {
                    let mut best = f64::MAX;
                    let mut out = Vec::new();
                    for _ in 0..3 {
                        let t = std::time::Instant::now();
                        out = f();
                        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    (out, best)
                };
                let (old, old_ms) = time(&|| read_at(&img, (0, 0), 1.0, 2.0, None).unwrap());
                let (one, one_ms) = time(&|| read_at(&img, (0, 0), 1.0, 1.0, None).unwrap());
                let (new, new_ms) = time(&|| read(&img, (0, 0), 1.0, None).unwrap());
                println!(
                    "{what} ({}x{}, median line {} px at 1x): old 2x {} lines / {} words in {old_ms:.0} ms; 1x {} / {} in {one_ms:.0} ms; now {} / {} in {new_ms:.0} ms (second pass: {})",
                    img.w,
                    img.h,
                    {
                        let mut hs: Vec<i32> = one.iter().map(|l| l.rect.h()).collect();
                        hs.sort_unstable();
                        hs.get(hs.len() / 2).copied().unwrap_or(0)
                    },
                    old.len(),
                    count(&old),
                    one.len(),
                    count(&one),
                    new.len(),
                    count(&new),
                    wants_second(&one, 1.0)
                );
                println!(
                    "  now: {}",
                    new.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" | ")
                );
                println!(
                    "  old: {}",
                    old.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" | ")
                );
            }
        })
        .join()
        .unwrap();
        drop(page);
        for pid in pids {
            tools::call(
                &mut ctx,
                "apps",
                json!({"action": "stop", "app": pid, "desktop": D}),
            );
        }
    }

    /// A pass at twice the size gives its boxes in the picture's own (screen) coordinates, not
    /// the doubled picture's: a page of real text on a private hidden desktop, read at 1x and at
    /// 2x with the picture placed at a screen point, the same words land in the same boxes.
    #[test]
    fn a_second_pass_at_twice_the_size_lands_its_boxes_where_the_first_does() {
        const T: &str = "a_second_pass_at_twice_the_size_lands_its_boxes";
        if !crate::live_test::live_desktop(T) || !crate::testkit::has(crate::testkit::Need::Ocr, T)
        {
            return;
        }
        const D: &str = "clippy-ocr-boxes";
        crate::util::process_setup();
        let page = crate::testkit::TextPage::open(D);
        let h = crate::util::hwnd_hex(page.main);
        let frame = |h: String| {
            std::thread::spawn(move || {
                crate::desktop::Desk::open(D).unwrap().enter().unwrap();
                crate::tools::run::frame(&serde_json::json!({ "window": h })).unwrap()
            })
            .join()
            .unwrap()
        };
        let origin = (700, -300);
        // the page paints in its own time (under load, after a first frame): wait until its
        // last line is in the picture
        let t0 = std::time::Instant::now();
        let (img, one) = loop {
            let img = frame(h.clone());
            let one = read_at(&img, origin, 1.0, 1.0, None).unwrap();
            let whole = one
                .iter()
                .any(|l| l.words.iter().any(|w| w.text.contains("nothing")));
            if whole || t0.elapsed() > std::time::Duration::from_secs(5) {
                break (img, one);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let two = read_at(&img, origin, 1.0, 2.0, None).unwrap();
        let words = |ls: &[Line]| {
            ls.iter()
                .flat_map(|l| l.words.iter().map(|w| (w.text.clone(), w.rect)))
                .collect::<Vec<_>>()
        };
        let (a, b) = (words(&one), words(&two));
        let mut matched = 0;
        for (t, r) in &a {
            // a word read the same once in both passes
            if t.len() < 5 || a.iter().filter(|x| &x.0 == t).count() != 1 {
                continue;
            }
            let Some((_, r2)) = b.iter().find(|x| &x.0 == t) else {
                continue;
            };
            assert!(
                (r.l - r2.l).abs() <= 3
                    && (r.t - r2.t).abs() <= 3
                    && (r.r - r2.r).abs() <= 3
                    && (r.b - r2.b).abs() <= 3,
                "{t}: {r:?} at 1x, {r2:?} at 2x"
            );
            // and inside the picture placed at origin
            assert!(r.l >= origin.0 && r.t >= origin.1 && r.r <= origin.0 + img.w as i32);
            matched += 1;
        }
        assert!(
            matched >= 10,
            "only {matched} words read the same at 1x and 2x ({} and {} words, a {}x{} picture)",
            a.len(),
            b.len(),
            img.w,
            img.h
        );
        drop(page);
    }

    #[test]
    fn find_narrows_to_the_matching_words() {
        let l = [line(&[("File", 0), ("Save", 20), ("As", 40)])];
        let f = find(&l, "save as");
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].1, Rect::new(20, 0, 50, 10));
        assert!(find(&l, "open").is_empty());
    }
}
