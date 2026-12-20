use super::{Bounds, Screen};
pub(super) type Pixel = [u8; 4];
pub(super) const CELL: usize = 40;
pub(super) const AREA: usize = CELL * CELL;
const SIDE: usize = CELL * 8;
const CORNERS: [usize; 6] = [2, 3, 4, 35, 36, 37];

#[derive(Clone, PartialEq)]
pub(super) struct Tile {
    pub pixels: Vec<Pixel>,
    pub mask: Vec<bool>,
    pub bg: Pixel,
    pub masked: usize,
}

// Separable Gaussian, sigma 1. Apply the same filter to the premultiplied
// template (including alpha) and the captured square.
pub(super) fn blur(pixels: &mut [Pixel]) {
    let mut tmp = [[0u16; 4]; AREA];
    let reflect = |x: i32| (39 - (x.abs() - 39).abs()) as usize;
    let kernel = [14, 62, 104, 62, 14];
    for y in 0..CELL {
        for x in 0..CELL {
            let out = &mut tmp[y * CELL + x];
            for (k, &weight) in kernel.iter().enumerate() {
                let p = pixels[y * CELL + reflect(x as i32 + k as i32 - 2)];
                for c in 0..4 {
                    out[c] += p[c] as u16 * weight;
                }
            }
        }
    }
    for y in 0..CELL {
        let rows = std::array::from_fn::<_, 5, _>(|k| reflect(y as i32 + k as i32 - 2) * CELL);
        for x in 0..CELL {
            for c in 0..4 {
                let mut v = 32768u32;
                for k in 0..5 {
                    v += tmp[rows[k] + x][c] as u32 * kernel[k] as u32;
                }
                pixels[y * CELL + x][c] = (v >> 16) as u8;
            }
        }
    }
}

fn background(pixels: &[Pixel], mask: &[bool]) -> Pixel {
    let mut bg = [0; 4];
    for c in 0..3 {
        let mut corners = [0; 36];
        let mut n = 0;
        for y in CORNERS {
            for x in CORNERS {
                let i = y * CELL + x;
                if !mask[i] {
                    corners[n] = pixels[i][c];
                    n += 1;
                }
            }
        }
        corners[..n].sort_unstable();
        bg[c] = corners[n / 2];
    }
    bg
}

// Integer area resampling. Edges are in units of 1/40th of an input pixel.
fn sample(img: Screen<'_>, b: Bounds) -> Vec<Pixel> {
    let mut out = vec![[0; 4]; AREA];
    let area = (b.w * b.h) as u32;
    for y in 0..CELL {
        let (top, bottom) = (y * b.h, (y + 1) * b.h);
        let mut sum = [[0u32; 3]; CELL];
        for sy in top / CELL..bottom.div_ceil(CELL) {
            let wy = bottom.min((sy + 1) * CELL) - top.max(sy * CELL);
            let row = &img.data[(b.y + sy) * img.w + b.x..][..b.w];
            for (x, rgb) in sum.iter_mut().enumerate() {
                let (left, right) = (x * b.w, (x + 1) * b.w);
                let start = left / CELL;
                for (offset, pixel) in row[start..right.div_ceil(CELL)].iter().enumerate() {
                    let sx = start + offset;
                    let weight = ((right.min((sx + 1) * CELL) - left.max(sx * CELL)) * wy) as u32;
                    for c in 0..3 {
                        rgb[c] += pixel[c] as u32 * weight;
                    }
                }
            }
        }
        for (x, rgb) in sum.iter().enumerate() {
            for c in 0..3 {
                out[y * CELL + x][c] = ((rgb[c] + area / 2) / area) as u8;
            }
        }
    }
    out
}

