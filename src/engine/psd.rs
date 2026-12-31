//! Layered PSD import and export (8/16-bit RGB and greyscale).
use super::blend::BlendMode;
use super::compose;
use super::doc::*;
use super::tiles::*;
use flate2::read::ZlibDecoder;
use std::io::Read;

struct Rd<'a> { b: &'a [u8], i: usize }
type R<T> = Result<T, String>;
impl<'a> Rd<'a> {
    fn new(b: &'a [u8]) -> Self { Self { b, i: 0 } }
    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let e = self.i.checked_add(n).filter(|e| *e <= self.b.len()).ok_or("Unexpected end of PSD file")?;
        let s = &self.b[self.i..e];
        self.i = e;
        Ok(s)
    }
    fn left(&self) -> usize { self.b.len() - self.i }
    fn u8(&mut self) -> R<u8> { Ok(self.take(1)?[0]) }
    fn u16(&mut self) -> R<u16> { let s = self.take(2)?; Ok(u16::from_be_bytes([s[0], s[1]])) }
    fn u32(&mut self) -> R<u32> { let s = self.take(4)?; Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]])) }
    fn i32(&mut self) -> R<i32> { Ok(self.u32()? as i32) }
    fn block(&mut self) -> R<Rd<'a>> { let n = self.u32()? as usize; Ok(Rd::new(self.take(n)?)) }
    fn rect(&mut self) -> R<IRect> { let (t, l, b, r) = (self.i32()?, self.i32()?, self.i32()?, self.i32()?); Ok(IRect::new(l, t, r, b)) }
}
fn unpack(mut s: &[u8], out: &mut Vec<u8>, n: usize) -> R<()> {
    let end = out.len() + n;
    while out.len() < end {
        let (&c, rest) = s.split_first().ok_or("Damaged RLE data")?;
        s = rest;
        if c < 128 {
            let k = c as usize + 1;
            if s.len() < k { return Err("Damaged RLE data".into()) }
            out.extend_from_slice(&s[..k]);
            s = &s[k..];
        } else if c > 128 {
            let (&v, rest) = s.split_first().ok_or("Damaged RLE data")?;
            s = rest;
            out.resize(out.len() + 257 - c as usize, v);
        }
    }
    out.truncate(end);
    Ok(())
}
/// Decodes `planes` consecutive planes sharing one compression header into 8-bit samples.
fn planes(r: &mut Rd, w: usize, h: usize, n: usize, depth: usize) -> R<Vec<u8>> {
    let row = w * depth / 8;
    let total = row * h * n;
    let mut raw = Vec::new();
    match r.u16()? {
        0 => raw = r.take(total)?.to_vec(),
        1 => {
            let c: Vec<usize> = (0..h * n).map(|_| r.u16().map(usize::from)).collect::<R<_>>()?;
            for k in c { unpack(r.take(k)?, &mut raw, row)? }
        }
        k @ (2 | 3) => {
            ZlibDecoder::new(r.take(r.left())?).take(total as u64).read_to_end(&mut raw).map_err(|e| e.to_string())?;
            if raw.len() != total { return Err("Damaged ZIP channel".into()) }
            if k == 3 && row > 0 {
                for l in raw.chunks_mut(row) {
                    if depth == 16 {
                        for x in 1..w {
                            let a = u16::from_be_bytes([l[2 * x - 2], l[2 * x - 1]]);
                            let v = u16::from_be_bytes([l[2 * x], l[2 * x + 1]]).wrapping_add(a).to_be_bytes();
                            l[2 * x..2 * x + 2].copy_from_slice(&v);
                        }
                    } else {
                        for x in 1..w { l[x] = l[x].wrapping_add(l[x - 1]) }
                    }
                }
            }
        }
        k => return Err(format!("Unknown PSD compression {k}")),
    }
    Ok(if depth == 16 { raw.chunks(2).map(|c| c[0]).collect() } else { raw })
}

