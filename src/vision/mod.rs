mod grid;
mod model;
mod themes;
mod tiles;

use crate::chess::Position;
use anyhow::Result;
use themes::{Matcher, Recognition};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Bounds {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}
impl Bounds {
    fn fits(self, img: Screen<'_>) -> bool {
        self.w.min(self.h) >= 124 && self.x + self.w <= img.w && self.y + self.h <= img.h
    }
    fn tile(self, i: usize) -> Self {
        let (x, y) = (i % 8, i / 8);
        let (left, top) = (x * self.w / 8, y * self.h / 8);
        Self {
            x: self.x + left,
            y: self.y + top,
            w: (x + 1) * self.w / 8 - left,
            h: (y + 1) * self.h / 8 - top,
        }
    }
}

/// Top-down BGRA, borrowed directly from a 32-bit Windows DIB during a scan.
#[derive(Clone, Copy)]
pub struct Screen<'a> {
    pub data: &'a [[u8; 4]],
    pub w: usize,
    pub h: usize,
}
impl<'a> Screen<'a> {
    pub fn from_image(image: &'a image::RgbaImage) -> Self {
        Self {
            data: image.as_raw().as_chunks::<4>().0,
            w: image.width() as usize,
            h: image.height() as usize,
        }
    }
    fn at(self, x: usize, y: usize) -> [u8; 4] {
        self.data[y * self.w + x]
    }
    fn rows(self, b: Bounds) -> impl Iterator<Item = &'a [[u8; 4]]> {
        (b.y..b.y + b.h).map(move |y| &self.data[y * self.w + b.x..][..b.w])
    }
}

pub fn bgra(mut image: image::RgbaImage) -> image::RgbaImage {
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    image
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub bounds: Bounds,
    pub left: i32,
    pub top: i32,
    pub score: f32,
    pub position: Position,
    pub white_below: bool,
    pub reliable: bool,
}

#[derive(Default)]
pub struct Scanner {
    matcher: Matcher,
    model: Option<model::Model>,
    previous: Option<Position>,
    last: Option<Frame>,
    pixels: Vec<[u8; 4]>,
    pub recognition: Option<Recognition>,
}

impl Scanner {
    pub fn scan(&mut self, img: Screen<'_>) -> Result<Option<Frame>> {
        debug_assert_eq!(img.data.len(), img.w * img.h);
        if let Some(frame) = self.last {
            let b = frame.bounds;
            if b.fits(img)
                && img
                    .rows(b)
                    .zip(self.pixels.chunks_exact(b.w))
                    .all(|(a, b)| a.as_flattened() == b.as_flattened())
            {
                return Ok(Some(frame));
            }
        }
        let old = self.last.take().map(|f| f.bounds);
        let Some((bounds, score)) = grid::detect(img, old) else {
            self.recognition = None;
            return Ok(None);
        };
        let mut hit = self.matcher.recognize(img, bounds)?;
        if !hit.accepted() && !hit.annotated() {
            if self.model.is_none() {
                self.model = Some(model::Model::new()?);
            }
            self.model
                .as_mut()
                .unwrap()
                .classify(img, bounds, &mut hit)?;
        }
        let (position, white_below) = hit.raw.orient(self.previous);
        let reliable = hit.accepted() && (position.valid(true) || position.valid(false));
        if reliable {
            self.previous = Some(position);
        }
        let frame = Frame {
            bounds,
            left: bounds.x as i32,
            top: bounds.y as i32,
            score,
            position,
            white_below,
            reliable,
        };
        self.pixels.clear();
        for row in img.rows(bounds) {
            self.pixels.extend_from_slice(row);
        }
        self.last = Some(frame);
        self.recognition = Some(hit);
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests;
