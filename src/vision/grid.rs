use super::{Bounds, Screen};

// Project long color transitions onto each axis. Seven equally spaced peaks
// suggest a board even if its outside edge blends into the surrounding page.
fn axes(hist: &[u32], max_len: usize) -> Vec<(usize, usize)> {
    let mut peaks: Vec<_> = (1..hist.len() - 1)
        .filter(|&i| hist[i] >= 600 && hist[i] > hist[i - 1] && hist[i] >= hist[i + 1])
        .collect();
    peaks.sort_unstable_by_key(|&i| std::cmp::Reverse(hist[i]));
    peaks.truncate(128);
    peaks.sort_unstable();
    let mut options = vec![];
    for (i, &first) in peaks.iter().enumerate() {
        for &last in &peaks[i + 1..] {
            let length = ((last - first) * 8 + 3) / 6;
            if length < 126 || length > max_len + 3 || first + 3 < length / 8 {
                continue;
            }
            let length = length.min(max_len);
            let start = first.saturating_sub((length + 4) / 8);
            if start + length > hist.len() + 3 {
                continue;
            }
            let start = start.min(hist.len() - length);
            let mut weight = 0;
            let mut hits = 0;
            for k in 1..8 {
                let edge = start + (length * k + 4) / 8;
                let v = *hist[edge - 2..=edge + 2].iter().max().unwrap();
                if v > length as u32 * 2 {
                    hits += 1;
                }
                weight += v.min(length as u32 * 30);
            }
            if hits >= 6 {
                options.push((weight, start, length));
            }
        }
    }
    options.sort_unstable_by(|a, b| b.cmp(a));
    let mut out = Vec::new();
    for (_, start, len) in options {
        if !out
            .iter()
            .any(|&(x, l)| start.abs_diff(x) <= 3 && len.abs_diff(l) <= 4)
        {
            out.push((start, len));
            if out.len() == 48 {
                break;
            }
        }
    }
    out
}

fn distance(a: [u8; 4], b: [u8; 4]) -> f32 {
    let mut d = 0;
    for c in 0..3 {
        d += (a[c] as i32 - b[c] as i32).pow(2);
    }
    (d as f32).sqrt()
}

fn score(img: Screen<'_>, b: Bounds) -> f32 {
    let mut colors = [[0u8; 4]; 64];
    let mut groups = [[[0u8; 32]; 3]; 2];
    let mut center = [[0u8; 4]; 2];
    for (i, color) in colors.iter_mut().enumerate() {
        let (r, c) = (i / 8, i % 8);
        let x = |p| b.x + (c * 100 + p) * b.w / 800;
        let y = |p| b.y + (r * 100 + p) * b.h / 800;
        let corners = [
            img.at(x(14), y(14)),
            img.at(x(86), y(14)),
            img.at(x(14), y(86)),
            img.at(x(86), y(86)),
        ];
        for ch in 0..3 {
            let mut v = corners.map(|p| p[ch]);
            v.sort_unstable();
            color[ch] = v[1].midpoint(v[2]);
            groups[(r + c) % 2][ch][i / 2] = color[ch];
        }
    }
    for side in 0..2 {
        for ch in 0..3 {
            let values = &mut groups[side][ch];
            values.sort_unstable();
            center[side][ch] = values[15].midpoint(values[16]);
        }
    }
    let contrast = distance(center[0], center[1]);
    if contrast < 28.0 {
        return 0.;
    }
    let mut rows = [0; 8];
    let mut cols = [0; 8];
    let mut matched = 0;
    let mut error = 0.;
    for (i, color) in colors.into_iter().enumerate() {
        let d = distance(color, center[(i / 8 + i % 8) % 2]);
        if d < (contrast * 0.36).max(24.) {
            matched += 1;
            rows[i / 8] += 1;
            cols[i % 8] += 1;
        }
        error += (d / contrast).min(1.);
    }
    if matched < 49 || rows.into_iter().chain(cols).any(|n| n < 4) {
        return 0.;
    }
    let step = (b.w / 300).max(1);
    let (mut h, mut v, mut exact) = (0f32, 0f32, 0f32);
    for line in 1..8 {
        for cell in 0..8 {
            for p in [15, 85] {
                let x = b.x + (100 * cell + p) * b.w / 800;
                let y = b.y + (100 * cell + p) * b.h / 800;
                let ex = b.x + line * b.w / 8;
                let ey = b.y + line * b.h / 8;
                h += (distance(img.at(ex - step, y), img.at(ex + step, y)) / contrast).min(1.);
                v += (distance(img.at(x, ey - step), img.at(x, ey + step)) / contrast).min(1.);
                let ex = b.x + (line * b.w + 4) / 8;
                let ey = b.y + (line * b.h + 4) / 8;
                exact += (distance(img.at(ex - 1, y), img.at(ex, y)) / contrast).min(1.);
                exact += (distance(img.at(x, ey - 1), img.at(x, ey)) / contrast).min(1.);
            }
        }
    }
    let alignment = h.min(v) / 112.;
    if alignment < 0.55 {
        return 0.;
    }
    matched as f32 / 64. * 0.7 + (1. - error / 64.) * 0.1 + alignment * 0.16 + exact / 224. * 0.04
}

