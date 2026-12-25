//! Opening and saving: native projects, PSD, and common image formats.
use super::compose;
use super::doc::*;
use super::psd;
use super::anim;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"HEXAPHO1";
/// The app's own file type. Older versions called it `.hexa`.
pub const EXT: &str = hexa_ui::PHOTO.ext;
pub const OPEN_EXT: &[&str] = &[EXT, "hexa", "psd", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "tga", "ico"];
pub const EXPORT_EXT: &[&str] = &["png", "jpg", "webp", "bmp", "tiff", "gif", "tga", "psd"];

pub fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
/// Writes through a temporary file so a failed save never destroys the original.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut t = path.as_os_str().to_owned();
    t.push(".saving");
    let tmp = PathBuf::from(t);
    let r = fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, path));
    if r.is_err() { let _ = fs::remove_file(&tmp); }
    r.map_err(|e| format!("Could not write {}: {e}", path.display()))
}
pub fn encode_native(d: &Document) -> Result<Vec<u8>, String> {
    let mut out = MAGIC.to_vec();
    let mut z = BufWriter::new(flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::fast()));
    d.serialize(&mut rmp_serde::Serializer::new(&mut z).with_struct_map()).map_err(|e| e.to_string())?;
    z.flush().map_err(|e| e.to_string())?;
    z.into_inner().map_err(|e| e.to_string())?.finish().map_err(|e| e.to_string())?;
    Ok(out)
}
pub fn decode_native(b: &[u8]) -> Result<Document, String> {
    let body = b.strip_prefix(MAGIC.as_slice()).ok_or("Not a HexaPhoto project")?;
    let mut raw = vec![];
    flate2::read::ZlibDecoder::new(body).take(16 << 30).read_to_end(&mut raw).map_err(|e| format!("Damaged project: {e}"))?;
    let mut d = Document::deserialize(&mut rmp_serde::Deserializer::from_read_ref(&raw)).map_err(|e| format!("Damaged project: {e}"))?;
    if d.w == 0 || d.h == 0 || d.w > MAX_DIM || d.h > MAX_DIM { return Err("Unsupported canvas size".into()) }
    check_size(d.w, d.h)?;
    // Ids are process-wide, so give loaded layers fresh ones.
    let act = d.active;
    let mut new_act = 0;
    let mut ids = std::collections::BTreeMap::new();
    d.layers.iter_mut().for_each(|l| l.visit_mut(&mut |l| { let old = l.id; l.id = new_id(); ids.insert(old, l.id); if old == act { new_act = l.id } }));
    d.active = if new_act != 0 { new_act } else { d.layers.last().map_or(0, |l| l.id) };
    d.anim.rename(&ids);
    d.anim.frame = d.anim.frame.min(d.anim.len().saturating_sub(1));
    Ok(d)
}
pub fn open(path: &Path) -> Result<Document, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
    decode(&bytes, path)
}
pub fn check_size(w: u32, h: u32) -> Result<(), String> {
    if w as u64 * h as u64 > crate::platform::MAX_PIXELS { return Err(format!("{w} × {h} pixels is more than this device can edit (limit: {} megapixels)", crate::platform::MAX_PIXELS / 1_000_000)) }
    Ok(())
}
/// Decodes a file held in memory; `path` supplies its name and extension.
pub fn decode(bytes: &[u8], path: &Path) -> Result<Document, String> {
    if bytes.starts_with(MAGIC) { return decode_native(bytes) }
    if bytes.starts_with(b"8BPS") { return psd::read(bytes) }
    let name = path.file_stem().map_or("Image".into(), |s| s.to_string_lossy().into_owned());
    let err = |e: &dyn std::fmt::Display| format!("Could not read {}: {e}", path.display());
    let mut r = ImageReader::new(Cursor::new(bytes));
    if let Ok(f) = ImageFormat::from_path(path) { r.set_format(f) }
    let mut r = r.with_guessed_format().map_err(|e| err(&e))?;
    r.limits({ let mut l = image::Limits::default(); l.max_image_width = Some(MAX_DIM); l.max_image_height = Some(MAX_DIM); l.max_alloc = Some(8 << 30); l });
    if let Some(d) = decode_frames(bytes, r.format(), &name).map_err(|e| err(&e))? { return Ok(d) }
    let mut dec = r.into_decoder().map_err(|e| err(&e))?;
    check_size(dec.dimensions().0, dec.dimensions().1)?;
    let orient = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec).map_err(|e| err(&e))?;
    img.apply_orientation(orient);
    let img = img.into_rgba8();
    Ok(Document::from_pixels(img.width(), img.height(), bytemuck::cast_slice(img.as_raw()), &name))
}
/// Reads animated GIF, PNG and WebP files; `None` means the file is a still image.
fn decode_frames(bytes: &[u8], format: Option<ImageFormat>, name: &str) -> Result<Option<Document>, String> {
    let s = |e: image::ImageError| e.to_string();
    let limits = || { let mut l = image::Limits::default(); l.max_image_width = Some(MAX_DIM); l.max_image_height = Some(MAX_DIM); l.max_alloc = Some(8 << 30); l };
    use image::metadata::LoopCount;
    let times = |l: LoopCount| match l { LoopCount::Infinite => 0, LoopCount::Finite(n) => n.get() };
    let src = Cursor::new(bytes);
    // Checks the size before any frame is unpacked.
    let start = |(w, h): (u32, u32)| check_size(w, h).map(|_| anim::FrameBuilder::new(w, h));
    let (plays, mut b, frames) = match format {
        Some(ImageFormat::Gif) => { let mut d = image::codecs::gif::GifDecoder::new(src).map_err(s)?; d.set_limits(limits()).map_err(s)?; let b = start(d.dimensions())?; 
            // GIF counts repeats after the first play, and plays once without a count.
            let has = |t: &[u8]| bytes.windows(t.len()).any(|w| w == t);
            let plays = match d.loop_count() { _ if !has(b"NETSCAPE2.0") && !has(b"ANIMEXTS1.0") => 1, LoopCount::Infinite => 0, LoopCount::Finite(n) => n.get() + 1 };
            (plays, b, d.into_frames())
        }
        Some(ImageFormat::Png) => {
            let d = image::codecs::png::PngDecoder::with_limits(src, limits()).map_err(s)?;
            if !d.is_apng().map_err(s)? { return Ok(None) }
            let b = start(d.dimensions())?;
            let d = d.apng().map_err(s)?;
            (times(d.loop_count()), b, d.into_frames())
        }
        Some(ImageFormat::WebP) => { let d = image::codecs::webp::WebPDecoder::new(src).map_err(s)?; if !d.has_animation() { return Ok(None) } let b = start(d.dimensions())?; (times(d.loop_count()), b, d.into_frames()) }
        _ => return Ok(None),
    };
    let mut note = None;
    for f in frames {
        let f = match f { Ok(f) => f, Err(e) if b.is_empty() => return Err(s(e)), Err(_) => { note = Some(format!("The file is damaged after frame {}", b.len())); break } };
        if b.len() >= anim::MAX_FRAMES || b.bytes > crate::platform::ANIMATION_BYTES { note = Some(format!("Only the first {} frames fit", b.len())); break }
        let (n, d) = f.delay().numer_denom_ms();
        let ms = (n as f32 / d.max(1) as f32).round() as u32;
        // Browsers show frames without a sensible time for a tenth of a second.
        b.push(bytemuck::cast_slice(f.buffer().as_raw()), if ms < anim::MIN_MS { 100 } else { ms });
    }
    if b.is_empty() { return Err("it has no frames".into()) }
    let mut d = b.finish(name, plays);
    d.note = note;
    Ok(Some(d))
}
/// Saves by extension. Returns notes about anything the format could not keep.
pub fn save(doc: &mut Document, path: &Path, quality: u8) -> Result<Vec<String>, String> {
    let (bytes, notes) = encode(doc, &ext(path), quality)?;
    write_atomic(path, &bytes).map(|_| notes)
}
/// Encodes to the format named by a file extension.
pub fn encode(doc: &mut Document, e: &str, quality: u8) -> Result<(Vec<u8>, Vec<String>), String> { encode_as(doc, e, quality, e == "gif") }
/// Whether a format can hold an animation.
pub fn animates(e: &str) -> bool { matches!(e, "gif" | "png") }
/// Like `encode`; `animate` writes every frame where the format allows it.
pub fn encode_as(doc: &mut Document, e: &str, quality: u8, animate: bool) -> Result<(Vec<u8>, Vec<String>), String> {
    doc.sync();
    doc.prepare();
    if animate && doc.animated() && animates(e) { return Ok((if e == "gif" { anim::encode_gif(doc)? } else { anim::encode_apng(doc)? }, vec![])) }
    match e {
        EXT | "hexa" => return Ok((encode_native(doc)?, vec![])),
        "psd" => return psd::write(doc).map(|(b, mut n)| { if doc.animated() { n.push("Animation: only the current frame is shown".into()) } (b, n) }),
        _ => {}
    }
    let data = compose::composite(doc, doc.rect());
    let img = image::RgbaImage::from_raw(doc.w, doc.h, bytemuck::cast_slice(&data).to_vec()).ok_or("Image size mismatch")?;
    let mut out = Cursor::new(vec![]);
    let err = |e: image::ImageError| format!("Export failed: {e}");
    if matches!(e, "jpg" | "jpeg") {
        // JPEG has no alpha: place the image on white.
        let mut rgb = image::RgbImage::new(doc.w, doc.h);
        for (o, p) in rgb.pixels_mut().zip(img.pixels()) {
            let a = p[3] as u32;
            o.0 = std::array::from_fn(|i| ((p[i] as u32 * a + 255 * (255 - a) + 127) / 255) as u8);
        }
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).encode_image(&rgb).map_err(err)?;
    } else {
        let f = ImageFormat::from_extension(e).ok_or_else(|| format!("Unknown file type \".{e}\""))?;
        DynamicImage::ImageRgba8(img).write_to(&mut out, f).map_err(err)?;
    }
    Ok((out.into_inner(), vec![]))
}