pub fn read(b: &[u8]) -> R<Document> {
    let mut r = Rd::new(b);
    if r.take(4)? != b"8BPS" { return Err("Not a PSD file".into()) }
    if r.u16()? != 1 { return Err("Large-format PSB files are not supported".into()) }
    r.take(6)?;
    let nch = r.u16()? as usize;
    let (h, w, depth, mode) = (r.u32()?, r.u32()?, r.u16()? as usize, r.u16()?);
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || nch == 0 || nch > 56 { return Err("Unsupported PSD dimensions".into()) }
    super::io::check_size(w, h)?;
    if !matches!(depth, 8 | 16) { return Err(format!("{depth}-bit PSD files are not supported")) }
    let gray = match mode { 1 => true, 3 => false, _ => return Err("Only RGB and greyscale PSD files are supported; convert the file to RGB first".into()) };
    r.block()?;
    let mut res = r.block()?;
    let mut dpi = 72.0;
    while res.left() >= 12 {
        if res.take(4)? != b"8BIM" { break }
        let id = res.u16()?;
        let n = res.u8()? as usize;
        res.take(n + (n + 1) % 2)?;
        let len = res.u32()? as usize;
        let d = res.take(len)?;
        if len % 2 == 1 && res.left() > 0 { res.take(1)?; }
        if id == 1005 && len >= 4 { dpi = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) as f32 / 65536.0 }
    }
    let mut lm = r.block()?;
    let mut layers = vec![];
    if lm.left() >= 4 {
        let mut info = lm.block()?;
        if info.left() >= 2 { layers = read_layers(&mut info, depth, gray)? }
        if layers.is_empty() && lm.left() >= 4 {
            lm.block()?;
            while lm.left() >= 12 {
                let sig = lm.take(4)?;
                if sig != b"8BIM" && sig != b"8B64" { break }
                let key = lm.take(4)?;
                let mut d = lm.block()?;
                let pad = (4 - lm.i % 4) % 4;
                lm.take(pad.min(lm.left()))?;
                if key == b"Lr16" && d.left() > 2 { layers = read_layers(&mut d, depth, gray)? }
            }
        }
    }
    if layers.is_empty() {
        let n = nch.min(if gray { 2 } else { 4 });
        let (w, h) = (w as usize, h as usize);
        let p = planes(&mut r, w, h, nch, depth)?;
        let at = |c: usize, i: usize| p[c * w * h + i];
        let px: Vec<[u8; 4]> = (0..w * h).map(|i| if gray { let g = at(0, i); [g, g, g, if n > 1 { at(1, i) } else { 255 }] } else if n < 3 { [at(0, i), 0, 0, 255] } else { [at(0, i), at(1, i), at(2, i), if n > 3 { at(3, i) } else { 255 }] }).collect();
        layers.push(Layer::raster("Background", TileMap::from_vec(IRect::new(0, 0, w as i32, h as i32), &px, [0; 4])));
    }
    let active = layers.last().map_or(0, |l| l.id);
    Ok(Document { w, h, dpi: if dpi.is_finite() && dpi > 0.0 { dpi } else { 72.0 }, layers, active, anim: Default::default(), guides: Default::default(), sel: None, note: None })
}
struct Rec { rect: IRect, ch: Vec<(i16, usize)>, layer: Layer, mask: Option<(IRect, u8, bool)>, section: u32 }

