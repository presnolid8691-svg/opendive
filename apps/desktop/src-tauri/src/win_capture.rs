//! MSS-style screen copy from the composed desktop, cropped to the foreground.
use super::Desktop;
use base64::{engine::general_purpose::STANDARD, Engine};
use opendive_core::os_traits::*;
use windows::Win32::Graphics::Gdi::*;

impl Screen for Desktop {
    fn capture(&self, b: Rect) -> Result<String> {
        let (w, h) = (b.w, b.h);
        if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 34_000_000 {
            return Err(Error::Capture);
        }
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err(Error::Capture);
            }
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, w, h);
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut rows = 0;
            if !memory.is_invalid() && !bitmap.is_invalid() {
                let old = SelectObject(memory, bitmap.into());
                if !old.is_invalid() {
                    let copied = BitBlt(
                        memory,
                        0,
                        0,
                        w,
                        h,
                        Some(screen),
                        b.x,
                        b.y,
                        SRCCOPY | CAPTUREBLT,
                    );
                    let _ = SelectObject(memory, old);
                    if copied.is_ok() {
                        rows = GetDIBits(
                            memory,
                            bitmap,
                            0,
                            h as u32,
                            Some(pixels.as_mut_ptr().cast()),
                            &mut info,
                            DIB_RGB_COLORS,
                        );
                    }
                }
            }
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            if rows != h {
                return Err(Error::Capture);
            }
        }
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        let mut data = Vec::new();
        let mut png = png::Encoder::new(&mut data, w as u32, h as u32);
        png.set_color(png::ColorType::Rgba);
        png.set_compression(png::Compression::Fast);
        png.write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .map_err(|_| Error::Capture)?;
        Ok(STANDARD.encode(data))
    }
}
