# Chess.com piece templates

`chesscom-templates.br` embeds 99 distinguishable 2D piece sets from Chess.com's public theme catalog. FishEyes detects these sets automatically and works offline.

The pack contains 40 × 40 premultiplied BGRA samples for each of 12 pieces, compressed with Brotli. [The manifest](manifest.json) records each catalog entry, original public image URL, SHA-256 of the downloaded image, and any exclusion. The artwork belongs to Chess.com and its respective creators. No ownership or open-source license for that artwork is claimed here.

## Coverage

The December 20, 2026 snapshot covers 110 catalog entries and 1,320 source images. The refresh adds 30 sets and updates the sprites for 16 Bit, Acacia, Chalkboard, Circus and KPop.

The Rust scanner passed 198 synthetic cases using the original 150px sprites. Each of the 99 supported sets was tested with White below at the starting position and Black below in a middlegame. The tests cover 56px and 87px squares, two board palettes, texture and highlights. Each case requires automatic board detection, correct orientation and exact piece placement without the ONNX fallback.

### Excluded catalog entries

| Sets | Reason |
| --- | --- |
| Blindfold | Pieces are invisible. |
| War is Over | White and Black use identical artwork, so their sides cannot be distinguished. |
| Checkers - Neo 1, 2, 3 and Checkers 4 | Checkers artwork does not identify chess piece types. |
| 3D - ChessKid, Wood, Staunton, Plastic and Real 3D | Perspective or overlapping pieces require a different recognition pipeline. |

This is a tested catalog snapshot, not a guarantee for every browser rendering or future skin. Small boards, animations, occlusion, unusual scaling, and low contrast can still prevent recognition. The ONNX model remains a fallback for other 2D artwork.

## Refresh and verify

Run the following from the repository root with PowerShell 7, .NET 10 and the [Rust build tools](../../docs/DEVELOPMENT.md).

```powershell
.\scripts\update-piece-themes.ps1
```

The script reads the public catalog, downloads sprites into ignored `artifacts/themes/`, regenerates the pack and manifest, then tests every included theme in C# and Rust. It requires no Chess.com login. Downloads are limited to six concurrent requests. The script reuses cached files whose source URL and SHA-256 match the manifest. Use `-UseCachedCatalog` to rebuild the same snapshot. Review any failed tests before publishing an updated pack.

Run the Rust suite with the original sprites already in `artifacts/themes`. It renders both orientations for every included set, including noisy and highlighted boards.

```powershell
.\scripts\test.ps1 -Themes
```

The optional C# asset-generation tools also have a reference suite.

```powershell
dotnet run --project tests/FishEyes.Tests -c Release -- --theme-tests --sample artifacts/themes --output artifacts/theme-tests/results.json
```

Normal builds use the checked-in pack and need no Chess.com connection. The standard offline test suite includes the actual Band Class screenshot as a regression fixture.
