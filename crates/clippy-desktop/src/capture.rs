//! Pictures: the screen (GDI BitBlt of the composed desktop), one window even when covered
//! (PrintWindow with PW_RENDERFULLCONTENT: the window draws itself into our bitmap, DirectX
//! and WebView2 included), and the Windows Imaging Component for scaling (Fant, the
//! high-quality downscale) and PNG / JPEG encoding - nothing from outside Windows.

use crate::util::Rect;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, GetHGlobalFromStream, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::{GUID, PWSTR};

/// BGRA, top-down, alpha 255.
#[derive(Clone)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Image {
    pub fn new(w: u32, h: u32) -> Image {
        Image {
            w,
            h,
            px: vec![0; (w * h * 4) as usize],
        }
    }
    /// Fill a rectangle given in this image's own pixels.
    pub fn fill(&mut self, r: Rect, bgr: [u8; 3]) {
        let r = r.intersect(&Rect::new(0, 0, self.w as i32, self.h as i32));
        if r.empty() {
            return;
        }
        for y in r.t..r.b {
            let row = (y as usize) * self.w as usize * 4;
            for x in r.l..r.r {
                let i = row + x as usize * 4;
                self.px[i] = bgr[0];
                self.px[i + 1] = bgr[1];
                self.px[i + 2] = bgr[2];
                self.px[i + 3] = 255;
            }
        }
    }
    /// Nearly every pixel one colour: what PrintWindow gives for a window it couldn't draw.
    pub fn blank(&self) -> bool {
        if self.px.len() < 4 {
            return true;
        }
        let first = [self.px[0], self.px[1], self.px[2]];
        let step = ((self.w * self.h) / 4000).max(1) as usize;
        let (mut n, mut differ) = (0usize, 0usize);
        for i in (0..(self.w * self.h) as usize).step_by(step) {
            n += 1;
            let p = &self.px[i * 4..i * 4 + 3];
            if (p[0] as i32 - first[0] as i32).abs()
                + (p[1] as i32 - first[1] as i32).abs()
                + (p[2] as i32 - first[2] as i32).abs()
                > 24
            {
                differ += 1;
            }
        }
        differ * 200 < n
    }
    /// Nearly every pixel black: what a window that can't draw on a hidden desktop gives.
    pub fn black(&self) -> bool {
        if self.px.len() < 4 {
            return true;
        }
        let step = ((self.w * self.h) / 4000).max(1) as usize;
        let (mut n, mut lit) = (0usize, 0usize);
        for i in (0..(self.w * self.h) as usize).step_by(step) {
            n += 1;
            let p = &self.px[i * 4..i * 4 + 3];
            if p[0] as u32 + p[1] as u32 + p[2] as u32 > 24 {
                lit += 1;
            }
        }
        lit * 200 < n
    }
    /// [`Image::black`] of what is under the title bar. A Chromium / Electron / WebView2 window on
    /// a hidden desktop draws its frame and title and NO page (a lit title bar over a black page
    /// would pass for drawn). Under the bar NOT ONE
    /// pixel is lit: a dark app with a line of text on it (a console) is drawn.
    pub fn black_body(&self) -> bool {
        self.black_body_in(None)
    }
    /// [`Image::black_body`] judged on `body`, the window's client area in this picture's pixels
    /// ([`client_in`]); None: below a fixed 48 px title bar (a 100% title bar; at 150-200% it is
    /// taller and the fixed crop would take some of it for the page).
    pub fn black_body_in(&self, body: Option<Rect>) -> bool {
        let (w, h) = (self.w as i32, self.h as i32);
        if self.black() {
            return true;
        }
        if h < 120 || w < 60 {
            return false;
        }
        let body = self.crop(body_or(body, Rect::new(2, 48, w - 2, h - 2), w, h));
        body.px
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] as u32 + p[1] as u32 + p[2] as u32 <= 24)
    }
    /// Under the title bar every pixel is the one colour. An app that draws with the graphics
    /// card has, on a hidden desktop, its frame and title drawn by Windows over a page nothing
    /// drew (a slicer's title bar over pure white passes [`Image::blank`] for drawn). A window with one control, one line of text or a status bar is drawn.
    pub fn blank_body(&self) -> bool {
        self.blank_body_in(None)
    }
    /// [`Image::blank_body`] judged on `body`, the client area ([`Image::black_body_in`]).
    pub fn blank_body_in(&self, body: Option<Rect>) -> bool {
        let (w, h) = (self.w as i32, self.h as i32);
        if self.blank() {
            return true;
        }
        if h < 200 || w < 60 {
            return false;
        }
        let body = self.crop(body_or(body, Rect::new(2, 80, w - 2, h - 2), w, h));
        let px = body.px.as_chunks::<4>().0;
        let Some(first) = px.first() else {
            return false;
        };
        px.iter().all(|p| {
            (p[0] as i32 - first[0] as i32).abs() <= 2
                && (p[1] as i32 - first[1] as i32).abs() <= 2
                && (p[2] as i32 - first[2] as i32).abs() <= 2
        })
    }
    pub fn crop(&self, r: Rect) -> Image {
        let r = r.intersect(&Rect::new(0, 0, self.w as i32, self.h as i32));
        if r.empty() {
            return Image::new(1, 1);
        }
        let mut out = Image::new(r.w() as u32, r.h() as u32);
        for y in 0..r.h() as usize {
            let src = ((r.t as usize + y) * self.w as usize + r.l as usize) * 4;
            let dst = y * out.w as usize * 4;
            out.px[dst..dst + out.w as usize * 4]
                .copy_from_slice(&self.px[src..src + out.w as usize * 4]);
        }
        out
    }
    /// `src` laid over this image with its top left at (`x`, `y`), clipped to this image.
    pub fn paste(&mut self, src: &Image, x: i32, y: i32) {
        let r = Rect::new(x, y, x + src.w as i32, y + src.h as i32).intersect(&Rect::new(
            0,
            0,
            self.w as i32,
            self.h as i32,
        ));
        if r.empty() {
            return;
        }
        let n = r.w() as usize * 4;
        for row in r.t..r.b {
            let from = ((row - y) as usize * src.w as usize + (r.l - x) as usize) * 4;
            let to = (row as usize * self.w as usize + r.l as usize) * 4;
            self.px[to..to + n].copy_from_slice(&src.px[from..from + n]);
        }
    }
    fn opaque(&mut self) {
        for a in self.px.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
    }
}

