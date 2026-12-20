//! Owned memory DCs keep painting and capture independent. All GDI handles
//! stay on the thread that created them and are deselected before deletion.
mod toggle;
use super::{Action, View};
use crate::chess::{PIECES, square};
use anyhow::{Result, ensure};
use std::ptr::null_mut;
use windows_sys::{
    Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::*,
    },
    core::w,
};

pub(super) struct Bitmap {
    pub dc: HDC,
    pub w: i32,
    pub h: i32,
    bits: *mut [u8; 4],
    pub(super) bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Bitmap {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        ensure!(w > 0 && h > 0, "Invalid bitmap dimensions");
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            ensure!(!dc.is_null(), "Could not create a drawing context");
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                anyhow::bail!("Could not allocate screen bitmap");
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(Self {
                dc,
                w,
                h,
                bits: bits.cast(),
                bitmap,
                old,
            })
        }
    }
    pub fn pixels(&mut self) -> &mut [[u8; 4]] {
        // Top-down, 32 bits per pixel. Callers flush pending GDI writes
        // before reading and hold unique access until the next GDI call.
        unsafe { std::slice::from_raw_parts_mut(self.bits, self.w as usize * self.h as usize) }
    }
    fn png(data: &[u8], side: u32) -> Result<Self> {
        let mut image = image::load_from_memory(data)?.into_rgba8();
        for p in image.pixels_mut() {
            p.0.swap(0, 2);
            for c in 0..3 {
                p[c] = ((p[c] as u32 * p[3] as u32 + 127) / 255) as u8;
            }
        }
        let image =
            image::imageops::resize(&image, side, side, image::imageops::FilterType::Triangle);
        let mut dib = Self::new(side as _, side as _)?;
        dib.pixels()
            .as_flattened_mut()
            .copy_from_slice(image.as_raw());
        Ok(dib)
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
pub(super) struct Art {
    logo: Bitmap,
    pieces: Vec<Bitmap>,
    toggle: toggle::Toggle,
}
impl Art {
    pub fn draw_toggle(&self, canvas: &mut Bitmap, view: &View) -> RECT {
        self.toggle.paint(canvas, view)
    }

    pub fn load(scale: f32) -> Result<Self> {
        macro_rules! pieces{($($key:literal),*)=>{vec![$(Bitmap::png(include_bytes!(concat!("../../assets/pieces/neo/",$key,".png")),(31.*scale).round() as u32)?),*]}}
        Ok(Self {
            toggle: toggle::Toggle::new(scale)?,
            logo: Bitmap::png(
                include_bytes!("../../assets/branding/logo.png"),
                (38. * scale).round() as u32,
            )?,
            pieces: pieces!(
                "wp", "wn", "wb", "wr", "wq", "wk", "bp", "bn", "bb", "br", "bq", "bk"
            ),
        })
    }
}

const fn rgb(hex: u32) -> u32 {
    hex.swap_bytes() >> 8
}
const BG: u32 = rgb(0x14181e);
const SURFACE: u32 = rgb(0x1e232b);
const BORDER: u32 = rgb(0x2f3640);
const TEXT: u32 = rgb(0xedf1f6);
const MUTED: u32 = rgb(0x949fae);
const MINT: u32 = rgb(0x9de7ca);
const COLORS: [u32; 2] = [rgb(0x41b5ff), rgb(0xffaa39)];
pub(super) const KEY: u32 = rgb(0xff00ff);

struct Canvas {
    dc: HDC,
    scale: f32,
}
impl Canvas {
    fn px(&self, x: i32) -> i32 {
        (x as f32 * self.scale).round() as i32
    }
    fn rect(&self, [x, y, w, h]: [i32; 4]) -> RECT {
        RECT {
            left: self.px(x),
            top: self.px(y),
            right: self.px(x + w),
            bottom: self.px(y + h),
        }
    }
    fn fill(&self, box_: [i32; 4], color: u32) {
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &self.rect(box_), brush);
            DeleteObject(brush);
        }
    }
    fn shape(&self, fill: u32, border: u32, width: i32, paint: impl FnOnce()) {
        unsafe {
            let brush = CreateSolidBrush(fill);
            let pen = CreatePen(PS_SOLID, width, border);
            let old_brush = SelectObject(self.dc, brush);
            let old_pen = SelectObject(self.dc, pen);
            paint();
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_brush);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }
    fn rounded(&self, b: [i32; 4], r: i32, color: u32, border: u32) {
        let rect = self.rect(b);
        let d = self.px(r * 2);
        self.shape(color, border, 1, || unsafe {
            RoundRect(self.dc, rect.left, rect.top, rect.right, rect.bottom, d, d);
        });
    }
    fn text(&self, b: [i32; 4], s: &str, size: i32, color: u32, bold: bool, center: bool) {
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let flags = DT_SINGLELINE
            | DT_VCENTER
            | DT_NOPREFIX
            | DT_END_ELLIPSIS
            | if center { DT_CENTER } else { DT_LEFT };
        unsafe {
            let font = CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                if bold { 700 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                0,
                0,
                CLEARTYPE_QUALITY as _,
                0,
                w!("Segoe UI"),
            );
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color);
            DrawTextW(
                self.dc,
                utf16.as_ptr(),
                utf16.len() as _,
                &mut self.rect(b),
                flags,
            );
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }
    fn image(&self, src: &Bitmap, x: i32, y: i32, w: i32, h: i32) {
        unsafe {
            AlphaBlend(
                self.dc,
                x,
                y,
                w,
                h,
                src.dc,
                0,
                0,
                src.w,
                src.h,
                BLENDFUNCTION {
                    BlendOp: 0,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as _,
                },
            );
        }
    }
}

