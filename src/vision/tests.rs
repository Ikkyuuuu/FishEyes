use super::*;
use crate::chess::START;
use image::imageops::{FilterType, overlay, resize};

fn sample(name: &str) -> image::RgbaImage {
    bgra(
        image::open(format!("tests/FishEyes.Tests/Fixtures/{name}.png"))
            .unwrap()
            .into_rgba8(),
    )
}
#[test]
fn screenshots() {
    let mut scanner = Scanner::default();
    for (name, expected, theme) in [
        ("band-class", START, "Band Class"),
        ("sample-board", START, ""),
        (
            "bases-review",
            "r1bqkbnr/ppp2pp1/2np4/4p2p/3PP3/2N2N2/PPP2PPP/R1BQKB1R",
            "Bases",
        ),
        (
            "planning-arrow",
            "Nn3bnr/pp2k1pp/4b3/5p2/3P4/8/PPP1BPPP/R1B1K1NR",
            "Band Class",
        ),
    ] {
        let image = sample(name);
        for scale in [1., 0.7, 0.5] {
            let small = resize(
                &image,
                (image.width() as f32 * scale).round() as u32,
                (image.height() as f32 * scale).round() as u32,
                FilterType::Triangle,
            );
            let img = Screen::from_image(&small);
            let f = scanner
                .scan(img)
                .unwrap()
                .unwrap_or_else(|| panic!("missing {name} at {scale}"));
            let rec = scanner.recognition.as_ref().unwrap();
            println!(
                "{name} {scale} {:?} {} {} {} {}",
                f.bounds,
                rec.theme,
                rec.minimum,
                rec.mean,
                f.position.placement()
            );
            assert_eq!(f.position.placement(), expected);
            assert!(f.reliable && f.white_below);
            if !theme.is_empty() {
                assert_eq!(rec.theme, theme);
            }
            if name == "planning-arrow" {
                assert!(rec.annotated());
            }
            assert_eq!(scanner.scan(img).unwrap(), Some(f));
            if matches!(name, "band-class" | "sample-board") {
                break;
            }
        }
    }
}
#[test]
fn offset_flip_and_loss() {
    let image = sample("sample-board");
    let mut scanner = Scanner::default();
    for (size, x, y, flip) in [
        (640, 173, 109, false),
        (448, 527, 201, false),
        (560, 81, 243, true),
    ] {
        let mut screen = image::RgbaImage::new(1600, 1000);
        let board = resize(&image, size, size, FilterType::Triangle);
        let cell = size / 8;
        for s in 0..64 {
            let src = if flip { 63 - s } else { s };
            let tile =
                image::imageops::crop_imm(&board, src % 8 * cell, src / 8 * cell, cell, cell)
                    .to_image();
            overlay(
                &mut screen,
                &tile,
                (x + s % 8 * cell).into(),
                (y + s / 8 * cell).into(),
            );
        }
        let f = scanner.scan(Screen::from_image(&screen)).unwrap().unwrap();
        assert_eq!(
            f.bounds,
            Bounds {
                x: x as _,
                y: y as _,
                w: size as _,
                h: size as _
            }
        );
        assert_eq!(f.position.placement(), START);
        assert!(f.reliable && f.white_below != flip);
    }
    let blank = image::RgbaImage::new(1400, 900);
    assert!(scanner.scan(Screen::from_image(&blank)).unwrap().is_none());
}

