<h1 align="center"><img src="assets/branding/app-icon.png" width="40" alt=""> FishEyes</h1>

<p align="center">
  Offline chess analysis for Windows x64 · Rust · Stockfish 19<br>
  <a href="https://github.com/Ikkyuuuu/FishEyes/releases/latest">Download the latest release</a> ·
  <a href="https://github.com/Ikkyuuuu/FishEyes/actions/workflows/build.yml">Windows builds</a> ·
  <a href="docs/releases/v4.0.0.md">What's new in v4.0.0</a>
</p>

FishEyes reads a 2D chessboard on your screen and draws a suggested move for each side. Open a position from a game you're reviewing, switch analysis on, and check the detected pieces in the preview. Screen captures and positions stay on your PC.

<p align="center">
  <img src="docs/images/move-arrows.png" width="64%" alt="Starting position with a blue e2 to e4 arrow and an orange e7 to e5 arrow">
  <img src="docs/images/rust-panel.png" width="32%" alt="FishEyes panel with analysis on, target depth 12 and the detected board expanded">
</p>

**Blue assumes White to move. Orange assumes Black to move.** Both suggestions start from the position on screen. In this example, White could play **e2 → e4** or Black could play **e7 → e5** if it were Black's turn.

## Get started

1. Download **FishEyes.exe** from [Releases](https://github.com/Ikkyuuuu/FishEyes/releases) and open it. For the latest build from source, extract the **FishEyes-win-x64** artifact from a successful [Windows build](https://github.com/Ikkyuuuu/FishEyes/actions/workflows/build.yml).
2. Keep the entire board visible on one display. Drag the FishEyes header to move the panel out of the way.
3. Choose a **Target depth** from 1 to 40 and switch **On**. The first analysis takes a little longer while FishEyes unpacks Stockfish.
4. Expand **Detected board** to check the pieces and orientation. The preview uses Neo pieces regardless of the skin on screen.

<img src="docs/images/rust-switch.png" width="168" alt="Off with the slider on the left and On with the slider on the right">

Switch **Off** to cancel analysis and clear the arrows and preview. Use **Tab** to move between controls and **Space** to activate the focused button. You can also type a depth and press **Enter**.

For screenshots, save **FishEyes-Window.cmd** from the same release alongside the EXE. Close FishEyes and open the launcher. Window mode shows the arrows inside the preview so you can capture the panel.

## Board recognition

FishEyes automatically recognizes **[99 Chess.com piece sets](assets/themes/README.md)**, including Endgame Heroes, Grand Chess Auto, Trap Door and Yaro Wood. All templates are bundled. The Rust scanner passed 198 board tests covering both orientations.

The scanner waits for two matching, reliable observations before analysis. It can read through some highlights, review badges and planning arrows. If the preview says **Uncertain**, clear any marks covering pieces and make sure all four corners are visible.

<details>
<summary>See a Band Class board with move suggestions</summary>

![Band Class board showing a blue knight move from c3 to d5 and an orange pawn move from c7 to c6](docs/images/move-arrows-band-class.png)

</details>

3D, blindfold, checkers and identical artwork for both sides are unsupported. Sparse endgames can confuse orientation. A screenshot cannot establish castling or en passant rights, so suggestions omit those moves.

## Performance

The Rust rewrite reuses the last detection when the board is unchanged. After a move, it can reuse individual squares and check the last matching skin first.

| Median recognition time | C# reference | Rust |
| --- | ---: | ---: |
| Same board on every scan | 225.41 ms | 0.51 ms |
| Alternating between the start and 1. e4 | 201.70 ms | 21.09 ms |

On one Windows x64 PC, the changed-board test ran **9.6× faster** in Rust. Each result is the median of 31 scans of the Band Class fixture after five warm-ups. These measurements exclude desktop capture, drawing and engine search. [Reproduce the benchmark](docs/DEVELOPMENT.md#measuring-recognition).

Stockfish gets up to **500 ms per side**. The panel shows the depth each search actually reached. FishEyes cancels outdated searches when the position changes and saves completed results locally for reuse.

## Build from source

Use Windows x64, PowerShell 7 and stable Rust with the MSVC build tools and Windows SDK. See the [development guide](docs/DEVELOPMENT.md) for GNU toolchain setup, tests and the optional C# reference tools.

```powershell
.\scripts\build.ps1 -Test
.\FishEyes.exe
```

The first build downloads missing dependencies and checks the pinned Stockfish and ONNX Runtime binaries. The app then works offline. The distribution folder is `artifacts/publish/rust-win-x64`. Keep the included notices with the executable when sharing it.

[Engine packaging](assets/engine/README.md) · [Recognition model](assets/models/README.md) · [Third-party notices](licenses/README.txt)