fn center(sq: &[u8], white_below: bool, w: i32, h: i32) -> (f32, f32) {
    let mut i = square(sq).unwrap();
    if !white_below {
        i = 63 - i;
    }
    (
        ((i % 8) as f32 + 0.5) * w as f32 / 8.,
        ((i / 8) as f32 + 0.5) * h as f32 / 8.,
    )
}
fn moves(dc: HDC, view: &View, x: i32, y: i32, w: i32, h: i32) {
    let Some(f) = view.frame.filter(|f| f.reliable) else {
        return;
    };
    let c = Canvas { dc, scale: 1. };
    for (side, color) in COLORS.into_iter().enumerate() {
        let Some(m) = view.results[side].as_ref().and_then(|a| a.uci.as_deref()) else {
            continue;
        };
        if !f.position.legal(m, side == 0) {
            continue;
        }
        let (a, b) = center(&m.as_bytes()[..2], f.white_below, w, h);
        let (u, v) = center(&m.as_bytes()[2..4], f.white_below, w, h);
        let shaft = ((w as f32 / 8. * 0.095).round() as i32).max(4);
        let head = w as f32 / 8. * 0.32;
        let len = (u - a).hypot(v - b);
        let (dx, dy) = ((u - a) * head / len, (v - b) * head / len);
        let point = |px: f32, py: f32| POINT {
            x: x + px.round() as i32,
            y: y + py.round() as i32,
        };
        let neck = point(u - dx, v - dy);
        let start = point(a, b);
        let end = point(u, v);
        for (ink, width) in [(rgb(0x282c37), shaft + 3), (color, shaft)] {
            c.shape(ink, ink, width, || unsafe {
                MoveToEx(dc, start.x, start.y, null_mut());
                LineTo(dc, neck.x, neck.y);
            });
        }
        let triangle = [
            end,
            point(u - dx - dy * 0.55, v - dy + dx * 0.55),
            point(u - dx + dy * 0.55, v - dy - dx * 0.55),
        ];
        c.shape(color, 0, 1, || unsafe {
            Polygon(dc, triangle.as_ptr(), 3);
        });
        c.shape(color, color, 1, || unsafe {
            Ellipse(
                dc,
                start.x - shaft,
                start.y - shaft,
                start.x + shaft,
                start.y + shaft,
            );
        });
        if m.len() == 5 {
            let size = (w / 47).max(10);
            c.text(
                [
                    (end.x + shaft).min(x + w - 2 * size),
                    end.y + shaft,
                    2 * size,
                    2 * size,
                ],
                &format!("={}", m[4..].to_ascii_uppercase()),
                size,
                color,
                true,
                false,
            );
        }
    }
}

pub(super) fn arrows(view: &View) -> Result<Option<Bitmap>> {
    let Some(frame) = view.frame.filter(|f| f.reliable) else {
        return Ok(None);
    };
    if !view.results.iter().flatten().any(|a| a.uci.is_some()) {
        return Ok(None);
    }
    let b = frame.bounds;
    let out = Bitmap::new(b.w as _, b.h as _)?;
    Canvas {
        dc: out.dc,
        scale: 1.,
    }
    .fill([0, 0, out.w, out.h], KEY);
    moves(out.dc, view, 0, 0, out.w, out.h);
    Ok(Some(out))
}