#[test]
#[ignore = "uses original sprites in artifacts/themes from update-piece-themes.ps1"]
fn catalog() {
    use crate::chess::PIECES;
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/themes/manifest.json")).unwrap();
    let mut count = 0;
    let mut scanner = Scanner::default();
    let mut failures = Vec::new();
    for set in manifest["sets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["included"] == true)
    {
        let id = set["id"].as_str().unwrap();
        for (flip, cell, fen) in [
            (false, 56, START),
            (true, 87, "r5k1/1R3bp1/3p3p/2q2p2/p1P1pP2/P3P1P1/1Q1N1K1P/8"),
        ] {
            let sprites: Vec<_> = set["sources"]
                .as_array()
                .unwrap()
                .iter()
                .map(|src| {
                    let key = src["piece"].as_str().unwrap();
                    let img = image::open(format!("artifacts/themes/{id}/{key}.png"))
                        .unwrap()
                        .into_rgba8();
                    resize(&img, cell, cell, FilterType::Triangle)
                })
                .collect();
            let mut img = image::RgbaImage::from_pixel(
                cell * 8 + 143,
                cell * 8 + 91,
                image::Rgba([29, 32, 37, 255]),
            );
            let pos = Position::parse(fen).unwrap();
            let mut noise = 174u32;
            for i in 0..64 {
                let light = (i / 8 + i % 8) % 2 == 0;
                let base = match (flip, light) {
                    (true, _) if i == 10 || i == 26 => [100, 226, 241],
                    (true, true) => [216, 232, 238],
                    (true, false) => [139, 119, 96],
                    (false, true) => [210, 237, 238],
                    (false, false) => [81, 149, 121],
                };
                let p = pos.0[if flip { 63 - i } else { i }];
                let sprite = PIECES.iter().position(|&q| p == q).map(|j| &sprites[j]);
                for y in 0..cell {
                    for x in 0..cell {
                        noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                        let texture = if flip { (noise % 37) as i32 - 18 } else { 0 };
                        let s = sprite.map_or([0; 4], |img| img.get_pixel(x, y).0);
                        let mut pixel = [255; 4];
                        let alpha = s[3] as i32;
                        for c in 0..3 {
                            pixel[c] = ((s[2 - c] as i32 * alpha
                                + (base[c] + texture).clamp(0, 255) * (255 - alpha)
                                + 127)
                                / 255) as u8;
                        }
                        img.put_pixel(
                            61 + (i % 8) as u32 * cell + x,
                            37 + (i / 8) as u32 * cell + y,
                            image::Rgba(pixel),
                        );
                    }
                }
            }
            let frame = scanner.scan(Screen::from_image(&img)).unwrap();
            if !frame.is_some_and(|f| f.position == pos && f.white_below != flip && f.reliable)
                || scanner.recognition.as_ref().unwrap().theme == "ONNX"
            {
                failures.push(format!(
                    "{} flip={flip} {:?} {:?}",
                    set["name"],
                    frame.map(|f| (f.bounds, f.position.placement())),
                    scanner.recognition.as_ref().map(|r| (&r.theme, r.minimum))
                ));
            }
            count += 1;
        }
    }
    let report: serde_json::Value =
        serde_json::from_str(include_str!("../../assets/themes/build-report.json")).unwrap();
    let expected = report["included"].as_u64().unwrap();
    assert!(expected > 0);
    assert_eq!(count, 2 * expected);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!("Verified {expected} piece sets across {count} boards.");
}

fn neo(fen: &str, flipped: bool) -> image::RgbaImage {
    let pos = Position::parse(fen).unwrap();
    let mut board = image::RgbaImage::new(640, 640);
    for s in 0..64 {
        let x = (s % 8 * 80) as u32;
        let y = (s / 8 * 80) as u32;
        let bg = if (s / 8 + s % 8) % 2 == 0 {
            [255, 206, 158, 255]
        } else {
            [209, 139, 71, 255]
        };
        for py in y..y + 80 {
            for px in x..x + 80 {
                board.put_pixel(px, py, image::Rgba(bg));
            }
        }
        let p = pos.0[if flipped { 63 - s } else { s }];
        if p != b'.' {
            let side = if p.is_ascii_uppercase() { 'w' } else { 'b' };
            let name = p.to_ascii_lowercase() as char;
            let image = image::open(format!("assets/pieces/neo/{side}{name}.png"))
                .unwrap()
                .into_rgba8();
            let small = resize(&image, 80, 80, FilterType::Triangle);
            overlay(&mut board, &small, x.into(), y.into());
        }
    }
    bgra(board)
}

fn stroke(
    board: &mut image::RgbaImage,
    from: (i32, i32),
    to: (i32, i32),
    color: [u8; 3],
    radius: i32,
) {
    let n = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    for i in 0..=n {
        let x = from.0 + (to.0 - from.0) * i / n;
        let y = from.1 + (to.1 - from.1) * i / n;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= radius * radius {
                    board.put_pixel(
                        (x + dx) as _,
                        (y + dy) as _,
                        image::Rgba([color[0], color[1], color[2], 255]),
                    );
                }
            }
        }
    }
}

#[test]
fn annotations_and_live_move() {
    let clean = neo(START, false);
    let mut scanner = Scanner::default();
    for color in [[0, 165, 255], [60, 210, 70], [50, 60, 235], [230, 140, 40]] {
        for dest in [(120, 280), (360, 280)] {
            let mut board = clean.clone();
            stroke(&mut board, (120, 520), dest, color, 6);
            stroke(&mut board, (520, 520), (520, 280), color, 6);
            for (image, masked) in [(&board, true), (&clean, false)] {
                let f = scanner.scan(Screen::from_image(image)).unwrap().unwrap();
                assert_eq!(f.position.placement(), START);
                assert!(f.reliable);
                assert_eq!(scanner.recognition.as_ref().unwrap().annotated(), masked);
            }
        }
    }
    let orange = [0, 165, 255];
    let e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR";
    for (fen, flipped) in [(START, false), (e4, false), (START, true)] {
        let mut board = neo(fen, flipped);
        stroke(&mut board, (120, 520), (120, 360), orange, 6);
        stroke(&mut board, (120, 360), (200, 360), orange, 6);
        let f = scanner.scan(Screen::from_image(&board)).unwrap().unwrap();
        assert!(f.reliable && f.white_below != flipped);
        assert_eq!(f.position.placement(), fen);
    }
    let mut covered = clean;
    stroke(&mut covered, (280, 140), (280, 500), orange, 12);
    stroke(&mut covered, (120, 280), (520, 280), orange, 12);
    let f = scanner.scan(Screen::from_image(&covered)).unwrap().unwrap();
    let rec = scanner.recognition.as_ref().unwrap();
    assert!(!f.reliable && rec.annotated() && rec.theme != "ONNX");
}
