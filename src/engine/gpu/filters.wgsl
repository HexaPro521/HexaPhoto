// GPU versions of filters.rs. `//# name` starts a pass; `$0`..`$f` are the settings in u.p.
//## helpers
fn un16(v: vec2u) -> vec4f { return vec4f(unpack2x16unorm(v.x), unpack2x16unorm(v.y)); }
fn ga(i: u32) -> vec4f { return un16(vec2u(aa[2u * i], aa[2u * i + 1u])); }
fn gb(i: u32) -> vec4f { return un16(vec2u(bb[2u * i], bb[2u * i + 1u])); }
fn put16(i: u32, c: vec4f) { out[2u * i] = pack2x16unorm(c.rg); out[2u * i + 1u] = pack2x16unorm(c.ba); }
fn raw(x: i32, y: i32) -> u32 { return src[u32(clamp(y, 0, i32(u.h) - 1)) * u.w + u32(clamp(x, 0, i32(u.w) - 1))]; }
fn at(x: i32, y: i32) -> vec4f { return premul(raw(x, y)); }
fn smp(p: vec2f) -> vec4f {
    let f = floor(p);
    let t = p - f;
    let i = vec2i(clamp(f, vec2f(-1e6), vec2f(1e6)));
    return mix(mix(at(i.x, i.y), at(i.x + 1, i.y), t.x), mix(at(i.x, i.y + 1), at(i.x + 1, i.y + 1), t.x), t.y);
}
fn l4(p: vec4f) -> f32 { return lum(p.rgb); }
fn mc(c: vec3f, a: f32) -> vec4f { return vec4f(clamp(c, vec3f(0.0), vec3f(1.0)) * a, a); }
fn turn(t: f32) -> vec2f { let a = fract(t) * 6.283185307; return vec2f(cos(a), sin(a)); }
fn vnoise(x: f32, y: f32, seed: i32) -> f32 {
    let f = floor(vec2f(x, y));
    let r = vec2f(x, y) - f;
    let t = r * r * (3.0 - 2.0 * r);
    let i = vec2i(f) + vec2i(seed * 7919, -seed * 104729);
    return mix(mix(noise(i.x, i.y), noise(i.x + 1, i.y), t.x), mix(noise(i.x, i.y + 1), noise(i.x + 1, i.y + 1), t.x), t.y);
}
//## pixel
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let gy = g.y + u.band;
    if g.x >= u.w || gy >= u.h { return; }
    let i = gy * u.w + g.x;
    let x = i32(g.x);
    let y = i32(gy);
    let xy = vec2f(f32(x), f32(y));
    let size = vec2f(f32(u.w), f32(u.h));
    let mid = size / 2.0 - 0.5;
    out[i] = pack(run(i, x, y, xy, size, mid));
}
//# load
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let gy = g.y + u.band;
    if g.x >= u.w || gy >= u.h { return; }
    let i = gy * u.w + g.x;
    put16(i, premul(src[i]));
}
//# hot
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let gy = g.y + u.band;
    if g.x >= u.w || gy >= u.h { return; }
    let i = gy * u.w + g.x;
    let s = straight(premul(src[i]));
    let t = $0 / 255.0;
    put16(i, mc(s.rgb * clamp((lum(s.rgb) - t) / max(1.0 - t, 0.01), 0.0, 1.0), s.a));
}
//# box
// One invocation slides a window along a whole line. a = step between pixels, b = step between lines.
fn ld(i: u32) -> vec4u { let v = vec2u(aa[2u * i], aa[2u * i + 1u]); return vec4u(v.x & 65535u, v.x >> 16u, v.y & 65535u, v.y >> 16u); }
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let len = select(u.w, u.h, u.a != 1u);
    let lines = select(u.h, u.w, u.a != 1u);
    if g.x >= lines { return; }
    let base = g.x * u.b;
    let r = u.n;
    let d = 2u * r + 1u;
    let first = ld(base);
    var sum = first * r;
    for (var j = 0u; j <= r; j++) { sum += ld(base + min(j, len - 1u) * u.a); }
    for (var x = 0u; x < len; x++) {
        let v = (sum + r) / d;
        let o = 2u * (base + x * u.a);
        out[o] = v.x | (v.y << 16u);
        out[o + 1u] = v.z | (v.w << 16u);
        var lo = first;
        if x > r { lo = ld(base + (x - r) * u.a); }
        sum += ld(base + min(x + r + 1u, len - 1u) * u.a) - lo;
    }
}
//# kernel
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let gy = g.y + u.band;
    if g.x >= u.w || gy >= u.h { return; }
    let r = i32(u.n);
    let hor = u.a == 1u;
    let pos = select(i32(gy), i32(g.x), hor);
    let top = select(i32(u.h), i32(u.w), hor) - 1;
    let base = select(g.x, gy * u.w, hor);
    var s = vec4f(0.0);
    for (var j = -r; j <= r; j++) { let k = u32(abs(j)); s += ga(base + u32(clamp(pos + j, 0, top)) * u.a) * u.k[k / 4u][k % 4u]; }
    put16(gy * u.w + g.x, s);
}
//# lens_pre
// Running sums along rows. They wrap around, which is harmless because only differences are used.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) g: vec3u) {
    if g.x >= u.h { return; }
    var s = vec4u(0u);
    var k = 0u;
    let o = g.x * (u.w + 1u) * 5u;
    for (var x = 0u; x <= u.w; x++) {
        let q = o + x * 5u;
        out[q] = s.x; out[q + 1u] = s.y; out[q + 2u] = s.z; out[q + 3u] = s.w; out[q + 4u] = k;
        if x < u.w {
            let p = premul(src[g.x * u.w + x]);
            let l = l4(p);
            let e = 1.0 + $1 * 0.12 * l * l * l * l * l * l;
            s += vec4u(p * e * 65536.0 + 0.5);
            k += u32(e * 65536.0 + 0.5);
        }
    }
}
//# cells
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let n = u32($0);
    let cw = (u.w + n - 1u) / n;
    let cy = g.y + u.band;
    if g.x >= cw || cy * n >= u.h { return; }
    var a = vec4f(0.0);
    var k = 0.0;
    for (var y = cy * n; y < min(cy * n + n, u.h); y++) { for (var x = g.x * n; x < min(g.x * n + n, u.w); x++) { a += premul(src[y * u.w + x]); k += 1.0; } }
    put16(cy * cw + g.x, a / k);
}
//# copy
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f { return ga(i); }
//# motion
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let n = i32($1) + 1;
    var a = vec4f(0.0);
    for (var j = 0; j < n; j++) { a += smp(xy + vec2f($8, $9) * (f32(j) / f32(n - 1) - 0.5)); }
    return a / f32(n);
}
//# zoom
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let o = vec2f($1, $2) / 100.0 * size;
    let d = xy - o;
    let n = min(i32(length(d) * $0 / 100.0) + 1, 96);
    var a = vec4f(0.0);
    for (var j = 0; j < n; j++) { a += smp(o + d * (1.0 + (select(0.0, f32(j) / f32(max(n - 1, 1)) - 0.5, n > 1) - 0.5) * $0 / 100.0)); }
    return a / f32(n);
}
//# spin
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let o = vec2f($1, $2) / 100.0 * size;
    let d = xy - o;
    let n = min(i32(length(d) * radians($0)) + 1, 96);
    var a = vec4f(0.0);
    for (var j = 0; j < n; j++) {
        let t = select(0.0, f32(j) / f32(max(n - 1, 1)) - 0.5, n > 1) * radians($0);
        let c = cos(t);
        let s = sin(t);
        a += smp(o + vec2f(d.x * c - d.y * s, d.x * s + d.y * c));
    }
    return a / f32(n);
}
//# lens
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let r = i32($0);
    var a = vec4u(0u);
    var k = 0u;
    for (var j = -r; j <= r; j++) {
        let hw = i32(sqrt((f32(r) + 0.5) * (f32(r) + 0.5) - f32(j * j)));
        let row = u32(clamp(y + j, 0, i32(u.h) - 1)) * (u.w + 1u);
        let q = (row + u32(max(x - hw, 0))) * 5u;
        let e = (row + u32(min(x + hw + 1, i32(u.w)))) * 5u;
        a += vec4u(aa[e], aa[e + 1u], aa[e + 2u], aa[e + 3u]) - vec4u(aa[q], aa[q + 1u], aa[q + 2u], aa[q + 3u]);
        k += aa[e + 4u] - aa[q + 4u];
    }
    return vec4f(a) / f32(k);
}
//# surface
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let r = i32($0);
    let t = $1 / 255.0 * 2.5;
    let c = at(x, y);
    var a = vec4f(0.0);
    var w = 0.0;
    for (var j = -r; j <= r; j++) { for (var m = -r; m <= r; m++) {
        let q = at(x + m, y + j);
        let d = abs(q - c);
        let k = max(1.0 - max(max(d.x, d.y), max(d.z, d.w)) / t, 0.0);
        w += k;
        a += q * k;
    } }
    return a / w;
}
//# tiltshift
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let d = max(abs(xy.y / size.y - $1 / 100.0) - $2 / 200.0, 0.0) / ($3 / 100.0);
    let t = min(d, 1.0) * 2.0;
    if t < 1.0 { return mix(premul(src[i]), ga(i), t); }
    return mix(ga(i), gb(i), t - 1.0);
}
//# unsharp
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let d = s.rgb - straight(ga(i)).rgb;
    return mc(s.rgb + select(d * $0 / 100.0, vec3f(0.0), abs(d) * 255.0 < vec3f($2)), s.a);
}
//# highpass
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    return mc(s.rgb - straight(ga(i)).rgb + 0.5, s.a);
}
//# clarity
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let l = lum(s.rgb);
    return mc(s.rgb + (l - lum(straight(ga(i)).rgb)) * $0 / 100.0 * (1.0 - (2.0 * l - 1.0) * (2.0 * l - 1.0)), s.a);
}
//# addnoise
fn nz(x: i32, y: i32, k: i32) -> f32 {
    let v = noise(x + k * 7001, y + 331);
    if $2 > 0.5 { return sqrt(-2.0 * log(1.0 - v)) * turn(noise(x + 977, y + k * 5003 + 17)).x * 0.5; }
    return v * 2.0 - 1.0;
}
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    var n = vec3f(0.0);
    if $1 > 0.5 { n = vec3f(nz(x, y, 0)); } else { n = vec3f(nz(x, y, 1), nz(x, y, 2), nz(x, y, 3)); }
    return mc(s.rgb + $0 / 100.0 * n, s.a);
}
//# median
// Finds each channel's median one bit at a time by counting the smaller neighbours.
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let r = i32($0);
    let half = u32((2 * r + 1) * (2 * r + 1) / 2);
    var m = vec4u(0u);
    for (var bit = 128u; bit > 0u; bit >>= 1u) {
        let t = m + bit;
        var n = vec4u(0u);
        for (var j = -r; j <= r; j++) { for (var k = -r; k <= r; k++) {
            // Colour hidden under full transparency doesn't count.
            var q = raw(x + k, y + j);
            if (q >> 24u) == 0u { q = 0u; }
            n += select(vec4u(0u), vec4u(1u), vec4u(q & 255u, (q >> 8u) & 255u, (q >> 16u) & 255u, q >> 24u) < t);
        } }
        m = select(m, t, n <= vec4u(half));
    }
    let q = src[i];
    let o = vec4u(q & 255u, (q >> 8u) & 255u, (q >> 16u) & 255u, q >> 24u);
    if $8 > 0.5 && all(abs(vec4f(o) - vec4f(m)) <= vec4f($1)) { m = o; }
    let c = vec4f(m) / 255.0;
    return vec4f(c.rgb * c.a, c.a);
}
//# twirl
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let v = xy - mid;
    let d = length(v) / (min(size.x, size.y) / 2.0 * $1 / 100.0);
    if d >= 1.0 { return at(x, y); }
    let c = turn(-$0 / 360.0 * (1.0 - d) * (1.0 - d));
    return smp(mid + vec2f(v.x * c.x - v.y * c.y, v.x * c.y + v.y * c.x));
}
//# bulge
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let v = xy - mid;
    let d = length(v) / (min(size.x, size.y) / 2.0 * $1 / 100.0);
    if d >= 1.0 { return at(x, y); }
    return smp(mid + v * pow(max(d, 1e-4), $0 / 100.0 * select(0.7, 1.0, $0 > 0.0)));
}
//# wave
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    var o = vec2f(0.0);
    if $3 > 0.5 { o.x = turn(xy.y / $1 + $2 / 360.0).y * $0; }
    if $4 > 0.5 { o.y = turn(xy.x / $1 + $2 / 360.0).y * $0; }
    return smp(xy + o);
}
//# ripple
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let v = xy - mid;
    let d = max(length(v), 1e-3);
    return smp(xy + v * (turn(d / $1).y * $0 / d));
}
//# lensdistort
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let v = (xy - mid) * 100.0 / $1;
    let q = mid + v * (1.0 + $0 / 200.0 * dot(v, v) / max(dot(mid, mid), 1.0));
    if q.x < -0.5 || q.y < -0.5 || q.x > size.x - 0.5 || q.y > size.y - 0.5 { return vec4f(0.0); }
    return smp(q);
}
//# polar
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    if $0 < 0.5 {
        let d = (xy - mid) / (size / 2.0);
        var a = 0.0;
        if d.x != 0.0 || d.y != 0.0 { a = atan2(d.x, -d.y); }
        return smp(vec2f(fract(a / 6.283185307), length(d)) * size);
    }
    let t = turn(xy.x / size.x);
    let r = xy.y / size.y;
    return smp(mid + vec2f(t.y, -t.x) * r * size / 2.0);
}
//# mosaic
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f { let n = u32($0); return ga(u32(y) / n * ((u.w + n - 1u) / n) + u32(x) / n); }
//# crystallize
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let q = vec2i(xy / $0);
    var best = 3.4e38;
    var o = vec2f(0.0);
    for (var j = q.y - 1; j <= q.y + 1; j++) { for (var k = q.x - 1; k <= q.x + 1; k++) {
        let c = (vec2f(f32(k), f32(j)) + vec2f(noise(k, j), noise(j + 999, k))) * $0;
        let d = dot(c - xy, c - xy);
        if d < best { best = d; o = c; }
    } }
    return at(i32(o.x), i32(o.y));
}
//# halftone
fn ink(xy: vec2f, v: f32, deg: f32) -> f32 {
    let c = cos(radians(deg));
    let s = sin(radians(deg));
    let p = vec2f(xy.x * c + xy.y * s, -xy.x * s + xy.y * c) / $0;
    let d = length(p - floor(p + 0.5));
    return clamp((d - sqrt((1.0 - v) / 3.14159265) * 1.25) * $0 + 0.5, 0.0, 1.0);
}
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let a = straight(premul(src[i])).a;
    let q = min(straight(ga(i)).rgb, vec3f(1.0));
    if $2 > 0.5 { return mc(vec3f(ink(xy, q.r, $1 - 30.0), ink(xy, q.g, $1), ink(xy, q.b, $1 + 30.0)), a); }
    return mc(vec3f(ink(xy, lum(q), $1)), a);
}
//# emboss
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let d = vec2f($8, $9);
    return mc(vec3f(0.5 + (l4(smp(xy - d)) - l4(smp(xy + d))) * $2 / 100.0), straight(premul(src[i])).a);
}
//# edges
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let a = at(x - 1, y - 1).rgb; let b = at(x, y - 1).rgb; let c = at(x + 1, y - 1).rgb;
    let d = at(x - 1, y).rgb; let e = at(x + 1, y).rgb;
    let f = at(x - 1, y + 1).rgb; let g = at(x, y + 1).rgb; let h = at(x + 1, y + 1).rgb;
    let gx = c + 2.0 * e + h - a - 2.0 * d - f;
    let gy = f + 2.0 * g + h - a - 2.0 * b - c;
    var v = min(sqrt(gx * gx + gy * gy) * $0 / 2.0, vec3f(1.0));
    if $1 > 0.5 { v = 1.0 - v; }
    return mc(v, straight(premul(src[i])).a);
}
//# oil
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let r = i32($0);
    var c: array<vec4f, 41>;
    var n: array<f32, 41>;
    for (var j = -r; j <= r; j++) { for (var k = -r; k <= r; k++) {
        if k * k + j * j > r * r { continue; }
        let q = at(x + k, y + j);
        let b = u32(l4(q) * f32(u32($1))) % 41u;
        c[b] += q;
        n[b] += 1.0;
    } }
    var best = 0u;
    for (var b = 1u; b < 41u; b++) { if n[b] >= n[best] { best = b; } }
    return c[best] / max(n[best], 1.0);
}
//# solarize
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    return mc(select(s.rgb, 1.0 - s.rgb, s.rgb * 255.0 > vec3f($0)), s.a);
}
//# shadows
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let l = lum(straight(ga(i)).rgb);
    let sh = max(1.0 - l * 2.0, 0.0) * $0 / 100.0;
    let hi = max(l * 2.0 - 1.0, 0.0) * $1 / 100.0;
    return mc(pow(max(s.rgb, vec3f(0.0)), vec3f(1.0 / (1.0 + sh * 1.5))) * (1.0 - hi * 0.5), s.a);
}
//# bloom
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let v = min(straight(ga(i)).rgb * $2 / 100.0, vec3f(1.0));
    return mc(s.rgb + v - s.rgb * v, s.a);
}
//# vignette
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let d = length((xy - mid) / size) * 1.41421356;
    let t = clamp((d - $1 / 100.0) / ($2 / 100.0) + 0.5, 0.0, 1.0);
    let k = t * t * (3.0 - 2.0 * t) * $0 / 100.0;
    if k < 0.0 { return mc(s.rgb * (1.0 + k), s.a); }
    return mc(s.rgb + (1.0 - s.rgb) * k, s.a);
}
//# chromatic
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let d = (xy - mid) * $0 / (length(size) / 2.0);
    let g = at(x, y);
    return vec4f(min(smp(xy + d).r, g.a), g.g, min(smp(xy - d).b, g.a), g.a);
}
//# grain
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    let s = straight(premul(src[i]));
    let n = vnoise(xy.x / $1, xy.y / $1, 3) + noise(x, y) * 0.5 - 0.75;
    return mc(s.rgb + n * $0 / 100.0 * 0.6 * (1.0 - abs(2.0 * lum(s.rgb) - 1.0) * 0.6), s.a);
}
//# clouds
fn run(i: u32, x: i32, y: i32, xy: vec2f, size: vec2f, mid: vec2f) -> vec4f {
    var v = 0.0;
    var a = 0.5;
    var k = 1.0 / $0;
    for (var o = 0; o < 7; o++) {
        v += vnoise(f32(x + u.x0) * k, f32(y + u.y0) * k, i32($1) + o * 31) * a;
        a *= 0.5;
        k *= 2.0;
    }
    return vec4f(mix(vec3f($2, $3, $4), vec3f($5, $6, $7), clamp((v - 0.25) * 2.0, 0.0, 1.0)), 1.0);
}
