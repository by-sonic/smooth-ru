//! Emoji as pictures. Windows builds each of them out of dozens of shapes with gradients every time it draws one, some 3 ms, so a
//! page full of them would take a third of a second for every frame.
use crate::image::Pixels;
use std::cell::RefCell;
use windows::core::{w, Result};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

/// Everything for one height of letters. Making it takes longer than drawing.
struct Desk {
    size: f32,
    n: u32,
    on: IWICBitmap,
    to: ID2D1RenderTarget,
    font: IDWriteTextFormat,
    ink: ID2D1SolidColorBrush,
}
thread_local!(static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) });

fn desk(size: f32) -> Result<Desk> {
    let n = side(size);
    unsafe {
        let d2d: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let on = wic.CreateBitmap(n, n, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let to = d2d.CreateWicBitmapRenderTarget(&on, &how)?;
        to.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let font = dwrite.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!(""))?;
        font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ink = to.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }, None)?;
        Ok(Desk { size, n, on, to, font, ink })
    }
}
/// The side of the picture for letters `size` pixels high.
pub fn side(size: f32) -> u32 {
    (size * 1.5).ceil() as u32
}
/// Slow; `size` is the height of the letters in pixels. The emoji is in the middle of a square.
pub fn draw(sign: &str, size: f32) -> Option<Pixels> {
    DESK.with_borrow_mut(|d| {
        if d.as_ref().is_none_or(|d| d.size != size) {
            *d = desk(size).ok();
        }
        let out = paint(d.as_ref()?, sign).ok();
        if out.is_none() {
            // A new one next time.
            *d = None;
        }
        out
    })
}
fn paint(d: &Desk, sign: &str) -> Result<Pixels> {
    // Room on all sides, so that a wide one is not wrapped or pushed off the middle.
    let room = D2D_RECT_F { left: -d.size, top: -d.size, right: d.n as f32 + d.size, bottom: d.n as f32 + d.size };
    let mut bgra = vec![0u8; (d.n * d.n * 4) as usize];
    unsafe {
        d.to.BeginDraw();
        d.to.Clear(None);
        d.to.DrawText(&sign.encode_utf16().collect::<Vec<_>>(), &d.font, &room, &d.ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        d.to.EndDraw(None, None)?;
        d.on.CopyPixels(std::ptr::null(), d.n * 4, &mut bgra)?;
    }
    Ok(Pixels { w: d.n, h: d.n, bgra })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_emoji_is_in_colour_and_whole() {
        crate::util::keep_objects();
        for (sign, size) in [("❤️", 27.0), ("🚀", 40.5), ("🧑🏽‍💻", 54.0), ("👨‍👩‍👧‍👦", 27.0)] {
            let p = draw(sign, size).unwrap();
            let at = |x: u32, y: u32| &p.bgra[((y * p.w + x) * 4) as usize..][..4];
            assert_eq!((p.w, p.h), (side(size), side(size)));
            let colour = p.bgra.chunks(4).any(|q| q[3] == 255 && q[0].max(q[1]).max(q[2]) - q[0].min(q[1]).min(q[2]) > 60);
            assert!(colour, "{sign} is not a black and white sign");
            // Nothing is cut off, and it is in the middle.
            assert!((0..p.w).all(|i| [at(i, 0), at(i, p.h - 1), at(0, i), at(p.w - 1, i)].iter().all(|q| q[3] == 0)), "{sign} touches the edge");
            let there: Vec<(u32, u32)> = (0..p.h).flat_map(|y| (0..p.w).map(move |x| (x, y))).filter(|q| at(q.0, q.1)[3] > 40).collect();
            let mid = |v: Vec<u32>| (v.iter().min().unwrap() + v.iter().max().unwrap()) as f32 / 2.0;
            let off = |v| (mid(v) + 0.5 - p.w as f32 / 2.0).abs() / p.w as f32;
            assert!(off(there.iter().map(|q| q.0).collect()) < 0.08 && off(there.iter().map(|q| q.1).collect()) < 0.12, "{sign} is not in the middle");
        }
    }
    #[test]
    #[ignore = "measures how long all of them take"]
    fn how_long_they_take() {
        crate::util::keep_objects();
        let all: Vec<&str> = smooth_core::emoji::parts().iter().flat_map(|p| &p.all).map(|e| e.sign).collect();
        for size in [27.0, 54.0] {
            let t = std::time::Instant::now();
            draw("😀", size);
            let first = t.elapsed();
            let t = std::time::Instant::now();
            let n = all.iter().filter_map(|s| draw(s, size)).count();
            println!("{size}: first {first:?}, {n} in {:?}", t.elapsed());
        }
    }
}