/// The client area to judge: `body` when it leaves something to judge, else `fixed`.
fn body_or(body: Option<Rect>, fixed: Rect, w: i32, h: i32) -> Rect {
    match body.map(|b| b.intersect(&Rect::new(0, 0, w, h))) {
        Some(b) if b.w() >= 8 && b.h() >= 8 => b,
        _ => fixed,
    }
}

/// Where window `h`'s client area (what the app draws: no title bar, no border) falls in a
/// picture whose top left is screen point `origin`. None when Windows can't say.
pub fn client_in(h: HWND, origin: (i32, i32)) -> Option<Rect> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let mut cr = RECT::default();
    let mut at = POINT::default();
    // SAFETY: out-pointers to locals; a stale handle fails.
    unsafe {
        GetClientRect(h, &mut cr).ok()?;
        ClientToScreen(h, &mut at).ok().ok()?;
    }
    let r = Rect::xywh(
        at.x - origin.0,
        at.y - origin.1,
        cr.right - cr.left,
        cr.bottom - cr.top,
    );
    (!r.empty()).then_some(r)
}

/// A picture of the whole window rect `whole` (screen pixels) cut to its visible frame `frame`:
/// what PrintWindow and Windows.Graphics.Capture give includes the invisible resize borders
/// (about 7 px left, right and bottom at 100%), while every answer maps from the frame's corner.
/// A picture of another size (already the frame, or a size Windows changed since) is left whole.
pub fn cut_to_frame(img: Image, whole: Rect, frame: Rect) -> Image {
    let inner = Rect::new(
        frame.l - whole.l,
        frame.t - whole.t,
        frame.r - whole.l,
        frame.b - whole.t,
    );
    if (img.w as i32, img.h as i32) != (whole.w(), whole.h())
        || inner.empty()
        || inner == Rect::new(0, 0, whole.w(), whole.h())
    {
        img
    } else {
        img.crop(inner)
    }
}

/// The long edge a vision model takes without shrinking the picture on its side.
pub const MODEL_EDGE: u32 = 1568;
/// The area it takes (about 1.15 megapixels): a bigger picture is shrunk on the model's side, so
/// the model sees a smaller picture than the one whose mapping the answer gave.
pub const MODEL_PIXELS: u64 = 1_150_000;