fn read_layers(r: &mut Rd, depth: usize, gray: bool) -> R<Vec<Layer>> {
    let n = (r.u16()? as i16).unsigned_abs();
    let mut recs = vec![];
    for _ in 0..n {
        let rect = r.rect()?;
        if rect.w() > MAX_DIM as i32 || rect.h() > MAX_DIM as i32 || rect.x0.unsigned_abs() > 1 << 20 || rect.y0.unsigned_abs() > 1 << 20 { return Err("Unsupported PSD layer size".into()) }
        if !rect.is_empty() { super::io::check_size(rect.w() as u32, rect.h() as u32)? }
        let nc = r.u16()?;
        let ch = (0..nc).map(|_| Ok((r.u16()? as i16, r.u32()? as usize))).collect::<R<Vec<_>>>()?;
        r.take(4)?;
        let mode = BlendMode::from_psd(r.take(4)?).unwrap_or_default();
        let (op, clip, flags) = (r.u8()?, r.u8()?, r.u8()?);
        r.take(1)?;
        let mut ex = r.block()?;
        let mut m = ex.block()?;
        let mask = if m.left() >= 18 { let q = m.rect()?; Some((q, m.u8()?, m.u8()? & 2 == 0)) } else { None };
        ex.block()?;
        let nl = ex.u8()? as usize;
        let mut name = String::from_utf8_lossy(ex.take(nl)?).into_owned();
        ex.take(((4 - (nl + 1) % 4) % 4).min(ex.left()))?;
        let (mut section, mut fill, mut smode) = (0, 1.0, None);
        while ex.left() >= 12 {
            let sig = ex.take(4)?;
            if sig != b"8BIM" && sig != b"8B64" { break }
            let key = ex.take(4)?;
            let mut d = ex.block()?;
            if d.b.len() % 2 == 1 && ex.left() > 0 { ex.take(1)?; }
            match key {
                b"luni" => { let n = d.u32()? as usize; let u: Vec<u16> = (0..n.min(d.left() / 2)).map(|_| d.u16()).collect::<R<_>>()?; name = String::from_utf16_lossy(&u).trim_end_matches('\0').into() }
                b"lsct" => { section = d.u32()?; if d.left() >= 8 { d.take(4)?; smode = BlendMode::from_psd(d.take(4)?) } }
                b"iOpa" => fill = d.u8()? as f32 / 255.0,
                _ => {}
            }
        }
        let mut layer = Layer::raster(name, Pixels::blank());
        layer.mode = smode.unwrap_or(mode);
        layer.opacity = op as f32 / 255.0;
        layer.fill = fill;
        layer.clip = clip != 0;
        layer.visible = flags & 2 == 0;
        layer.lock_alpha = flags & 1 != 0;
        recs.push(Rec { rect, ch, layer, mask, section });
    }
    let mut stack: Vec<Vec<Layer>> = vec![vec![]];
    for mut q in recs {
        let len = q.rect.len();
        let mut px = vec![[0, 0, 0, 255u8]; len];
        for (id, n) in q.ch {
            let mut d = Rd::new(r.take(n)?);
            if n < 2 { continue }
            if id == -2 {
                if let Some((mr, def, on)) = q.mask {
                    if mr.w() > MAX_DIM as i32 || mr.h() > MAX_DIM as i32 { return Err("Unsupported PSD mask size".into()) }
                    if !mr.is_empty() { super::io::check_size(mr.w() as u32, mr.h() as u32)? }
                    let v = if mr.is_empty() { vec![] } else { planes(&mut d, mr.w() as usize, mr.h() as usize, 1, depth)? };
                    q.layer.mask = Some(LayerMask { map: TileMap::from_vec(if mr.is_empty() { IRect::EMPTY } else { mr }, &v, def), enabled: on });
                }
                continue;
            }
            if len == 0 || !(-1..=2).contains(&id) { continue }
            let v = planes(&mut d, q.rect.w() as usize, q.rect.h() as usize, 1, depth)?;
            for (p, v) in px.iter_mut().zip(v) {
                match id { -1 => p[3] = v, 0 if gray => (p[0], p[1], p[2]) = (v, v, v), _ if gray => {}, c => p[c as usize] = v }
            }
        }
        match q.section {
            3 => stack.push(vec![]),
            1 | 2 => {
                let children = if stack.len() > 1 { stack.pop().unwrap_or_default() } else { vec![] };
                q.layer.kind = LayerKind::Group { children, open: q.section == 1 };
                stack.last_mut().ok_or("Damaged layer groups")?.push(q.layer);
            }
            _ => {
                px.iter_mut().filter(|p| p[3] == 0).for_each(|p| *p = [0; 4]);
                if len > 0 { q.layer.kind = LayerKind::Raster(TileMap::from_vec(q.rect, &px, [0; 4])) }
                stack.last_mut().ok_or("Damaged layer groups")?.push(q.layer);
            }
        }
    }
    Ok(stack.into_iter().flatten().collect())
}

