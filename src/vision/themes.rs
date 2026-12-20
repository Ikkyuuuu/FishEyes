use super::{
    Bounds, Screen,
    tiles::{self, AREA, CELL, Pixel, Tile},
};
use crate::chess::{PIECES, Position};
use anyhow::{Result, ensure};
use std::io::Read;

struct Theme {
    name: String,
    sprites: Vec<Vec<Pixel>>,
}

fn load() -> Result<Vec<Theme>> {
    let mut input = brotli_decompressor::Decompressor::new(
        &include_bytes!("../../assets/themes/chesscom-templates.br")[..],
        65536,
    );
    fn name(input: &mut impl Read) -> Result<String> {
        // .NET BinaryWriter uses 7-bit encoded byte lengths.
        let mut len = 0;
        for shift in [0, 7, 14] {
            let mut b = [0];
            input.read_exact(&mut b)?;
            len |= ((b[0] & 127) as usize) << shift;
            if b[0] < 128 {
                break;
            }
        }
        let mut bytes = vec![0; len];
        input.read_exact(&mut bytes)?;
        Ok(String::from_utf8(bytes)?)
    }
    ensure!(name(&mut input)? == "FishEyesThemes1", "Invalid theme pack");
    let mut word = [0; 4];
    input.read_exact(&mut word)?;
    ensure!(
        u32::from_le_bytes(word) == CELL as u32,
        "Unexpected sprite size"
    );
    input.read_exact(&mut word)?;
    let count = u32::from_le_bytes(word);
    ensure!(count > 0, "Empty theme pack");
    let mut themes = Vec::new();
    for _ in 0..count {
        let mut theme = Theme {
            name: name(&mut input)?,
            sprites: Vec::with_capacity(12),
        };
        for _ in 0..12 {
            let mut s = vec![[0; 4]; AREA];
            input.read_exact(s.as_flattened_mut())?;
            tiles::blur(&mut s);
            theme.sprites.push(s);
        }
        themes.push(theme);
    }
    Ok(themes)
}