// Each saturated pixel belongs to one or two overlapping hue bands. Flood
// only those pixels, avoiding twelve full connected-component label images.
fn bands([b, g, r, _]: Pixel, bg: Pixel) -> u16 {
    let high = r.max(g).max(b);
    let range = high - r.min(g).min(b);
    if high < 170 || range as u32 * 255 < high as u32 * 130 {
        return 0;
    }
    let distance = [b, g, r]
        .into_iter()
        .zip(bg)
        .map(|(a, c)| (a as i32 - c as i32).pow(2))
        .sum::<i32>();
    if distance < 55 * 55 {
        return 0;
    }
    let (base, diff) = if high == r {
        (0, g as i32 - b as i32)
    } else if high == g {
        (60, b as i32 - r as i32)
    } else {
        (120, r as i32 - g as i32)
    };
    let hue = (base + (30. * diff as f32 / range as f32).round() as i32).rem_euclid(180);
    let mut bits = 0;
    if hue % 15 <= 10 {
        bits |= 1 << (hue / 15);
    }
    if hue % 15 >= 5 {
        bits |= 1 << ((hue / 15 + 1) % 12);
    }
    bits
}
fn index(x: usize, y: usize) -> (usize, usize) {
    ((y / CELL) * 8 + x / CELL, (y % CELL) * CELL + x % CELL)
}

fn annotations(tiles: &mut [Tile]) {
    let mut ink = vec![0u16; SIDE * SIDE];
    let mut seeds = Vec::new();
    for (s, tile) in tiles.iter().enumerate() {
        for (p, &pixel) in tile.pixels.iter().enumerate() {
            let band = bands(pixel, tile.bg);
            if band == 0 {
                continue;
            }
            let i = (s / 8 * CELL + p / CELL) * SIDE + s % 8 * CELL + p % CELL;
            ink[i] = band;
            seeds.push(i);
        }
    }
    let mut stack = Vec::new();
    for seed in seeds {
        while ink[seed] != 0 {
            let bit = 1 << ink[seed].trailing_zeros();
            ink[seed] &= !bit;
            stack.clear();
            stack.push(seed);
            let (mut left, mut top, mut right, mut bottom) = (SIDE, SIDE, 0, 0);
            let mut area = [0u16; 64];
            let mut cursor = 0;
            while cursor < stack.len() {
                let p = stack[cursor];
                cursor += 1;
                let (x, y) = (p % SIDE, p / SIDE);
                area[index(x, y).0] += 1;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
                for py in y.saturating_sub(1)..=(y + 1).min(SIDE - 1) {
                    for px in x.saturating_sub(1)..=(x + 1).min(SIDE - 1) {
                        let j = py * SIDE + px;
                        if ink[j] & bit != 0 {
                            ink[j] &= !bit;
                            stack.push(j);
                        }
                    }
                }
            }
            if stack.len() < 192 || (right - left).max(bottom - top) + 1 < 50 {
                continue;
            }
            let occupied = area.iter().filter(|&&a| a >= 64).count();
            if occupied < 2 || stack.len() >= occupied * 720 {
                continue;
            }
            // Dilate by one pixel to cover antialiasing at the edges.
            for &p in &stack {
                let (x, y) = (p % SIDE, p / SIDE);
                for py in y.saturating_sub(1)..=(y + 1).min(SIDE - 1) {
                    for px in x.saturating_sub(1)..=(x + 1).min(SIDE - 1) {
                        let (s, i) = index(px, py);
                        tiles[s].mask[i] = true;
                    }
                }
            }
        }
    }
}

pub(super) fn extract(img: Screen<'_>, b: Bounds) -> Vec<Tile> {
    let mut tiles: Vec<_> = (0..64)
        .map(|s| {
            let pixels = sample(img, b.tile(s));
            let mask = vec![false; AREA];
            let bg = background(&pixels, &mask);
            Tile {
                pixels,
                mask,
                bg,
                masked: 0,
            }
        })
        .collect();
    annotations(&mut tiles);
    for t in &mut tiles {
        blur(&mut t.pixels);
        t.bg = background(&t.pixels, &t.mask);
        t.masked = (3..37)
            .map(|y| {
                t.mask[y * CELL + 3..y * CELL + 37]
                    .iter()
                    .filter(|&&v| v)
                    .count()
            })
            .sum();
    }
    tiles
}
