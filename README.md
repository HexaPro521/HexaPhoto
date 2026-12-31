# HexaPhoto

A layered image editor for Windows, Linux, macOS, Android and the web, written in Rust. It has its own interface and
artwork and is not affiliated with Adobe. It can read and write layered PSD files.

## Build and run

    cargo build --release
    target\release\hexaphoto.exe [files...]

The result is a single executable that needs nothing installed. Press F1 in the app for all tools and shortcuts.

### 32-bit devices
- **Windows 10:** `cargo build --release --target i686-pc-windows-msvc`, after `rustup target add i686-pc-windows-msvc`.
- **Linux:** `tools/build-linux.sh x86` for Intel and AMD, `tools/build-linux.sh arm32` for ARMv7, such as Raspberry Pi OS 32-bit.
  Both need `cargo-zigbuild` and `zig`, and run on systems with glibc 2.31 or newer.
- **Android:** the APK already includes 32-bit ARM.
- **Limits:** images up to 25 megapixels and 256 MB of undo history, because a 32-bit program gets only 2 to 4 GB of memory.
  On 32-bit Windows, which allows 2 GB, HexaPhoto draws with OpenGL and leaves layers and filters to the processor. Filters
  that need the whole image at once, such as Twirl, may then report too little memory for the largest images.

## What it does

- **Layers**: groups, masks, clipping, locks, opacity and fill, 27 blend modes plus pass-through,
  14 adjustment types (as layers or applied directly), 8 effects, editable text and shapes
- **Tools (32)**: move, marquees, lassos, magic wand, quick selection, crop, eyedropper, spot healing,
  healing, clone, brush, pencil, eraser, bucket, gradient, smudge, blur, sharpen, dodge, burn, sponge,
  pen, text, five shapes, hand, zoom
