# HexaPhoto

A layered image editor for Windows, written in Rust. It has its own interface and
artwork and is not affiliated with Adobe. It can read and write layered PSD files.

## Build and run

    cargo build --release
    target\release\hexaphoto.exe [files...]

The result is a single executable. Press F1 in the app for all tools and shortcuts.

## What it does

- **Layers**: groups, masks, clipping, locks, opacity and fill, 27 blend modes plus pass-through,
  14 adjustment types (as layers or applied directly), 8 effects, editable text and shapes
- **Tools (32)**: move, marquees, lassos, magic wand, quick selection, crop, eyedropper, spot healing,
  healing, clone, brush, pencil, eraser, bucket, gradient, smudge, blur, sharpen, dodge, burn, sponge,
  pen, text, five shapes, hand, zoom
- **Free transform**: scale, rotate, flip and perspective distort
- **Filters (33)**: blur, sharpen, noise, distort, pixelate, stylize, light and render, with live preview
- **Files**: `.hexa` projects, layered PSD, PNG, JPEG, WebP, BMP, TIFF, GIF, TGA; opens ICO
- Undo history of 80 steps, autosave every 90 seconds with crash recovery, pen pressure

## Known limits

- 8 bits per channel, RGB. 16-bit files are converted to 8-bit when opened.
- No color management (ICC profiles are ignored), CMYK, smart objects, actions, RAW or animation.
- PSD import reads text and shapes as pixels, and skips adjustment layers and effects.
  PSD export turns text, shapes and effects into pixels and leaves adjustment layers out of the
  layer list (the merged preview includes them). HexaPhoto tells you when this happens.
- Text has basic layout only: no ligatures, right-to-left or complex scripts.

## Code

- `src/engine`: image engine with no UI dependency (tiles, compositing, painting, filters, files)
- `src/ui`: desktop interface built on egui
- `tests/engine.rs`, `tests/ui.rs`: `cargo test` runs both; the UI tests drive the real app off-screen

Preferences and recovery files live in `%LOCALAPPDATA%\HexaPhoto`.

## Website and Android
All versions share `src/engine` and `src/ui`; `src/platform.rs` holds the differences.

- **Website:** `powershell -ExecutionPolicy Bypass -File tools\build-web.ps1` writes `web\dist`, which any static host can serve. Try it with `python -m http.server 8080 -d web\dist`. It cannot be opened as a plain file.
- **Android 8 or newer:** `powershell -ExecutionPolicy Bypass -File tools\build-android.ps1` writes `dist\HexaPhoto.apk`, signed with the local debug key. Pass `-Keystore` and `-KeyAlias` for a store release, and `-Abi arm64-v8a` for a faster build.
- **Touch:** two fingers pan and zoom. "Set source" and "Distort" in the options bar replace Alt+click and Ctrl+drag.
- **Limits there:** images up to 50 megapixels and about 700 MB of undo history. The website runs filters on one thread and has only its bundled fonts, plus any added with File > Add font file.
