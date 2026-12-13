//! A window's picture as Windows composes it (Windows.Graphics.Capture): what PrintWindow can't
//! give - OpenGL, Vulkan and DirectX content (slicers, CAD, games). A Qt + desktop OpenGL
//! slicer is a white page through PrintWindow with every flag, on the hidden
//! desktop and on the owner's own.
//!
//! The window must be composed: on the desktop that is shown (a covered window and a ghost one
//! count, a minimized one and one on a hidden desktop don't). One frame is taken and the session
//! closed; no border is drawn round the window and the pointer is left out.

use crate::capture::Image;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

fn why(what: &str, e: windows::core::Error) -> String {
    format!("{what}: {}", e.message())
}

/// One frame of window `h`, the whole window as composed (its frame included), BGRA.
pub fn grab(h: HWND, wait: std::time::Duration) -> Result<Image, String> {
    // SAFETY: COM and WinRT objects owned here and released on return; the mapped texture is
    // read inside its Map / Unmap pair, row by row within RowPitch.
    unsafe {
        let (mut device, mut context) = (None::<ID3D11Device>, None::<ID3D11DeviceContext>);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| why("no Direct3D device", e))?;
        let (device, context) = (
            device.ok_or("no Direct3D device")?,
            context.ok_or("no Direct3D context")?,
        );
        let dxgi: IDXGIDevice = device.cast().map_err(|e| why("DXGI", e))?;
        let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
            .and_then(|i| i.cast())
            .map_err(|e| why("WinRT device", e))?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| why("Windows.Graphics.Capture", e))?;
        let item: GraphicsCaptureItem = interop
            .CreateForWindow(h)
            .map_err(|e| why("the window can't be captured", e))?;
        let size = item.Size().map_err(|e| why("its size", e))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err("the window has no size".into());
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            1,
            size,
        )
        .map_err(|e| why("frame pool", e))?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| why("capture session", e))?;
        // no yellow border round the window, no pointer in the picture (older Windows: ignored)
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture().map_err(|e| why("capture", e))?;
        let end = std::time::Instant::now() + wait;
        let frame = loop {
            if let Ok(f) = pool.TryGetNextFrame() {
                break Some(f);
            }
            if std::time::Instant::now() >= end {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let out = (|| {
            let frame = frame
                .ok_or("Windows gave no frame (a minimized window, or one that is not composed)")?;
            let tex: ID3D11Texture2D = frame
                .Surface()
                .and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>())
                .and_then(|a| a.GetInterface())
                .map_err(|e| why("the frame", e))?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None::<ID3D11Texture2D>;
            device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .map_err(|e| why("staging texture", e))?;
            let staging = staging.ok_or("staging texture")?;
            context.CopyResource(&staging, &tex);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .map_err(|e| why("reading the frame", e))?;
            let content = frame.ContentSize().unwrap_or(size);
            let (w, hh) = (
                (content.Width.max(1) as u32).min(desc.Width),
                (content.Height.max(1) as u32).min(desc.Height),
            );
            let mut img = Image::new(w, hh);
            for y in 0..hh as usize {
                let row = std::slice::from_raw_parts(
                    (map.pData as *const u8).add(y * map.RowPitch as usize),
                    w as usize * 4,
                );
                img.px[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(row);
            }
            context.Unmap(&staging, 0);
            let _ = frame.Close();
            for p in img.px.as_chunks_mut::<4>().0 {
                p[3] = 255;
            }
            Ok::<Image, String>(img)
        })();
        let _ = session.Close();
        let _ = pool.Close();
        out
    }
}

#[cfg(test)]
mod tests {
    /// What Windows' capture of a window covers against the window's rect and its visible
    /// frame: `CLIPPY_WGC_WINDOW=0x1A2B cargo test -p clippy-desktop wgc_covers -- --ignored
    /// --nocapture` (a ghost app's window: composed, shown nowhere).
    #[test]
    #[ignore]
    fn wgc_covers() {
        let Some(h) = std::env::var("CLIPPY_WGC_WINDOW")
            .ok()
            .and_then(|s| crate::win::parse_hwnd(&s))
        else {
            return;
        };
        crate::util::process_setup();
        let hw = windows::Win32::Foundation::HWND(h as *mut _);
        let img = super::grab(hw, std::time::Duration::from_secs(3)).unwrap();
        let whole = crate::capture::window_rect(hw).unwrap();
        let frame = crate::win::frame_of(hw);
        println!(
            "capture {}x{}; window rect {} ; visible frame {}",
            img.w,
            img.h,
            whole.short(),
            frame.short()
        );
        // the left column inside the border: transparent (black) where the border is
        let col = |x: u32| {
            (0..img.h)
                .map(|y| {
                    let i = ((y * img.w + x) * 4) as usize;
                    u32::from(img.px[i]) + u32::from(img.px[i + 1]) + u32::from(img.px[i + 2])
                })
                .sum::<u32>()
                / img.h.max(1)
        };
        println!(
            "mean brightness of columns 0, 3, 6, 7, 10: {} {} {} {} {}",
            col(0),
            col(3),
            col(6),
            col(7),
            col(10)
        );
    }
}