- **Rulers and grid**: View > Show rulers (Ctrl+R) and Show grid (Ctrl+')
- **Image > Looks**: ten ready-made looks, such as Faded film or Teal and orange. They are layers of their own, so the
  picture stays as it is. Choose another one to compare; the group's opacity makes a look weaker.
- **Image > Size for sharing**, **Passport photos** and **Frame**: the usual sizes, a sheet of photos to print, and edges.
- **Image > Rotate by angle > Find the horizon** levels a photo and cuts off the empty corners.
- **Image > Colors of the picture to swatches** takes the most important colors from a photo.
- **File > Change many pictures**: makes them smaller, turns them and saves them as another kind, all at once, as new
  files in a folder you choose. Not in the browser or on phones, which hand out files only one by one
- **Guide lines**: drag one out of a ruler, move it with the move tool, drag it back to remove it. What you move, select,
  crop or draw as a shape stops at them and at the edges of the image; hold Ctrl to prevent that
- **Mirror painting**: brushes can paint the mirror image too, left and right, top and bottom, or both
- **Animation**: a frame timeline with playback, in-between frames, faint neighboring frames, and a time for each frame;
  opens animated GIF, PNG and WebP, and exports animated GIF and PNG
- **Free transform**: scale, rotate, flip and perspective distort
- **Filters (33)**: blur, sharpen, noise, distort, pixelate, stylize, light and render, with live preview
- **Files**: `.hexaphoto` projects (older versions: `.hexa`), layered PSD, PNG, JPEG, WebP, BMP, TIFF, GIF, TGA; opens ICO
- Undo history of 80 steps, autosave every 90 seconds with crash recovery, pen pressure

## Graphics card
The window, layer blending, adjustments and filters run on the graphics card through Vulkan, DirectX 12 or Metal.
HexaPhoto picks the fastest card by itself; View > Graphics shows the choice and changes it.

- The processor still handles small updates such as brush strokes, medians with a radius above 8, and anything the
  card can't do or has no memory for. Built-in graphics chips also leave a few heavy filters to the processor.
- If a graphics driver crashes during start-up, the next start switches to OpenGL without GPU processing (macOS: Metal without it).
- The website draws with WebGL and runs layers and filters on the processor.
- `cargo test --release --test gpu speed -- --ignored --nocapture` compares speeds. Set `HEXAPHOTO_API` to `vulkan`,
  `dx12` or `metal`, and `HEXAPHOTO_GPU` to part of a card's name, to choose what it measures.

## Animation
- Frames remember which layers show, their opacity and where they were moved. Pixels, text and effects belong to the layer, so
  painting on a layer changes every frame that shows it. "+ Drawing" adds a frame with its own empty layer.
- New layers and adjustment layers show in all frames. "Show layer in all frames" copies one frame's settings to the rest.
- Up to 500 frames. GIF has 256 colors per frame and no soft edges; animated PNG keeps both. PSD keeps only the current frame.
- View > Interface animations turns moving menus, panels and zooming off. By default it follows the system's reduced-motion
  setting on Windows, Android and the web.

## Known limits

- 8 bits per channel, RGB. 16-bit files are converted to 8-bit when opened.
- No color management (ICC profiles are ignored), CMYK, smart objects, actions, RAW or video.
- PSD import reads text and shapes as pixels, and skips adjustment layers and effects.
  PSD export turns text, shapes and effects into pixels and leaves adjustment layers out of the
  layer list (the merged preview includes them). HexaPhoto tells you when this happens.
- Text has basic layout only: no ligatures, right-to-left or complex scripts.

## Code

- `src/engine`: image engine with no UI dependency (tiles, compositing, painting, filters, files)
- `src/engine/gpu`: the same compositing and filters as shaders; the processor code defines the correct result
- `src/ui`: interface built on egui
- `tests/engine.rs`, `tests/ui.rs`, `tests/gpu.rs`: `cargo test` runs all three; the UI tests drive the real app off-screen, and
  the GPU tests compare the card's results with the processor's

Preferences and recovery files live in `%LOCALAPPDATA%\HexaPhoto` on Windows,
`~/.local/share/hexaphoto` on Linux and `~/Library/Application Support/HexaPhoto` on macOS.

## Linux and macOS
- **Linux:** `tools/build-linux.sh` writes a `.deb` and a `.tar.gz` for 64-bit Intel and AMD PCs (see above for 32-bit). The `.tar.gz` has an `install.sh` for other distributions.
- **macOS 11 or newer:** `tools/build-macos.sh` writes a `.dmg` for Apple silicon and Intel. It isn't notarized by Apple, so the first launch needs System Settings > Privacy & Security > Open Anyway. Set `SIGN_IDENTITY` to sign with a Developer ID.
- On a Mac, Cmd replaces Ctrl. Open images from inside the app or by dragging them onto its window; Finder's "Open With" is not supported.
- The "Linux and macOS" GitHub workflow tests and packages both when run by hand, for a `v*` tag, or for a `build/...` branch.

## Website and Android
All versions share `src/engine` and `src/ui`; `src/platform.rs` holds the differences.

- **Website:** `powershell -ExecutionPolicy Bypass -File tools\build-web.ps1` writes `web\dist`, which any static host can serve. You can also open `web\dist\index.html` directly; keep the whole folder together. `offline.js` is only used that way, so a host does not need it.
- **Live site:** https://hexapro521.github.io/HexaPhoto/. `..\release.ps1 HexaPhoto -For web`, then `..\release.ps1 HexaPhoto -Site`, updates it.
- **Android 8 or newer:** `powershell -ExecutionPolicy Bypass -File tools\build-android.ps1` writes `dist\HexaPhoto.apk`, signed with the local debug key. Pass `-Keystore` and `-KeyAlias` for a store release, and `-Abi arm64-v8a` for a faster build.
- **Touch:** two fingers pan and zoom. "Set source" and "Distort" in the options bar replace Alt+click and Ctrl+drag.
- **Limits there:** images up to 50 megapixels and about 700 MB of undo history. The website runs filters on one thread and has only its bundled fonts, plus any added with File > Add font file.

## Releases

`release.ps1` in the folder above this one makes the downloads of every Hexa app in the same way:

    ..\release.ps1 HexaPhoto

They go to `Releases\HexaPhoto\<version>` there, as `HexaPhoto-<version>-<system>`, with their checksums.
The look (colours, fonts, the gradient, icons) is shared too: change it in `Shared\hexa-ui`, then run
`Shared\sync.ps1`, which updates the copy in `vendor/hexa-ui`.

## Licence

HexaPhoto is free and open source under the [BSD Zero Clause License](LICENSE): use it, change it, share it or sell it, for any
purpose. Naming the author is welcome, but not needed. Libraries and fonts by other people keep their own licences, which are
in [THIRD-PARTY.txt](THIRD-PARTY.txt); pass that file on with the app.