fn pack(row: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < row.len() {
        let run = row[i..].iter().take(128).take_while(|v| **v == row[i]).count();
        if run >= 3 {
            out.extend([(257 - run) as u8, row[i]]);
            i += run;
            continue;
        }
        let s = i;
        while i < row.len() && i - s < 128 && !(i + 2 < row.len() && row[i] == row[i + 1] && row[i] == row[i + 2]) { i += 1 }
        out.push((i - s - 1) as u8);
        out.extend(&row[s..i]);
    }
}
fn rle(planes: &[Vec<u8>], w: usize) -> Vec<u8> {
    let (mut counts, mut body) = (vec![0u8, 1], vec![]);
    for row in planes.iter().flat_map(|p| p.chunks(w.max(1))) {
        let s = body.len();
        pack(row, &mut body);
        counts.extend(((body.len() - s) as u16).to_be_bytes());
    }
    counts.extend(body);
    counts
}
fn sized(out: &mut Vec<u8>, b: &[u8]) -> R<()> {
    out.extend(u32::try_from(b.len()).map_err(|_| "The image is too large for the PSD format")?.to_be_bytes());
    out.extend(b);
    Ok(())
}
fn plane(px: &[[u8; 4]], c: usize) -> Vec<u8> { px.iter().map(|p| p[c]).collect() }

