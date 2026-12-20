use super::{Action, BG, Bitmap, Canvas, MINT, View, rgb};
use crate::ui::TOGGLE_RECT;
use anyhow::Result;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::GdiFlush};

// Leave space around the track for the keyboard focus ring.
const PAD: i32 = 4;
const SAMPLE: i32 = 4;

pub(super) struct Toggle {
    scale: f32,
    bounds: RECT,
    labels: Vec<u8>,
}

// Convert a Windows COLORREF to the channel order of the panel's bitmap.
fn bgr(color: u32) -> [f32; 3] {
    let [r, g, b, _] = color.to_le_bytes();
    [b as f32, g as f32, r as f32]
}

fn mix(a: [f32; 3], b: [f32; 3], amount: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount)
}

impl Toggle {
    pub fn new(scale: f32) -> Result<Self> {
        let [x, y, w, h] = TOGGLE_RECT;
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let bounds = RECT {
            left: px(x - PAD),
            top: px(y - PAD),
            right: px(x + w + PAD),
            bottom: px(y + h + PAD),
        };
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;

        // Rasterize the two labels together once per DPI. A grayscale coverage
        // mask lets the text fade on a changing background without color fringes.
        let mut mask = Bitmap::new(width * SAMPLE, height * SAMPLE)?;
        let c = Canvas {
            dc: mask.dc,
            scale: scale * SAMPLE as f32,
        };
        c.fill([0, 0, w + 2 * PAD, h + 2 * PAD], 0);
        for (center, label) in [(22, "On"), (w - 22, "Off")] {
            c.text(
                [PAD + center - 12, PAD, 24, h - 1],
                label,
                13,
                0xffffff,
                true,
                true,
            );
        }
        unsafe {
            GdiFlush();
        }
        let src = mask.pixels();
        let mut labels = vec![0; (width * height) as usize];
        for y in 0..height {
            for x in 0..width {
                let mut sum = 0;
                for dy in 0..SAMPLE {
                    let i = ((y * SAMPLE + dy) * width + x) * SAMPLE;
                    for p in &src[i as usize..(i + SAMPLE) as usize] {
                        sum += p[0] as i32 + p[1] as i32 + p[2] as i32;
                    }
                }
                labels[(y * width + x) as usize] = (sum / (3 * SAMPLE * SAMPLE)) as u8;
            }
        }
        Ok(Self {
            scale,
            bounds,
            labels,
        })
    }