fn preview(c: &Canvas, art: &Art, view: &View, extra: i32) {
    let side = (extra - 52).clamp(24, 244);
    let left = (312 - side) / 2;
    let top = c.px(300);
    let start = c.px(left);
    let size = c.px(side);
    let white = view.frame.is_none_or(|f| f.white_below);
    for i in 0..64 {
        let (row, col) = (i as i32 / 8, i as i32 % 8);
        let x = start + col * size / 8;
        let y = top + row * size / 8;
        let w = start + (col + 1) * size / 8 - x;
        let h = top + (row + 1) * size / 8 - y;
        let light = (row + col) % 2 == 0;
        let color = match (view.frame.is_some(), light) {
            (true, true) => rgb(0xa3b5b5),
            (true, false) => rgb(0x435763),
            (false, true) => rgb(0x2d343a),
            (false, false) => rgb(0x1c232a),
        };
        let px = Canvas {
            dc: c.dc,
            scale: 1.,
        };
        px.fill([x, y, w, h], color);
        if let Some(f) = view.frame {
            let piece = f.position.0[if white { i } else { 63 - i }];
            if let Some(p) = PIECES.iter().position(|&p| p == piece) {
                px.image(&art.pieces[p], x, y, w, h);
            }
        }
        if col == 0 {
            let n = if white { 8 - row } else { 1 + row };
            px.text(
                [start - c.px(15), y, c.px(12), h],
                &n.to_string(),
                c.px(10),
                MUTED,
                false,
                true,
            );
        }
        if row == 7 {
            let file = (b'a' + if white { col as u8 } else { 7 - col as u8 }) as char;
            px.text(
                [x, top + size + c.px(2), w, c.px(14)],
                &file.to_string(),
                c.px(10),
                MUTED,
                false,
                true,
            );
        }
    }
    moves(c.dc, view, start, top, size, size);
    let (caption, color) = if let Some(f) = view.frame {
        let state = if f.reliable {
            "Detected"
        } else {
            "Uncertain · check pieces"
        };
        let side = if white { "White" } else { "Black" };
        (
            format!("{state} · {side} below"),
            if f.reliable { MUTED } else { COLORS[1] },
        )
    } else {
        let message = if view.running {
            "Looking for your board…"
        } else {
            "Turn on to see detected pieces"
        };
        c.text([20, 300, 260, side], message, 12, MUTED, false, true);
        (
            if view.running {
                "Keep the full board visible"
            } else {
                "Analysis paused"
            }
            .into(),
            MUTED,
        )
    };
    c.text([20, 321 + side, 260, 18], &caption, 11, color, false, true);
}

pub(super) fn panel(view: &View, art: &Art, scale: f32, extra: i32) -> Result<Bitmap> {
    let mut out = Bitmap::new(
        (300. * scale).round() as _,
        ((300 + extra) as f32 * scale).round() as _,
    )?;
    let c = Canvas { dc: out.dc, scale };
    c.fill([0, 0, 300, 300 + extra], BG);
    c.image(&art.logo, c.px(16), c.px(10), c.px(38), c.px(38));
    c.text([60, 14, 155, 30], "FishEyes", 15, TEXT, true, false);
    for y in [52, 254] {
        c.fill([20, y, 260, 1], BORDER);
    }
    let ink = |action| {
        if view.focus == Some(action) {
            MINT
        } else if view.hover == Some(action) {
            TEXT
        } else {
            MUTED
        }
    };
    if view.hover == Some(Action::Close) {
        c.rounded([256, 12, 28, 28], 7, SURFACE, SURFACE);
    }
    c.text([256, 11, 28, 28], "×", 19, ink(Action::Close), false, true);
    let (status, detail) = view.labels();
    c.text([20, 66, 184, 28], status, 14, TEXT, true, false);
    c.text([20, 108, 145, 32], "Target depth", 12, TEXT, false, false);
    c.rounded(
        [174, 108, 106, 32],
        9,
        SURFACE,
        if view.focus == Some(Action::Depth) {
            MINT
        } else {
            BORDER
        },
    );
    c.text([176, 107, 30, 32], "−", 17, ink(Action::Minus), false, true);
    c.text([248, 107, 30, 32], "+", 17, ink(Action::Plus), false, true);
    let depth = view.edit.clone().unwrap_or_else(|| view.depth.to_string());
    c.text([207, 108, 40, 32], &depth, 14, TEXT, true, true);
    for (side, x) in [20, 156].into_iter().enumerate() {
        c.rounded([x, 156, 124, 62], 10, SURFACE, SURFACE);
        c.rounded([x + 12, 169, 6, 6], 3, COLORS[side], COLORS[side]);
        c.text(
            [x + 23, 163, 91, 18],
            ["White", "Black"][side],
            12,
            MUTED,
            false,
            false,
        );
        let summary = view.summary(side);
        let ready = summary.contains('→');
        c.text(
            [x + 12, 185, 102, 25],
            &summary,
            if ready { 16 } else { 13 },
            if ready { TEXT } else { MUTED },
            ready,
            false,
        );
    }
    c.text([20, 230, 260, 18], &detail, 11, MUTED, false, false);
    let color = ink(Action::Preview);
    if view.hover == Some(Action::Preview) {
        c.rounded([20, 260, 260, 28], 7, SURFACE, SURFACE);
    }
    for x in [28, 34] {
        for y in [268, 274] {
            c.rounded([x, y, 7, 7], 0, BG, color);
        }
    }
    c.text(
        [50, 260, 175, 28],
        "Detected board",
        12,
        color,
        false,
        false,
    );
    let bend = (2.5 - 5. * view.preview.value).round() as i32;
    c.shape(color, color, c.px(2), || unsafe {
        MoveToEx(c.dc, c.px(262), c.px(274 - bend), null_mut());
        LineTo(c.dc, c.px(266), c.px(274 + bend));
        LineTo(c.dc, c.px(270), c.px(274 - bend));
    });
    if view.preview.value > 0. || view.preview.open {
        preview(&c, art, view, extra);
    }
    art.draw_toggle(&mut out, view);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orientation() {
        assert_eq!(center(b"a8", true, 640, 640), (40., 40.));
        assert_eq!(center(b"a8", false, 640, 640), (600., 600.));
        assert_eq!(center(b"e2", true, 640, 640), (360., 520.));
    }
}
