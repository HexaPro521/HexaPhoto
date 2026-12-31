//! Changes many pictures at once: each becomes a new file, and the old ones stay as they are.
use super::{io, transform};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}}};

/// The kinds that can be made; nothing means the kind that a picture already has.
pub const KINDS: [Option<&str>; 4] = [None, Some("jpg"), Some("png"), Some("webp")];

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// The longest side in pixels. Smaller pictures stay as they are.
    pub side: Option<u32>,
    /// Quarter turns clockwise.
    pub turn: usize,
    pub kind: Option<&'static str>,
    pub quality: u8,
    pub folder: PathBuf,
    /// Put behind each name.
    pub add: String,
}
impl Default for Change { fn default() -> Self { Self { side: Some(1920), turn: 0, kind: None, quality: 90, folder: PathBuf::new(), add: String::new() } } }

/// Where each picture goes. Nothing that exists is written over, and no two get the same name.
pub fn plan(files: &[PathBuf], c: &Change) -> Vec<PathBuf> {
    let mut used = HashSet::new();
    files.iter().map(|f| {
        let e = io::ext(f);
        // Projects and icons become pictures.
        let e = c.kind.unwrap_or(io::EXPORT_EXT.iter().find(|k| **k == e && e != "psd").copied().unwrap_or(match &*e { "jpeg" => "jpg", "tif" => "tiff", _ => "png" }));
        let add: String = c.add.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
        let stem = format!("{}{add}", f.file_stem().unwrap_or_default().to_string_lossy());
        (1..).map(|n| c.folder.join(if n == 1 { format!("{stem}.{e}") } else { format!("{stem} ({n}).{e}") }))
            .find(|p| !p.exists() && used.insert(p.to_string_lossy().to_lowercase())).unwrap()
    }).collect()
}

fn one(from: &Path, to: &Path, c: &Change) -> Result<(), String> {
    let mut d = io::open(from)?;
    for _ in 0..c.turn { transform::rotate90(&mut d, true) }
    if let Some(side) = c.side && d.w.max(d.h) > side {
        let k = side as f64 / d.w.max(d.h) as f64;
        let f = |v: u32| ((v as f64 * k).round() as u32).max(1);
        let (w, h) = (f(d.w), f(d.h));
        transform::resize(&mut d, w, h, transform::Sampling::Bicubic);
    }
    let (bytes, _) = io::encode_as(&mut d, &io::ext(to), c.quality, true)?;
    if to.exists() { return Err("a file with that name has just appeared".into()) }
    io::write_atomic(to, &bytes)
}

/// The work on many pictures, beside the interface.
#[derive(Default)]
pub struct Job { pub total: usize, done: AtomicUsize, stop: AtomicBool, over: AtomicBool, failed: Mutex<Vec<String>> }
impl Job {
    /// `changed` is called after every picture.
    pub fn start(files: Vec<PathBuf>, c: Change, changed: impl Fn() + Send + Sync + 'static) -> Arc<Job> {
        let job = Arc::new(Job { total: files.len(), ..Default::default() });
        let j = job.clone();
        std::thread::spawn(move || {
            let fail = |f: &Path, e: String| j.failed.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{}: {e}", f.file_name().unwrap_or_default().to_string_lossy()));
            if let Err(e) = std::fs::create_dir_all(&c.folder) { fail(&c.folder, e.to_string()) } else {
                let (to, next) = (plan(&files, &c), AtomicUsize::new(0));
                // Two at once: more would need a lot of memory for large photos.
                std::thread::scope(|s| for _ in 0..2 {
                    s.spawn(|| loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = files.get(i).filter(|_| !j.stop.load(Ordering::Relaxed)) else { break };
                        // One damaged file must not end the work on the others.
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| one(f, &to[i], &c))) {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => fail(f, e),
                            Err(_) => fail(f, "it is damaged".into()),
                        }
                        j.done.fetch_add(1, Ordering::Relaxed);
                        changed();
                    });
                });
            }
            j.over.store(true, Ordering::Relaxed);
            changed();
        });
        job
    }
    pub fn done(&self) -> usize { self.done.load(Ordering::Relaxed) }
    pub fn over(&self) -> bool { self.over.load(Ordering::Relaxed) }
    pub fn stop(&self) { self.stop.store(true, Ordering::Relaxed) }
    pub fn failed(&self) -> Vec<String> { self.failed.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn many_pictures() {
        let d = std::env::temp_dir().join(format!("hexaphoto-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("b")).unwrap();
        let img = |w, h| image::RgbImage::from_fn(w, h, |x, _| image::Rgb([if x < w / 2 { 250 } else { 5 }, 100, 5]));
        img(400, 200).save(d.join("a.png")).unwrap();
        img(50, 40).save(d.join("small.jpeg")).unwrap();
        img(300, 600).save(d.join("b/a.png")).unwrap();
        std::fs::write(d.join("bad.png"), b"not a picture").unwrap();
        let files: Vec<PathBuf> = ["a.png", "small.jpeg", "b/a.png", "bad.png"].iter().map(|f| d.join(f)).collect();
        let before: Vec<_> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
        let run = |c: Change| { let j = Job::start(files.clone(), c, || {}); while !j.over() { std::thread::sleep(std::time::Duration::from_millis(5)) } assert_eq!(j.done(), 4); j.failed() };
        let out = d.join("out");
        let failed = run(Change { side: Some(100), folder: out.clone(), turn: 1, ..Default::default() });
        assert!(failed.len() == 1 && failed[0].starts_with("bad.png"), "{failed:?}");
        let size = |f: &str| image::image_dimensions(out.join(f)).unwrap();
        assert_eq!((size("a.png"), size("a (2).png"), size("small.jpg")), ((50, 100), (100, 50), (40, 50)));
        // Turned clockwise, the left side is on top.
        let i = image::open(out.join("a.png")).unwrap().to_rgb8();
        assert!(i.get_pixel(25, 10)[0] > 200 && i.get_pixel(25, 90)[0] < 50);
        // A second time, everything gets new names. Into the folder of the originals, too.
        run(Change { side: None, kind: Some("webp"), folder: d.clone(), add: " web?".into(), ..Default::default() });
        assert_eq!(image::image_dimensions(d.join("a web_.webp")).unwrap(), (400, 200));
        run(Change { side: None, folder: d.clone(), ..Default::default() });
        assert!(d.join("a (2).png").exists() && d.join("a (3).png").exists());
        assert!(files.iter().zip(before).all(|(f, b)| std::fs::read(f).unwrap() == b));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