/// The size a picture is sent at by default: the long edge at most [`MODEL_EDGE`] AND the area
/// at most [`MODEL_PIXELS`], the shape kept, never grown.
pub fn fit_model(w: u32, h: u32) -> (u32, u32) {
    let (fw, fh) = (f64::from(w.max(1)), f64::from(h.max(1)));
    let k = (f64::from(MODEL_EDGE) / fw.max(fh))
        .min((MODEL_PIXELS as f64 / (fw * fh)).sqrt())
        .min(1.0);
    if k >= 1.0 {
        return (w, h);
    }
    (
        ((fw * k).floor() as u32).max(1),
        ((fh * k).floor() as u32).max(1),
    )
}

/// About what a picture of `w` x `h` costs a vision model in tokens (width x height / 750).
pub fn tokens(w: u32, h: u32) -> u64 {
    (u64::from(w) * u64::from(h)).div_ceil(750)
}

/// Where a picture of `sw` x `sh` goes inside a frame of `w` x `h` with its shape kept: the
/// rest is black bars. Within two pixels of the frame's size it fills the frame (an even-sided
/// video frame of the same shape).
pub fn letterbox(sw: u32, sh: u32, w: u32, h: u32) -> Rect {
    let (sw, sh) = (f64::from(sw.max(1)), f64::from(sh.max(1)));
    let k = (f64::from(w) / sw).min(f64::from(h) / sh);
    let (dw, dh) = (
        ((sw * k).round() as i32).clamp(1, w as i32),
        ((sh * k).round() as i32).clamp(1, h as i32),
    );
    if (w as i32 - dw) <= 2 && (h as i32 - dh) <= 2 {
        return Rect::new(0, 0, w as i32, h as i32);
    }
    let (x, y) = ((w as i32 - dw) / 2, (h as i32 - dh) / 2);
    Rect::new(x, y, x + dw, y + dh)
}

/// `img` in a frame of `w` x `h`: scaled with its shape kept, black bars round it
/// ([`letterbox`]).
pub fn boxed(img: &Image, w: u32, h: u32) -> Result<Image, String> {
    let at = letterbox(img.w, img.h, w, h);
    if at == Rect::new(0, 0, w as i32, h as i32) {
        return resize(img, w, h);
    }
    let inner = resize(img, at.w() as u32, at.h() as u32)?;
    let mut out = Image::new(w, h);
    out.fill(Rect::new(0, 0, w as i32, h as i32), [0, 0, 0]);
    out.paste(&inner, at.l, at.t);
    Ok(out)
}

struct Dib {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Dib {
    fn new(w: i32, h: i32) -> Result<Dib, String> {
        if w <= 0 || h <= 0 || (w as i64) * (h as i64) > 400_000_000 {
            return Err(format!("nothing to capture ({w}x{h})"));
        }
        // SAFETY: a memory DC and a top-down 32-bit DIB we own and free in Drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| {
                    let _ = DeleteDC(dc);
                    format!("bitmap: {}", e.message())
                })?;
            let old = SelectObject(dc, bmp.into());
            Ok(Dib {
                dc,
                bmp,
                old,
                bits: bits.cast(),
                w,
                h,
            })
        }
    }
    fn image(&self) -> Image {
        let n = (self.w * self.h * 4) as usize;
        // SAFETY: the DIB's bits are w*h*4 bytes, alive while self is; GDI is done drawing.
        let px = unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, n).to_vec()
        };
        let mut img = Image {
            w: self.w as u32,
            h: self.h as u32,
            px,
        };
        img.opaque();
        img
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: objects created in `new`, released once.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A part of the screen as it looks now (screen pixels).
pub fn grab_screen(r: Rect) -> Result<Image, String> {
    let dib = Dib::new(r.w(), r.h())?;
    // SAFETY: the screen DC is released after the copy into our DIB.
    unsafe {
        let screen = GetDC(None);
        let ok = BitBlt(
            dib.dc,
            0,
            0,
            r.w(),
            r.h(),
            Some(screen),
            r.l,
            r.t,
            SRCCOPY | CAPTUREBLT,
        );
        ReleaseDC(None, screen);
        // the caller says it by its cause (lockstate::screen_copy_failed)
        ok.map_err(|e| format!("screen copy: {}", e.message()))?;
    }
    Ok(dib.image())
}

