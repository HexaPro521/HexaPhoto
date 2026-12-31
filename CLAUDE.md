# HexaPhoto

HexaPhoto is a layered image editor for Windows, Linux, macOS, Android and the web, written in Rust with egui/eframe.
It is one of the Hexa apps, which look and work alike. `README.md` says what it can do.

## Code
- `src/engine`: the image engine, without any interface: tiles, compositing, painting, filters, files.
- `src/engine/ready.rs`: looks, frames, the horizon, sizes for sharing, passport photos.
- `src/engine/gpu`: the same compositing and filters as shaders. The processor code defines the correct result.
- `src/ui`: the interface. `src/platform.rs`: what differs between systems. `web/`, `android/`: those versions.

## Checks
- Run `cargo test` before every commit and, after touching `#[cfg]` lines or web code, build the website.
- `tests/engine.rs`, `tests/ui.rs` (off-screen) and `tests/gpu.rs` (compares the graphics card with the processor).
- Website: `tools/build-web.ps1`. Android: `tools/build-android.ps1`.

## Rules
- A change to a filter or blend mode has to be made in the processor code and in the shader.
- The version is also in `android/AndroidManifest.xml` (raise `versionCode` too), `android/Cargo.toml` and `web/Cargo.toml`.
- Its files end in `.hexaphoto`. Older `.hexa` files must keep opening.
- The look comes from `vendor/hexa-ui`, a copy of the shared `Software\Shared\hexa-ui`. Never edit the copy: change the
  shared one and run `Software\Shared\sync.ps1`. Without that folder, leave the shared look as it is and say so.
- For colours use `hexa_ui::Palette` or this app's own theme constants. Dark is the default and greys stay neutral.
- Releases and the website are made only with `Software\release.ps1`. Raise the version in `Cargo.toml` first.
- Commit every finished change once its tests pass. Push and publish only when asked.
- The `target` folder holds only build output.
- The code is public, under 0BSD (`LICENSE`): commit no private data, addresses or keys. After changing a library or font, run
  `python -X utf8 Shared/licence/make.py <App>` in the `Software` folder, which renews `THIRD-PARTY.txt`.