    pub fn paint(&self, canvas: &mut Bitmap, view: &View) -> RECT {
        let t = view.switch.value;
        let hover = view.hover == Some(Action::Toggle);
        let focus = view.keyboard_focus && view.focus == Some(Action::Toggle);
        let [_, _, w, h] = TOGGLE_RECT;
        let half = w as f32 * 0.5;
        let radius = h as f32 * 0.5;
        let travel = half - radius;
        let thumb = (2. * t - 1.) * travel;
        let bounds = self.bounds;
        let width = (bounds.right - bounds.left) as usize;
        let height = (bounds.bottom - bounds.top) as usize;
        let stride = canvas.w as usize;
        // Signed distance in logical pixels, with a one-device-pixel edge.
        let coverage = |d: f32| (0.5 - d * self.scale).clamp(0., 1.);
        let bg = bgr(BG);
        let white = [255.; 3];
        let shade = bgr(rgb(0x091723));
        let ink = if t < 0.5 {
            bgr(rgb(0xf4f7fc))
        } else {
            bgr(rgb(0x102d28))
        };
        let fade = ((t - 0.5).abs() * 4. - 1.).clamp(0., 1.);
        let outline = mix(bgr(rgb(0x596779)), bgr(rgb(0xb1f3da)), t);

        // Finish any GDI commands touching this DIB before direct pixel access.
        unsafe {
            GdiFlush();
        }
        let pixels = canvas.pixels();
        for row in 0..height {
            let y = (row as f32 + 0.5 - height as f32 * 0.5) / self.scale;
            let v = (0.5 + y / (2. * radius)).clamp(0., 1.);
            let off = mix(bgr(rgb(0x424f60)), bgr(rgb(0x354152)), v);
            let on = mix(bgr(MINT), bgr(rgb(0x79dbb6)), v);
            let fill = mix(mix(off, on, t), white, if hover { 0.08 } else { 0. });
            let knob = mix(white, bgr(rgb(0xf0f5fa)), v);
            let start = (bounds.top as usize + row) * stride + bounds.left as usize;
            for (col, pixel) in pixels[start..start + width].iter_mut().enumerate() {
                let x = (col as f32 + 0.5 - width as f32 * 0.5) / self.scale;
                let dx = (x.abs() - travel).max(0.);
                let edge = (dx * dx + y * y).sqrt() - radius;
                let mut color = bg;
                if focus {
                    color = mix(bg, bgr(MINT), coverage((edge - 2.75).abs() - 0.75));
                }
                color = mix(color, outline, coverage(edge));
                color = mix(color, fill, coverage(edge + 1.));
                if (x < 0.) == (t > 0.5) {
                    let mask = self.labels[row * width + col];
                    color = mix(color, ink, fade * mask as f32 / 255.);
                }
                let dx = x - thumb;
                let r = radius - 4.;
                let shadow = (dx * dx + (y - 1.1).powi(2)).sqrt() - r;
                color = mix(
                    color,
                    shade,
                    0.26 * (0.6 - shadow / 4.).clamp(0., 1.).powi(2),
                );
                color = mix(color, knob, coverage((dx * dx + y * y).sqrt() - r));
                *pixel = [
                    color[0].round() as u8,
                    color[1].round() as u8,
                    color[2].round() as u8,
                    255,
                ];
            }
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn switch_at_windows_scales() -> Result<()> {
        let mut sheet = RgbImage::from_pixel(6 * 152, 300, Rgb([20, 24, 30]));
        let mut preview = RgbImage::from_pixel(336, 100, Rgb([20, 24, 30]));
        let mut top = 0;
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let toggle = Toggle::new(scale)?;
            let mut canvas = Bitmap::new((300. * scale) as _, (120. * scale) as _)?;
            let stride = canvas.w as usize;
            let mut view = View::default();
            for (column, value) in [0., 0.125, 0.5, 0.875, 1., 1.].into_iter().enumerate() {
                view.switch.value = value;
                view.focus = Some(Action::Toggle);
                view.keyboard_focus = column == 5;
                let rect = toggle.paint(&mut canvas, &view);
                let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
                let pixels = canvas.pixels();
                let frame = RgbImage::from_fn(width as _, height as _, |x, y| {
                    let i =
                        (y as usize + rect.top as usize) * stride + rect.left as usize + x as usize;
                    let [b, g, r, _] = pixels[i];
                    Rgb([r, g, b])
                });
                // Find the white thumb on the center line, excluding both labels.
                let mid = height as u32 / 2;
                let mut span = 0;
                let mut best = (0, 0);
                for x in 0..width as u32 {
                    if frame.get_pixel(x, mid)[0] > 225 {
                        span += 1;
                    } else {
                        span = 0;
                    }
                    if span > best.0 {
                        best = (span, x);
                    }
                }
                assert!((best.0 as f32 - 24. * scale).abs() <= 2.);
                let center = best.1 as f32 + 1. - best.0 as f32 / 2.;
                assert!((center - (20. + 36. * value) * scale).abs() <= 1.);
                let x = column as i64 * 152 + (152 - width as i64) / 2;
                image::imageops::replace(&mut sheet, &frame, x, top);
                if column == 0 || column == 4 {
                    if scale == 2. {
                        let x = if column == 0 { 12 } else { 172 };
                        image::imageops::replace(&mut preview, &frame, x, 10);
                    }
                    let edge = image::imageops::crop_imm(&frame, 0, 0, (16. * scale) as _, mid);
                    let shades = edge
                        .to_image()
                        .pixels()
                        .map(|p| p[1])
                        .filter(|&g| g > 24 && g < 80)
                        .count();
                    assert!(shades >= 4);
                }
            }
            top += (40. * scale) as i64;
        }
        std::fs::create_dir_all("artifacts/test-results")?;
        preview.save("artifacts/test-results/rust-switch.png")?;
        sheet.save("artifacts/test-results/rust-switch-scales.png")?;
        Ok(())
    }
}