struct Out { recs: Vec<u8>, data: Vec<u8>, n: i16, notes: Vec<String> }
impl Out {
    fn record(&mut self, l: &Layer, name: &str, px: Option<&Pixels>, section: u32) -> R<()> {
        let b = px.map_or(IRect::EMPTY, |p| p.content_bounds());
        let r = if b.is_empty() { b } else { b.shift(l.ox, l.oy) };
        let mut chans: Vec<(i16, Vec<u8>)> = vec![];
        let d = px.map(|p| p.read(b)).unwrap_or_default();
        for (id, c) in [(-1i16, 3), (0, 0), (1, 1), (2, 2)] { chans.push((id, if b.is_empty() { vec![0, 0] } else { rle(&[plane(&d, c)], b.w() as usize) })) }
        let mut extra = vec![];
        match l.mask.as_ref().filter(|_| section != 3) {
            Some(m) => {
                let def = m.map.default_value();
                let mb = m.map.bounds_where(|v| v != def);
                let mr = if mb.is_empty() { mb } else { mb.shift(l.ox, l.oy) };
                let mut q = vec![];
                for v in [mr.y0, mr.x0, mr.y1, mr.x1] { q.extend(v.to_be_bytes()) }
                q.extend([def, if m.enabled { 0 } else { 2 }, 0, 0]);
                sized(&mut extra, &q)?;
                chans.push((-2, if mb.is_empty() { vec![0, 0] } else { rle(&[m.map.read(mb)], mb.w() as usize) }));
            }
            None => extra.extend([0; 4]),
        }
        extra.extend([0; 4]);
        let ascii: Vec<u8> = name.bytes().map(|b| if b.is_ascii() { b } else { b'_' }).take(255).collect();
        extra.push(ascii.len() as u8);
        extra.extend(&ascii);
        while extra.len() % 4 != 0 { extra.push(0) }
        let mut tag = |k: &[u8; 4], v: Vec<u8>| { extra.extend(b"8BIM"); extra.extend(k); sized(&mut extra, &v) };
        let u: Vec<u16> = name.encode_utf16().collect();
        let mut v = (u.len() as u32).to_be_bytes().to_vec();
        u.iter().for_each(|c| v.extend(c.to_be_bytes()));
        if v.len() % 4 != 0 { v.extend([0, 0]) }
        tag(b"luni", v)?;
        tag(b"iOpa", vec![to8(l.fill), 0, 0, 0])?;
        let mode = if section == 0 && l.mode == BlendMode::PassThrough { BlendMode::Normal } else { l.mode };
        if section != 0 {
            let mut v = section.to_be_bytes().to_vec();
            v.extend(b"8BIM");
            v.extend(mode.psd_key());
            tag(b"lsct", v)?;
        }
        for v in [r.y0, r.x0, r.y1, r.x1] { self.recs.extend(v.to_be_bytes()) }
        self.recs.extend((chans.len() as u16).to_be_bytes());
        for (id, d) in &chans { self.recs.extend(id.to_be_bytes()); self.recs.extend((d.len() as u32).to_be_bytes()) }
        self.recs.extend(b"8BIM");
        self.recs.extend(if mode == BlendMode::PassThrough { b"norm" } else { mode.psd_key() });
        self.recs.extend([to8(l.opacity), l.clip as u8, l.lock_alpha as u8 | if l.visible { 0 } else { 2 }, 0]);
        sized(&mut self.recs, &extra)?;
        chans.into_iter().for_each(|c| self.data.extend(c.1));
        self.n = self.n.checked_add(1).ok_or("Too many layers for PSD")?;
        Ok(())
    }
    fn list(&mut self, ls: &[Layer]) -> R<()> {
        for l in ls {
            match &l.kind {
                LayerKind::Group { children, open } => {
                    self.record(l, "</Layer group>", None, 3)?;
                    self.list(children)?;
                    self.record(l, &l.name, None, if *open { 1 } else { 2 })?;
                }
                LayerKind::Adjust(_) => self.notes.push(format!("Adjustment layer \"{}\" was left out of the layers", l.name)),
                k => {
                    if !matches!(k, LayerKind::Raster(_)) { self.notes.push(format!("\"{}\" was saved as pixels", l.name)) }
                    if l.fx.iter().any(|e| e.on) {
                        // Bake effects into the layer's pixels.
                        self.notes.push(format!("Effects on \"{}\" were merged into its pixels", l.name));
                        let mut s = l.clone();
                        (s.opacity, s.mode, s.clip, s.visible) = (1.0, BlendMode::Normal, false, true);
                        let mut f = compose::flatten(&mut [s], &l.name);
                        (f.opacity, f.mode, f.clip, f.visible, f.lock_alpha) = (l.opacity, l.mode, l.clip, l.visible, l.lock_alpha);
                        self.record(&f, &l.name, Some(f.pixels()), 0)?;
                    } else {
                        self.record(l, &l.name, Some(l.pixels()), 0)?;
                    }
                }
            }
        }
        Ok(())
    }
}
/// Encodes a prepared document. The second value lists features PSD export simplified.
pub fn write(doc: &Document) -> R<(Vec<u8>, Vec<String>)> {
    let mut o = b"8BPS\0\x01\0\0\0\0\0\0\0\x04".to_vec();
    o.extend(doc.h.to_be_bytes());
    o.extend(doc.w.to_be_bytes());
    o.extend([0, 8, 0, 3, 0, 0, 0, 0]);
    let d = ((doc.dpi * 65536.0) as u32).to_be_bytes();
    let mut res = b"8BIM\x03\xed\0\0".to_vec();
    res.extend(16u32.to_be_bytes());
    for _ in 0..2 { res.extend(d); res.extend([0, 1, 0, 1]) }
    sized(&mut o, &res)?;
    let mut l = Out { recs: vec![], data: vec![], n: 0, notes: vec![] };
    l.list(&doc.layers)?;
    // A negative count marks the merged image's fourth channel as transparency.
    let mut info = (-l.n).to_be_bytes().to_vec();
    info.extend(l.recs);
    info.extend(l.data);
    while info.len() % 4 != 0 { info.push(0) }
    let mut lm = vec![];
    if l.n > 0 { sized(&mut lm, &info)? } else { lm.extend([0; 4]) }
    lm.extend([0; 4]);
    sized(&mut o, &lm)?;
    let px = compose::composite(doc, doc.rect());
    o.extend(rle(&[plane(&px, 0), plane(&px, 1), plane(&px, 2), plane(&px, 3)], doc.w as usize));
    Ok((o, l.notes))
}
