use crate::image::Image;
#[cfg(any(windows, target_os = "macos"))]
use std::ffi::c_void;
#[cfg(windows)]
const GGO_GRAY8_BITMAP: u32 = 6;
#[cfg(windows)]
type H = *mut c_void;
#[cfg(windows)]
#[repr(C)]
struct Glyph {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    advance: i16,
    dy: i16,
}
#[cfg(windows)]
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(h: H) -> H;
    fn CreateFontW(
        height: i32,
        width: i32,
        esc: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> H;
    fn SelectObject(dc: H, obj: H) -> H;
    fn DeleteObject(h: H) -> i32;
    fn DeleteDC(h: H) -> i32;
    fn GetGlyphOutlineW(
        dc: H,
        c: u32,
        format: u32,
        metrics: *mut Glyph,
        size: u32,
        data: *mut c_void,
        mat: *const u32,
    ) -> u32;
}
#[cfg(target_os = "macos")]
mod mac_text {
    use super::*;
    type CFRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFBooleanTrue: CFRef;
        fn CFStringCreateWithBytes(
            alloc: CFRef,
            bytes: *const u8,
            len: isize,
            encoding: u32,
            external: u8,
        ) -> CFRef;
        fn CFDictionaryCreate(
            alloc: CFRef,
            keys: *const CFRef,
            values: *const CFRef,
            count: isize,
            key_cb: CFRef,
            val_cb: CFRef,
        ) -> CFRef;
        fn CFAttributedStringCreate(alloc: CFRef, s: CFRef, attrs: CFRef) -> CFRef;
        fn CFRelease(obj: CFRef);
    }
    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        static kCTFontAttributeName: CFRef;
        static kCTForegroundColorFromContextAttributeName: CFRef;
        fn CTFontCreateWithName(name: CFRef, size: f64, matrix: CFRef) -> CFRef;
        fn CTLineCreateWithAttributedString(attr: CFRef) -> CFRef;
        fn CTLineGetTypographicBounds(
            line: CFRef,
            ascent: *mut f64,
            descent: *mut f64,
            leading: *mut f64,
        ) -> f64;
        fn CTLineDraw(line: CFRef, ctx: CFRef);
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateDeviceGray() -> CFRef;
        fn CGColorSpaceRelease(cs: CFRef);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: CFRef,
            bitmap_info: u32,
        ) -> CFRef;
        fn CGContextRelease(ctx: CFRef);
        fn CGContextSetGrayFillColor(ctx: CFRef, gray: f64, alpha: f64);
        fn CGContextSetShouldAntialias(ctx: CFRef, enable: bool);
        fn CGContextSetTextPosition(ctx: CFRef, x: f64, y: f64);
    }
    pub fn rasterize(s: &str, height: usize) -> Line {
        let mut out = Line {
            width: 0,
            height: height as i32,
            glyphs: Vec::new(),
        };
        if s.is_empty() {
            return out;
        }
        unsafe {
            let fname_bytes = b"AppleSDGothicNeo-SemiBold";
            let fname = CFStringCreateWithBytes(
                std::ptr::null(),
                fname_bytes.as_ptr(),
                fname_bytes.len() as isize,
                UTF8,
                0,
            );
            if fname.is_null() {
                return out;
            }
            let font = CTFontCreateWithName(fname, height as f64, std::ptr::null());
            CFRelease(fname);
            if font.is_null() {
                return out;
            }
            let text_cf =
                CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, UTF8, 0);
            if text_cf.is_null() {
                CFRelease(font);
                return out;
            }
            let keys = [
                kCTFontAttributeName,
                kCTForegroundColorFromContextAttributeName,
            ];
            let vals = [font, kCFBooleanTrue];
            let attrs = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                vals.as_ptr(),
                2,
                std::ptr::null(),
                std::ptr::null(),
            );
            let attr_str = if !attrs.is_null() {
                CFAttributedStringCreate(std::ptr::null(), text_cf, attrs)
            } else {
                std::ptr::null()
            };
            let ct_line = if !attr_str.is_null() {
                CTLineCreateWithAttributedString(attr_str)
            } else {
                std::ptr::null()
            };
            if !ct_line.is_null() {
                let (mut ascent, mut descent, mut leading) = (0.0f64, 0.0f64, 0.0f64);
                let w_f =
                    CTLineGetTypographicBounds(ct_line, &mut ascent, &mut descent, &mut leading);
                let w = (w_f.ceil().max(1.0) as usize).min(4096);
                let h = ((ascent + descent).ceil().max(height as f64) as usize).min(512);
                let stride = w.next_multiple_of(4);
                let mut raw = vec![0u8; stride * h];
                let cs = CGColorSpaceCreateDeviceGray();
                if !cs.is_null() {
                    let ctx =
                        CGBitmapContextCreate(raw.as_mut_ptr().cast(), w, h, 8, stride, cs, 0);
                    if !ctx.is_null() {
                        CGContextSetShouldAntialias(ctx, true);
                        CGContextSetGrayFillColor(ctx, 1.0, 1.0);
                        CGContextSetTextPosition(ctx, 0.0, descent.ceil());
                        CTLineDraw(ct_line, ctx);
                        CGContextRelease(ctx);
                        // CoreGraphics gray buffer is 0..=255; convert to 0..=64 coverage.
                        for b in &mut raw {
                            *b = ((*b as u16 * 64 + 127) / 255) as u8;
                        }
                        out.width = w as i32;
                        out.glyphs.push(Bitmap {
                            x: 0,
                            y: 0,
                            width: w,
                            height: h,
                            bits: raw,
                        });
                    }
                    CGColorSpaceRelease(cs);
                }
                CFRelease(ct_line);
            }
            if !attr_str.is_null() {
                CFRelease(attr_str);
            }
            if !attrs.is_null() {
                CFRelease(attrs);
            }
            CFRelease(text_cf);
            CFRelease(font);
        }
        out
    }
}
#[cfg(all(unix, not(target_os = "macos")))]
mod unix_text {
    use super::*;
    pub fn rasterize(s: &str, height: usize) -> Line {
        let mut out = Line {
            width: 0,
            height: height as i32,
            glyphs: Vec::new(),
        };
        let cw = ((height * 3) / 5).max(4);
        let step = cw + (height / 8).max(1);
        let mut pen = 0i32;
        for c in s.chars() {
            if !c.is_whitespace() {
                let stride = cw.next_multiple_of(4);
                let mut bits = vec![0u8; stride * height];
                let h0 = height / 6;
                let h1 = height.saturating_sub(height / 6).max(h0 + 1);
                for row in h0..h1 {
                    for col in 1..cw.saturating_sub(1).max(2) {
                        let edge = row == h0 || row + 1 == h1 || col == 1 || col + 2 == cw;
                        bits[row * stride + col] = if edge { 32 } else { 56 };
                    }
                }
                out.glyphs.push(Bitmap {
                    x: pen,
                    y: 0,
                    width: cw,
                    height,
                    bits,
                });
            }
            pen += step as i32;
        }
        out.width = pen;
        out
    }
}
pub fn draw(img: &mut Image, x: usize, y: usize, s: &str) {
    sized(img, x, y, s, 14)
}
pub fn sized(img: &mut Image, x: usize, y: usize, s: &str, height: usize) {
    Line::new(s, height).paint(img, x as i32, y as i32, 1., [250; 3]);
}
struct Bitmap {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    bits: Vec<u8>,
}
struct Line {
    width: i32,
    height: i32,
    glyphs: Vec<Bitmap>,
}
impl Line {
    fn new(s: &str, height: usize) -> Self {
        #[cfg(target_os = "macos")]
        {
            mac_text::rasterize(s, height)
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            unix_text::rasterize(s, height)
        }
        #[cfg(windows)]
        {
            let mut line = Self {
                width: 0,
                height: height as i32,
                glyphs: Vec::new(),
            };
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                if dc.is_null() {
                    return line;
                }
                let font = CreateFontW(
                    -(height as i32),
                    0,
                    0,
                    0,
                    600,
                    0,
                    0,
                    0,
                    1,
                    0,
                    0,
                    4,
                    0,
                    "Malgun Gothic\0"
                        .encode_utf16()
                        .collect::<Vec<_>>()
                        .as_ptr(),
                );
                if font.is_null() {
                    DeleteDC(dc);
                    return line;
                }
                let old = SelectObject(dc, font);
                let identity = [65536, 0, 0, 65536];
                let mut pen = 0;
                for c in s.chars() {
                    let mut g: Glyph = std::mem::zeroed();
                    let n = GetGlyphOutlineW(
                        dc,
                        c as u32,
                        GGO_GRAY8_BITMAP,
                        &mut g,
                        0,
                        std::ptr::null_mut(),
                        identity.as_ptr(),
                    );
                    if n == u32::MAX || n > 1024 * 1024 {
                        continue;
                    }
                    let mut bits = vec![0u8; n as usize];
                    if n > 0
                        && GetGlyphOutlineW(
                            dc,
                            c as u32,
                            GGO_GRAY8_BITMAP,
                            &mut g,
                            n,
                            bits.as_mut_ptr().cast(),
                            identity.as_ptr(),
                        ) != u32::MAX
                    {
                        line.glyphs.push(Bitmap {
                            x: pen + g.x,
                            y: height as i32 - 1 - g.y,
                            width: g.width as usize,
                            height: g.height as usize,
                            bits,
                        });
                    }
                    pen += i32::from(g.advance);
                }
                line.width = pen;
                SelectObject(dc, old);
                DeleteObject(font);
                DeleteDC(dc);
            }
            line
        }
    }
    fn paint(&self, img: &mut Image, x: i32, y: i32, opacity: f64, color: [u8; 3]) {
        for glyph in &self.glyphs {
            for row in 0..glyph.height {
                for col in 0..glyph.width {
                    let coverage =
                        glyph.bits[row * glyph.width.next_multiple_of(4) + col] as f64 / 64.;
                    if coverage > 0. {
                        blend(
                            img,
                            x + glyph.x + col as i32,
                            y + glyph.y + row as i32,
                            color,
                            coverage.min(1.) * opacity,
                        );
                    }
                }
            }
        }
    }
}
fn blend(img: &mut Image, x: i32, y: i32, color: [u8; 3], alpha: f64) {
    if x < 0 || y < 0 || x >= img.w as i32 || y >= img.h as i32 {
        return;
    }
    let i = 3 * (y as usize * img.w + x as usize);
    crate::material::over(&mut img.rgb[i..i + 3], color, alpha);
}
pub struct Chapter {
    start: f64,
    end: f64,
    fade: f64,
    left: bool,
    top: bool,
    lines: Vec<Line>,
}
impl Chapter {
    pub fn new(j: &crate::json::J, remaining: &mut usize) -> crate::R<Self> {
        let start = j["t0"].f()?;
        let end = j["t1"].f()?;
        let fade = j["fade_s"].opt_f(0.15)?;
        let size = j["size"].opt_u(24)?;
        if start < 0. || end <= start || fade < 0. || !(1..=256).contains(&size) {
            return crate::fail("invalid chapter times or size");
        }
        let position = j["position"].s().unwrap_or("bottom-center");
        let mut lines = Vec::new();
        for (text, height) in std::iter::once((j["text"].s()?, size))
            .chain(j["subtitle"].s().ok().map(|s| (s, (size * 3 / 4).max(1))))
        {
            let estimate = text.chars().count().saturating_mul(
                height.next_multiple_of(4) * height + std::mem::size_of::<Bitmap>(),
            );
            if estimate > *remaining {
                return crate::fail("chapter glyphs exceed shot memory budget");
            }
            let line = Line::new(text, height);
            let bytes = line.glyphs.iter().map(|g| g.bits.capacity()).sum::<usize>()
                + line.glyphs.capacity() * std::mem::size_of::<Bitmap>();
            *remaining = remaining
                .checked_sub(bytes)
                .ok_or("chapter glyphs exceed shot memory budget")?;
            lines.push(line);
        }
        Ok(Self {
            start,
            end,
            fade,
            left: position.ends_with("left"),
            top: position.starts_with("top"),
            lines,
        })
    }
    pub fn paint(&self, img: &mut Image, t: f64, alpha_mask: bool) {
        if t < self.start || t > self.end {
            return;
        }
        let a = if self.fade == 0. {
            1.
        } else {
            crate::timeline::smoothstep(
                ((t - self.start).min(self.end - t) / self.fade).clamp(0., 1.),
            )
        };
        if a <= 0. {
            return;
        }
        let pad = (self.lines[0].height / 4).max(2);
        let w = self.lines.iter().map(|l| l.width).max().unwrap() + 2 * pad;
        let h = self.lines.iter().map(|l| l.height).sum::<i32>() + 2 * pad;
        let x = if self.left {
            pad
        } else {
            (img.w as i32 - w) / 2
        };
        let y = if self.top {
            pad
        } else {
            img.h as i32 - h - pad
        };
        for yy in y.max(0)..(y + h).min(img.h as i32) {
            for xx in x.max(0)..(x + w).min(img.w as i32) {
                let dx = (pad - (xx - x).min(x + w - 1 - xx)).max(0);
                let dy = (pad - (yy - y).min(y + h - 1 - yy)).max(0);
                if dx * dx + dy * dy <= pad * pad {
                    blend(
                        img,
                        xx,
                        yy,
                        if alpha_mask { [255; 3] } else { [15, 18, 22] },
                        0.72 * a,
                    );
                }
            }
        }
        let mut yy = y + pad;
        for line in &self.lines {
            line.paint(
                img,
                if self.left {
                    x + pad
                } else {
                    x + (w - line.width) / 2
                },
                yy,
                a,
                if alpha_mask { [255; 3] } else { [250; 3] },
            );
            yy += line.height;
        }
    }
}