/// One window drawn by itself, cropped to its visible frame `frame`.
pub fn grab_window(h: HWND, frame: Rect) -> Result<Image, String> {
    let mut wr = RECT::default();
    // SAFETY: an out-pointer to a local.
    unsafe { GetWindowRect(h, &mut wr) }.map_err(|e| e.message())?;
    let whole = Rect::new(wr.left, wr.top, wr.right, wr.bottom);
    let dib = Dib::new(whole.w(), whole.h())?;
    // SAFETY: the window draws into our memory DC.
    let ok = unsafe { PrintWindow(h, dib.dc, PRINT_WINDOW_FLAGS(2)) }; // PW_RENDERFULLCONTENT
    if !ok.as_bool() {
        return Err("the window wouldn't draw itself".into());
    }
    Ok(cut_to_frame(dib.image(), whole, frame))
}

/// Window `h`'s whole rect (its invisible resize borders included), screen pixels.
pub fn window_rect(h: HWND) -> Option<Rect> {
    let mut wr = RECT::default();
    // SAFETY: an out-pointer to a local.
    unsafe { GetWindowRect(h, &mut wr) }.ok()?;
    Some(Rect::new(wr.left, wr.top, wr.right, wr.bottom))
}

fn wic() -> Result<IWICImagingFactory, String> {
    // SAFETY: an in-process COM object; COM is initialised for the process (util::process_setup).
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("WIC: {}", e.message()))
}

fn source(f: &IWICImagingFactory, img: &Image) -> Result<IWICBitmap, String> {
    // SAFETY: WIC copies our pixels into its own bitmap.
    unsafe {
        f.CreateBitmapFromMemory(
            img.w,
            img.h,
            &GUID_WICPixelFormat32bppBGRA,
            img.w * 4,
            &img.px,
        )
    }
    .map_err(|e| e.message())
}

/// `img` resized to `w` x `h` (Fant when shrinking: an area average, crisp text; cubic when
/// growing, for OCR).
pub fn resize(img: &Image, w: u32, h: u32) -> Result<Image, String> {
    if w == img.w && h == img.h {
        return Ok(img.clone());
    }
    let f = wic()?;
    let src = source(&f, img)?;
    let mode = if w < img.w {
        WICBitmapInterpolationModeFant
    } else {
        WICBitmapInterpolationModeHighQualityCubic
    };
    let mut out = Image::new(w.max(1), h.max(1));
    // SAFETY: the scaler reads WIC's copy and writes into our buffer of w*h*4 bytes.
    unsafe {
        let s = f.CreateBitmapScaler().map_err(|e| e.message())?;
        s.Initialize(&src, out.w, out.h, mode)
            .map_err(|e| e.message())?;
        s.CopyPixels(std::ptr::null(), out.w * 4, &mut out.px)
            .map_err(|e| e.message())?;
    }
    out.opaque();
    Ok(out)
}

/// The size that fits `max_edge` on the longer side (never grown).
pub fn fit(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if max_edge == 0 || long <= max_edge {
        return (w, h);
    }
    let k = max_edge as f64 / long as f64;
    (
        ((w as f64 * k).round() as u32).max(1),
        ((h as f64 * k).round() as u32).max(1),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Png,
    Jpeg(u8),
}

impl Format {
    pub fn mime(&self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg(_) => "image/jpeg",
        }
    }
}

fn read_stream(stream: &IStream) -> Result<Vec<u8>, String> {
    // SAFETY: the HGLOBAL behind our own stream, locked only while copied.
    unsafe {
        let hg = GetHGlobalFromStream(stream).map_err(|e| e.message())?;
        let size = GlobalSize(hg);
        let p = GlobalLock(hg) as *const u8;
        if p.is_null() {
            return Err("encoded image unreadable".into());
        }
        let v = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(hg);
        Ok(v)
    }
}