fn delta(a: [u8; 4], b: [u8; 4]) -> u32 {
    a[0].abs_diff(b[0]) as u32 + a[1].abs_diff(b[1]) as u32 + a[2].abs_diff(b[2]) as u32
}

fn refine(img: Screen<'_>, b: Bounds) -> Bounds {
    // Cache the edge strengths once, then fit integer endpoints to the grid.
    let axis = |vertical| {
        let (origin, len, other, span, limit) = if vertical {
            (b.x, b.w, b.y, b.h, img.w)
        } else {
            (b.y, b.h, b.x, b.w, img.h)
        };
        let mut edges = [[0i32; 19]; 7];
        for (k, row) in edges.iter_mut().enumerate() {
            let middle = origin + ((k + 1) * len + 4) / 8;
            for (i, cost) in row.iter_mut().enumerate() {
                let x = middle + i - 9;
                for cell in 0..8 {
                    for offset in [16, 84] {
                        let y = other + (cell * 100 + offset) * span / 800;
                        let pixel = |t| if vertical { img.at(t, y) } else { img.at(y, t) };
                        *cost += delta(pixel(x), pixel(x - 1)).min(240) as i32;
                    }
                }
            }
        }
        let mut best = (i32::MIN, origin, len);
        for start in origin.saturating_sub(4)..=origin + 4 {
            for size in len - 4..=(len + 4).min(limit - start) {
                let mut weight = -(origin.abs_diff(start) as i32 + len.abs_diff(size) as i32);
                for (k, row) in edges.iter().enumerate() {
                    let edge = start + ((k + 1) * size + 4) / 8;
                    let middle = origin + ((k + 1) * len + 4) / 8;
                    weight += row[edge + 9 - middle] * 10;
                }
                if weight > best.0 {
                    best = (weight, start, size);
                }
            }
        }
        (best.1, best.2)
    };
    let (x, w) = axis(true);
    let (y, h) = axis(false);
    Bounds { x, y, w, h }
}

pub(super) fn detect(img: Screen<'_>, old: Option<Bounds>) -> Option<(Bounds, f32)> {
    let limit = img.w.min(img.h);
    if limit < 128 {
        return None;
    }
    if let Some(b) = old.filter(|b| b.fits(img)) {
        let b = refine(img, b);
        let quality = score(img, b);
        if quality >= 0.86 {
            return Some((b, quality));
        }
    }
    let mut xs = vec![0; img.w];
    let mut ys = vec![0; img.h];
    for y in (0..img.h).step_by(3) {
        let row = &img.data[y * img.w..(y + 1) * img.w];
        for (x, pair) in row.windows(2).enumerate() {
            let d = delta(pair[0], pair[1]);
            if d > 40 {
                xs[x + 1] += d.min(120);
            }
        }
    }
    for (y, sum) in ys.iter_mut().enumerate().skip(1) {
        let offset = y * img.w;
        for x in (0..img.w).step_by(3) {
            let d = delta(img.data[offset + x], img.data[offset + x - img.w]);
            if d > 40 {
                *sum += d.min(120);
            }
        }
    }
    let mut best = None;
    let mut rank = 0.;
    let mut consider = |guess| {
        let b = refine(img, guess);
        if b.w.abs_diff(b.h) > 5 || b.w.min(b.h) < 124 {
            return;
        }
        let quality = score(img, b);
        let value = quality + 0.025 * (b.w as f32).ln();
        if quality >= 0.78 && value > rank {
            rank = value;
            best = Some((b, quality));
        }
    };
    consider(Bounds {
        x: 0,
        y: 0,
        w: limit,
        h: limit,
    });
    let vertical = axes(&ys, limit);
    for (x, w) in axes(&xs, limit) {
        for &(y, h) in &vertical {
            if w.abs_diff(h) <= 5 {
                consider(Bounds { x, y, w, h });
            }
        }
    }
    best
}