impl Image {
    pub fn label(&mut self, x: usize, y: usize, s: &str) {
        if !s.is_ascii() {
            draw(self, x, y, s);
            return;
        }
        const LETTERS: [&str; 38] = [
            "0e111f1111",
            "1e111e111e",
            "0f1010100f",
            "1e1111111e",
            "1f101e101f",
            "1f101e1010",
            "0f1013110f",
            "11111f1111",
            "0e0404040e",
            "070202120c",
            "11121c1211",
            "101010101f",
            "111b151111",
            "1119151311",
            "0e1111110e",
            "1e111e1010",
            "0e1111150f",
            "1e111e1211",
            "0f100e011e",
            "1f04040404",
            "111111110e",
            "1111110a04",
            "1111151b11",
            "110a040a11",
            "110a040404",
            "1f0204081f",
            "0e1315110e",
            "040c04040e",
            "0e1102041f",
            "1e010e011e",
            "02060a1f02",
            "1f101e011e",
            "0e101e110e",
            "1f01020408",
            "0e110e110e",
            "0e110f010e",
            "00001f0000",
            "0000000004",
        ];
        for (i, c) in s.to_ascii_uppercase().bytes().enumerate() {
            let x = x + i * 6;
            if x + 5 >= self.w {
                break;
            }
            let k = match c {
                b'A'..=b'Z' => (c - b'A') as usize,
                b'0'..=b'9' => 26 + (c - b'0') as usize,
                b'-' | b'_' => 36,
                b'.' => 37,
                _ => continue,
            };
            for row in 0..5 {
                let bits = u8::from_str_radix(&LETTERS[k][row * 2..row * 2 + 2], 16).unwrap();
                for col in 0..5 {
                    if bits & (1 << (4 - col)) != 0 {
                        self.put((x + col) as i32, (y + row) as i32, [246, 247, 249])
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn korean_glyphs_have_partial_coverage() {
        let l = Line::new("한글 A", 24);
        assert!(l.width > 24);
        assert!(
            l.glyphs
                .iter()
                .any(|g| g.bits.iter().any(|b| (1..64).contains(b)))
        );
    }
}