#[test]
fn embedded_catalog_matches_manifest() {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/themes/manifest.json")).unwrap();
    let report: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/themes/build-report.json")).unwrap();
    let sets = manifest["sets"].as_array().unwrap();
    let themes = load().unwrap();
    assert_eq!(report["included"], themes.len());
    assert_eq!(report["excluded"], sets.len() - themes.len());
    assert_eq!(
        report["bytes"],
        include_bytes!("../../assets/themes/chesscom-templates.br").len()
    );
    assert!(
        themes.iter().map(|t| t.name.as_str()).eq(sets
            .iter()
            .filter(|set| set["included"] == true)
            .map(|set| set["name"].as_str().unwrap()))
    );
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Match {
    pub piece: char,
    pub error: f32,
    pub margin: f32,
    pub masked_fraction: f32,
    pub quality: f32,
}
#[derive(Clone)]
pub struct Recognition {
    pub raw: Position,
    pub minimum: f32,
    pub mean: f32,
    pub theme: String,
    pub squares: Vec<Match>,
}
impl Recognition {
    pub fn accepted(&self) -> bool {
        self.minimum >= 0.60 && self.mean >= 0.95
    }
    pub fn annotated(&self) -> bool {
        self.squares.iter().any(|s| s.masked_fraction > 0.)
    }
    fn total(&self) -> f32 {
        self.squares.iter().map(|m| m.error).sum()
    }
}

#[derive(Default)]
pub(super) struct Matcher {
    catalog: Vec<Theme>,
    last: Option<(usize, Vec<Tile>, Recognition)>,
}

const INNER: usize = 34 * 34;
fn difference(actual: Pixel, sprite: Pixel, bg: Pixel) -> u32 {
    let alpha = 255 - sprite[3] as i32;
    let mut error = 0;
    for c in 0..3 {
        let expected = sprite[c] as i32 + (bg[c] as i32 * alpha + 127) / 255;
        error += (actual[c] as i32 - expected).unsigned_abs().min(80);
    }
    error
}

// For a fixed tile all offsets have the same divisor. Once a partial sum
// exceeds the cutoff, the candidate cannot improve either of the top two.
fn cost<const STEP: usize>(
    tile: &Tile,
    sprite: Option<&[Pixel]>,
    offset: isize,
    limit: u32,
) -> u32 {
    let mut sum = 0;
    for y in (3..37).step_by(STEP) {
        let row = y * CELL + 3;
        let source = (row as isize + offset) as usize;
        let actual = &tile.pixels[row..row + 34];
        let expected = sprite.map(|s| &s[source..source + 34]);
        for x in (0..34).step_by(STEP) {
            if tile.masked > 0 && tile.mask[row + x] {
                continue;
            }
            let p = expected.map_or([0; 4], |s| s[x]);
            sum += difference(actual[x], p, tile.bg);
        }
        if sum >= limit {
            return limit;
        }
    }
    sum
}

fn match_tile(tile: &Tile, theme: &Theme) -> Match {
    let mut first = cost::<1>(tile, None, 0, u32::MAX);
    let mut second = u32::MAX;
    let mut piece = '.';
    for (&p, sprite) in PIECES.iter().zip(&theme.sprites) {
        let mut value = second;
        for offset in [0, -1, 1, -40, 40, -41, 41, -39, 39] {
            value = cost::<1>(tile, Some(sprite), offset, value);
        }
        if value < first {
            second = first;
            first = value;
            piece = p as char;
        } else {
            second = second.min(value);
        }
    }
    let divisor = ((INNER - tile.masked) * 3) as f32;
    let error = if divisor > 0. {
        first as f32 / divisor
    } else {
        255.
    };
    let margin = (second - first) as f32 / divisor.max(1.);
    let masked_fraction = tile.masked as f32 / INNER as f32;
    let quality =
        if masked_fraction > 0.45 || error > 14. || margin < 0.35 || margin / (error + 1.) < 0.08 {
            0.
        } else {
            1. - error / 255.
        };
    Match {
        piece,
        error,
        margin,
        masked_fraction,
        quality,
    }
}

fn evaluate(theme: &Theme, tiles: &[Tile], old: Option<(&[Tile], &Recognition)>) -> Recognition {
    let mut squares: Vec<Match> = Vec::with_capacity(64);
    let mut raw = Position([b'.'; 64]);
    let mut minimum = 1f32;
    let mut sum = 0.;
    for (i, tile) in tiles.iter().enumerate() {
        let hit = if let Some((prior, rec)) = old
            && prior[i] == *tile
        {
            rec.squares[i]
        } else if let Some(j) = tiles[..i].iter().position(|t| t == tile) {
            squares[j]
        } else {
            match_tile(tile, theme)
        };
        squares.push(hit);
        raw.0[i] = hit.piece as u8;
        minimum = minimum.min(hit.quality);
        sum += hit.quality;
    }
    Recognition {
        raw,
        minimum,
        mean: sum / 64.,
        theme: theme.name.clone(),
        squares,
    }
}
impl Matcher {
    pub(super) fn recognize(&mut self, img: Screen<'_>, b: Bounds) -> Result<Recognition> {
        if self.catalog.is_empty() {
            self.catalog = load()?;
        }
        let tiles = tiles::extract(img, b);
        if let Some((id, prior, rec)) = &self.last {
            let hit = evaluate(&self.catalog[*id], &tiles, Some((prior, rec)));
            if hit.accepted() {
                self.last = Some((*id, tiles, hit.clone()));
                return Ok(hit);
            }
        }
        // Precompute the background-only cost and sample count once per tile.
        let coarse: Vec<_> = tiles
            .iter()
            .map(|t| {
                let n = (3..37)
                    .step_by(4)
                    .map(|y| {
                        (3..37)
                            .step_by(4)
                            .filter(|&x| !t.mask[y * CELL + x])
                            .count()
                    })
                    .sum::<usize>();
                (cost::<4>(t, None, 0, u32::MAX), (3 * n).max(1) as f32)
            })
            .collect();
        let mut rank: Vec<_> = self
            .catalog
            .iter()
            .enumerate()
            .map(|(id, theme)| {
                let total = tiles
                    .iter()
                    .zip(&coarse)
                    .map(|(t, &(mut value, div))| {
                        if value > 0 {
                            for sprite in &theme.sprites {
                                value = cost::<4>(t, Some(sprite), 0, value);
                            }
                        }
                        value as f32 / div
                    })
                    .sum::<f32>();
                (total, id)
            })
            .collect();
        rank.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (id, hit) = rank
            .iter()
            .take(3)
            .map(|&(_, id)| (id, evaluate(&self.catalog[id], &tiles, None)))
            .min_by(|a, b| a.1.total().total_cmp(&b.1.total()))
            .unwrap();
        if hit.accepted() {
            self.last = Some((id, tiles, hit.clone()));
        }
        Ok(hit)
    }
}