/// The picture in PNG or JPEG bytes (the browser's own picture of a page, `cdp.rs`).
pub fn decode(bytes: &[u8]) -> Result<Image, String> {
    let f = wic()?;
    // SAFETY: WIC objects used in order on this thread; the stream reads `bytes`, which
    // outlives it, and the converter writes into our buffer of w*h*4 bytes.
    unsafe {
        let stream = f.CreateStream().map_err(|e| e.message())?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| e.message())?;
        let dec = f
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("not a picture: {}", e.message()))?;
        let frame = dec.GetFrame(0).map_err(|e| e.message())?;
        let conv = f.CreateFormatConverter().map_err(|e| e.message())?;
        conv.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .map_err(|e| e.message())?;
        let (mut w, mut h) = (0u32, 0u32);
        conv.GetSize(&mut w, &mut h).map_err(|e| e.message())?;
        if w == 0 || h == 0 || w > 16384 || h > 16384 {
            return Err(format!("a picture of {w}x{h}"));
        }
        let mut out = Image::new(w, h);
        conv.CopyPixels(std::ptr::null(), w * 4, &mut out.px)
            .map_err(|e| e.message())?;
        out.opaque();
        Ok(out)
    }
}

/// PNG or JPEG bytes of `img` (24-bit: no alpha to carry).
pub fn encode(img: &Image, fmt: Format) -> Result<Vec<u8>, String> {
    let f = wic()?;
    let src = source(&f, img)?;
    // SAFETY: WIC objects used in order on this thread; the stream grows in memory we free.
    unsafe {
        let conv = f.CreateFormatConverter().map_err(|e| e.message())?;
        conv.Initialize(
            &src,
            &GUID_WICPixelFormat24bppBGR,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .map_err(|e| e.message())?;
        let stream = CreateStreamOnHGlobal(Default::default(), true).map_err(|e| e.message())?;
        let container: GUID = match fmt {
            Format::Png => GUID_ContainerFormatPng,
            Format::Jpeg(_) => GUID_ContainerFormatJpeg,
        };
        let enc = f
            .CreateEncoder(&container, std::ptr::null())
            .map_err(|e| e.message())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| e.message())?;
        let mut frame: Option<IWICBitmapFrameEncode> = None;
        let mut bag: Option<IPropertyBag2> = None;
        enc.CreateNewFrame(&mut frame, &mut bag)
            .map_err(|e| e.message())?;
        let frame = frame.ok_or("encoder gave no frame")?;
        if let (Format::Jpeg(q), Some(b)) = (fmt, bag.as_ref()) {
            let mut name = crate::util::wide("ImageQuality");
            let opt = PROPBAG2 {
                pstrName: PWSTR(name.as_mut_ptr()),
                ..Default::default()
            };
            let val = VARIANT::from(f32::from(q.clamp(30, 100)) / 100.0);
            let _ = b.Write(1, &opt, &val);
        }
        frame.Initialize(bag.as_ref()).map_err(|e| e.message())?;
        frame.SetSize(img.w, img.h).map_err(|e| e.message())?;
        let mut pf = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut pf).map_err(|e| e.message())?;
        frame
            .WriteSource(&conv, std::ptr::null())
            .map_err(|e| e.message())?;
        frame.Commit().map_err(|e| e.message())?;
        enc.Commit().map_err(|e| e.message())?;
        read_stream(&stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A graphics-card app on a hidden desktop: Windows' title bar over a page nothing drew.
    #[test]
    fn a_title_bar_over_one_colour_is_a_blank_body() {
        let mut img = Image::new(400, 300);
        img.fill(Rect::new(0, 0, 400, 300), [255, 255, 255]);
        img.fill(Rect::new(0, 0, 400, 40), [240, 240, 240]);
        img.fill(Rect::new(8, 12, 120, 28), [20, 20, 20]);
        assert!(!img.blank(), "the title bar is drawn");
        assert!(img.blank_body());
        // one control in it, and it is a window with something to read
        img.fill(Rect::new(150, 150, 230, 174), [0, 120, 215]);
        assert!(!img.blank_body());
        // too small to judge
        let mut small = Image::new(300, 120);
        small.fill(Rect::new(0, 0, 300, 40), [240, 240, 240]);
        small.fill(Rect::new(0, 40, 300, 120), [255, 255, 255]);
        assert!(!small.blank_body());
    }

    #[test]
    fn a_picture_decodes_to_what_was_encoded_and_pastes_clipped() {
        crate::util::process_setup();
        let mut img = Image::new(40, 20);
        img.fill(Rect::new(0, 0, 40, 20), [10, 20, 30]);
        img.fill(Rect::new(20, 0, 40, 20), [200, 100, 50]);
        let back = decode(&encode(&img, Format::Png).unwrap()).unwrap();
        assert_eq!((back.w, back.h), (40, 20));
        assert_eq!(back.px, img.px, "PNG: the same pixels, opaque");
        let jpg = decode(&encode(&img, Format::Jpeg(90)).unwrap()).unwrap();
        assert_eq!((jpg.w, jpg.h), (40, 20));
        assert!(jpg.px[0].abs_diff(10) < 12 && jpg.px[39 * 4].abs_diff(200) < 12);
        assert!(decode(b"not a picture at all").is_err());
        assert!(decode(b"").is_err());
        // pasted over the corner: what falls outside is dropped
        let mut on = Image::new(30, 30);
        on.paste(&img, 20, 25);
        let at = |on: &Image, x: usize, y: usize| on.px[(y * 30 + x) * 4];
        assert_eq!((at(&on, 19, 25), at(&on, 20, 24)), (0, 0));
        assert_eq!((at(&on, 20, 25), at(&on, 29, 29)), (10, 10));
        on.paste(&img, -30, -10);
        assert_eq!(
            (at(&on, 0, 0), at(&on, 9, 9), at(&on, 10, 9), at(&on, 9, 10)),
            (200, 200, 0, 0)
        );
        on.paste(&img, 100, 100);
        on.paste(&img, -100, 0);
    }

    #[test]
    fn fit_shrinks_the_long_side_only() {
        assert_eq!(fit(3000, 1500, 1500), (1500, 750));
        assert_eq!(fit(800, 600, 1500), (800, 600));
    }

    /// A 1920 x 1080 window at the old default (long edge 1568) was 1568 x 882 = 1.38 MP: a model
    /// shrinks that to ~1.15 MP on its side, so `from_image` clicks at the far edge landed up
    /// to ~110 px off. The default now keeps BOTH limits.
    #[test]
    fn the_default_size_keeps_the_long_edge_and_the_area_a_model_takes() {
        let (w, h) = fit_model(1920, 1080);
        assert!(u64::from(w) * u64::from(h) <= MODEL_PIXELS, "{w}x{h}");
        assert!(w <= MODEL_EDGE && (1420..=1432).contains(&w), "{w}x{h}");
        assert!((f64::from(w) / f64::from(h) - 16.0 / 9.0).abs() < 0.01);
        // a long thin strip is held by the edge, not the area
        assert_eq!(fit_model(4000, 200), (1568, 78));
        // small pictures are never grown
        assert_eq!(fit_model(800, 600), (800, 600));
        assert_eq!(fit_model(1568, 700), (1568, 700));
        assert_eq!(tokens(1429, 804), 1532);
        assert!(tokens(w, h) <= 1534);
    }

    #[test]
    fn a_resized_window_is_letterboxed_into_the_first_frames_shape() {
        // the same shape fills the frame (even-sided rounding included)
        assert_eq!(letterbox(1281, 721, 1280, 720), Rect::new(0, 0, 1280, 720));
        // a window made taller: bars left and right, the picture's shape kept
        let r = letterbox(800, 800, 1280, 720);
        assert_eq!(r, Rect::new(280, 0, 1000, 720));
        // made wider: bars top and bottom
        let r = letterbox(2000, 500, 1280, 720);
        assert_eq!((r.w(), r.h(), r.t), (1280, 320, 200));
        crate::util::process_setup();
        let mut img = Image::new(100, 100);
        img.fill(Rect::new(0, 0, 100, 100), [255, 255, 255]);
        let out = boxed(&img, 200, 100).unwrap();
        let at = |x: usize, y: usize| out.px[(y * 200 + x) * 4];
        assert_eq!((at(10, 50), at(100, 50), at(190, 50)), (0, 255, 0));
    }

    #[test]
    fn a_window_picture_is_cut_to_its_visible_frame_only_when_it_is_the_whole_rect() {
        let whole = Rect::new(93, 0, 1107, 807); // 7 px invisible borders left, right, bottom
        let frame = Rect::new(100, 0, 1100, 800);
        let img = Image::new(1014, 807);
        let cut = cut_to_frame(img, whole, frame);
        assert_eq!((cut.w, cut.h), (1000, 800));
        // already the frame's size (Windows gave the visible part): left as it is
        let img = Image::new(1000, 800);
        let same = cut_to_frame(img, whole, frame);
        assert_eq!((same.w, same.h), (1000, 800));
    }

    #[test]
    fn the_client_area_decides_black_and_blank_not_a_fixed_title_bar() {
        // a 200% title bar: 62 px. Below it a black page; the fixed 48 px crop takes 14 px of
        // the lit bar for the page and calls it drawn
        let mut img = Image::new(842, 793);
        img.fill(Rect::new(0, 0, 842, 62), [150, 110, 200]);
        assert!(!img.black_body(), "the fixed crop sees the bar");
        assert!(img.black_body_in(Some(Rect::new(0, 62, 842, 793))));
        // blank: one colour under a tall bar
        let mut img = Image::new(842, 793);
        img.fill(Rect::new(0, 0, 842, 793), [255, 255, 255]);
        img.fill(Rect::new(0, 0, 842, 90), [240, 240, 240]);
        img.fill(Rect::new(8, 82, 200, 88), [20, 20, 20]);
        assert!(!img.blank_body(), "the fixed crop sees the bar's text");
        assert!(img.blank_body_in(Some(Rect::new(0, 90, 842, 793))));
        // a client rect with nothing in it falls back to the fixed crop
        assert!(!img.blank_body_in(Some(Rect::new(0, 0, 3, 3))));
    }

    #[test]
    fn png_and_jpeg_round_trip_headers() {
        crate::util::process_setup();
        let mut img = Image::new(64, 32);
        img.fill(Rect::new(0, 0, 32, 32), [0, 0, 255]);
        let png = encode(&img, Format::Png).unwrap();
        assert_eq!(&png[..4], b"\x89PNG");
        let jpg = encode(&img, Format::Jpeg(85)).unwrap();
        assert_eq!(&jpg[..2], b"\xFF\xD8");
        let half = resize(&img, 32, 16).unwrap();
        assert_eq!((half.w, half.h), (32, 16));
        // left half red (BGR 0,0,255), right half black
        assert!(half.px[2] > 200 && half.px[(31 * 4) + 2] < 40);
    }

    #[test]
    fn black_is_not_just_blank() {
        let mut img = Image::new(100, 100);
        assert!(img.black());
        img.fill(Rect::new(0, 0, 100, 100), [255, 255, 255]);
        assert!(img.blank() && !img.black());
        img.fill(Rect::new(0, 0, 100, 100), [0, 0, 0]);
        img.fill(Rect::new(0, 0, 10, 100), [90, 90, 90]);
        assert!(!img.black());
    }

    #[test]
    fn a_lit_title_bar_over_a_black_page_is_black() {
        // what a browser's window gives on a hidden desktop: the frame drawn, the page not
        let mut img = Image::new(842, 793);
        img.fill(Rect::new(0, 0, 842, 31), [150, 110, 200]);
        assert!(!img.black(), "the whole picture has a lit bar");
        assert!(img.black_body());
        // a page with something on it is not
        img.fill(Rect::new(100, 300, 400, 500), [10, 122, 112]);
        assert!(!img.black_body());
        // nor is a dark window with one short line of text (a console at its prompt)
        let mut console = Image::new(842, 793);
        console.fill(Rect::new(0, 0, 842, 31), [40, 40, 40]);
        console.fill(Rect::new(8, 60, 40, 62), [204, 204, 204]);
        assert!(!console.black_body());
        // a small window is judged whole
        let mut small = Image::new(200, 80);
        small.fill(Rect::new(0, 0, 200, 30), [200, 200, 200]);
        assert!(!small.black_body());
    }

    #[test]
    fn blank_sees_one_colour() {
        let mut img = Image::new(100, 100);
        assert!(img.blank());
        img.fill(Rect::new(0, 0, 50, 100), [200, 200, 200]);
        assert!(!img.blank());
    }

    #[test]
    fn the_screen_can_be_copied() {
        crate::util::process_setup();
        if crate::win::session_locked() {
            return; // locked or a saver up: Windows gives no desktop to copy (the tool says so)
        }
        let got = grab_screen(Rect::xywh(0, 0, 64, 48));
        if got.is_err() && crate::win::remote_session() {
            return; // a Remote Desktop client not drawing the session: refused (lockstate::RDP_MINIMIZED)
        }
        let img = got.unwrap();
        assert_eq!((img.w, img.h, img.px.len()), (64, 48, 64 * 48 * 4));
    }
}
