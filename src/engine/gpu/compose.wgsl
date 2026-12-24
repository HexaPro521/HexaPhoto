// Runs the layer stack as a small program for each pixel; mirrors compose.rs, blend.rs and adjust.rs.
// src = operations (12 words each), aa = tile tables and adjustment data, bb = tile pool.
fn sat3(c: vec3f) -> f32 { return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)); }
fn set_lum(c0: vec3f, l0: f32) -> vec3f {
    var c = c0 + (l0 - lum(c0));
    let l = lum(c);
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    if n < 0.0 { c = l + (c - l) * l / (l - n); }
    if x > 1.0 { c = l + (c - l) * (1.0 - l) / (x - l); }
    return c;
}
fn set_sat(c: vec3f, s: f32) -> vec3f {
    let r = sat3(c);
    if r <= 0.0 { return vec3f(0.0); }
    return (c - min(c.r, min(c.g, c.b))) * s / r;
}
fn burn(b: f32, s: f32) -> f32 { if b >= 1.0 { return 1.0; } if s <= 0.0 { return 0.0; } return 1.0 - min((1.0 - b) / s, 1.0); }
fn dodge(b: f32, s: f32) -> f32 { if b <= 0.0 { return 0.0; } if s >= 1.0 { return 1.0; } return min(b / (1.0 - s), 1.0); }
fn hard(b: f32, s: f32) -> f32 { if s <= 0.5 { return 2.0 * b * s; } return 1.0 - 2.0 * (1.0 - b) * (1.0 - s); }
fn soft(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
    var d = sqrt(b);
    if b <= 0.25 { d = ((16.0 * b - 12.0) * b + 4.0) * b; }
    return b + (2.0 * s - 1.0) * (d - b);
}
fn one(m: u32, b: f32, s: f32) -> f32 {
    switch m {
        case 5u: { return burn(b, s); }
        case 10u: { return dodge(b, s); }
        case 13u: { return hard(s, b); }
        case 14u: { return soft(b, s); }
        case 15u: { return hard(b, s); }
        case 16u: { if s <= 0.5 { return burn(b, 2.0 * s); } return dodge(b, 2.0 * s - 1.0); }
        case 18u: { if s <= 0.5 { return min(b, 2.0 * s); } return max(b, 2.0 * s - 1.0); }
        case 19u: { return select(0.0, 1.0, b + s >= 0.99999); }
        case 23u: { if s <= 0.0 { return select(0.0, 1.0, b > 0.0); } return min(b / s, 1.0); }
        default: { return s; }
    }
}
fn blend(m: u32, b: vec3f, s: vec3f) -> vec3f {
    switch m {
        case 0u, 1u, 2u: { return s; }
        case 3u: { return min(b, s); }
        case 4u: { return b * s; }
        case 6u: { return max(b + s - 1.0, vec3f(0.0)); }
        case 7u: { if lum(s) < lum(b) { return s; } return b; }
        case 8u: { return max(b, s); }
        case 9u: { return b + s - b * s; }
        case 11u: { return min(b + s, vec3f(1.0)); }
        case 12u: { if lum(s) > lum(b) { return s; } return b; }
        case 17u: { return clamp(b + 2.0 * s - 1.0, vec3f(0.0), vec3f(1.0)); }
        case 20u: { return abs(b - s); }
        case 21u: { return b + s - 2.0 * b * s; }
        case 22u: { return max(b - s, vec3f(0.0)); }
        case 24u: { return set_lum(set_sat(s, sat3(b)), lum(b)); }
        case 25u: { return set_lum(set_sat(b, sat3(s)), lum(b)); }
        case 26u: { return set_lum(s, lum(b)); }
        case 27u: { return set_lum(b, lum(s)); }
        default: { return vec3f(one(m, b.r, s.r), one(m, b.g, s.g), one(m, b.b, s.b)); }
    }
}
fn over(acc: vec4f, s: vec3f, a: f32, m: u32) -> vec4f {
    if a <= 0.0 { return acc; }
    var c = s;
    if m != 0u && acc.a > 0.0 { c = (1.0 - acc.a) * s + acc.a * blend(m, acc.rgb / acc.a, s); }
    return vec4f(acc.rgb * (1.0 - a) + c * a, acc.a + a - acc.a * a);
}
fn df(i: u32) -> f32 { return bitcast<f32>(aa[i]); }
fn hue(c: vec3f) -> f32 {
    let mx = max(c.r, max(c.g, c.b));
    let d = mx - min(c.r, min(c.g, c.b));
    if d <= 1e-6 { return 0.0; }
    if mx == c.r { let h = (c.g - c.b) / d; return (h - floor(h / 6.0) * 6.0) / 6.0; }
    if mx == c.g { return ((c.b - c.r) / d + 2.0) / 6.0; }
    return ((c.r - c.g) / d + 4.0) / 6.0;
}
fn hsl(h: vec3f) -> vec3f {
    let k = (vec3f(0.0, 8.0, 4.0) + fract(h.x) * 12.0) % vec3f(12.0);
    let a = h.y * min(h.z, 1.0 - h.z);
    return h.z - a * clamp(min(k - 3.0, 9.0 - k), vec3f(-1.0), vec3f(1.0));
}
fn adjust(kind: u32, o: u32, c: vec3f) -> vec3f {
    let q = vec3u(clamp(c, vec3f(0.0), vec3f(1.0)) * 1020.0 + 0.5);
    switch kind {
        case 100u: { return vec3f(df(o + q.r), df(o + 1021u + q.g), df(o + 2042u + q.b)); }
        case 101u: { let i = o + 3u * u32(clamp(lum(c), 0.0, 1.0) * 1020.0 + 0.5); return vec3f(df(i), df(i + 1u), df(i + 2u)); }
        case 4u: {
            let k = (1.0 + df(o) / 100.0 * (1.0 - sat3(c))) * (1.0 + df(o + 1u) / 100.0);
            let l = lum(c);
            return l + (c - l) * k;
        }
        case 5u: {
            let mx = max(c.r, max(c.g, c.b));
            let mn = min(c.r, min(c.g, c.b));
            var h = vec3f(hue(c), 0.0, (mx + mn) / 2.0);
            if mx - mn > 1e-6 { h.y = min((mx - mn) / max(1.0 - abs(2.0 * h.z - 1.0), 1e-6), 1.0); }
            let s = df(o + 1u);
            if df(o + 3u) > 0.5 { h = vec3f(df(o) / 360.0, clamp(0.5 + s / 200.0, 0.0, 1.0), lum(c)); }
            else { h.x += df(o) / 360.0; h.y = min(h.y * select(1.0 + s / 100.0, 1.0 / (1.0 - s / 100.0 * 0.99), s > 0.0), 1.0); }
            let l = df(o + 2u) / 100.0;
            let v = hsl(h);
            if l >= 0.0 { return v + (1.0 - v) * l; }
            return v * (1.0 + l);
        }
        case 6u: {
            let l = lum(c);
            let sh = clamp(1.0 - l * 2.0, 0.0, 1.0);
            let hi = clamp(l * 2.0 - 1.0, 0.0, 1.0);
            let a = vec3f(df(o), df(o + 1u), df(o + 2u)) * sh + vec3f(df(o + 3u), df(o + 4u), df(o + 5u)) * (1.0 - sh - hi) + vec3f(df(o + 6u), df(o + 7u), df(o + 8u)) * hi;
            let v = clamp(c + a / 100.0 * 0.4, vec3f(0.0), vec3f(1.0));
            if df(o + 9u) > 0.5 { return set_lum(v, l); }
            return v;
        }
        case 7u: {
            let mn = min(c.r, min(c.g, c.b));
            let mx = max(c.r, max(c.g, c.b));
            let md = c.r + c.g + c.b - mn - mx;
            var pri = df(o + 4u);
            if mx == c.r { pri = df(o); } else if mx == c.g { pri = df(o + 2u); }
            var sec = df(o + 5u);
            if mn == c.b { sec = df(o + 1u); } else if mn == c.r { sec = df(o + 3u); }
            return vec3f(mn + (md - mn) * sec / 100.0 + (mx - md) * pri / 100.0);
        }
        case 8u: {
            let d = df(o + 3u) / 100.0;
            let v = c * (1.0 - d) + c * vec3f(df(o), df(o + 1u), df(o + 2u)) * d;
            if df(o + 4u) > 0.5 { return set_lum(v, lum(c)); }
            return v;
        }
        case 9u: {
            let r = dot(c, vec3f(df(o), df(o + 1u), df(o + 2u))) / 100.0;
            if df(o + 9u) > 0.5 { return vec3f(r); }
            return vec3f(r, dot(c, vec3f(df(o + 3u), df(o + 4u), df(o + 5u))) / 100.0, dot(c, vec3f(df(o + 6u), df(o + 7u), df(o + 8u))) / 100.0);
        }
        case 12u: { return vec3f(select(0.0, 1.0, lum(c) * 255.0 + 0.5 >= df(o))); }
        default: { return c; }
    }
}
struct At { slot: u32, i: u32 }
fn tile(i: u32, x: i32, y: i32) -> At {
    let lx = x - bitcast<i32>(src[i + 8u]);
    let ly = y - bitcast<i32>(src[i + 9u]);
    let t = src[i + 4u] + u32((ly >> 8u) - bitcast<i32>(src[i + 6u])) * src[i + 7u] + u32((lx >> 8u) - bitcast<i32>(src[i + 5u]));
    return At(aa[t], u32(ly & 255) * 256u + u32(lx & 255));
}
fn px(i: u32, x: i32, y: i32) -> u32 { let t = tile(i, x, y); if t.slot == 0u { return src[i + 3u]; } return bb[(t.slot - 1u) * 65536u + t.i]; }
fn mask(i: u32, x: i32, y: i32) -> f32 {
    let t = tile(i, x, y);
    if t.slot == 0u { return f32(src[i + 3u]) / 255.0; }
    return f32((bb[(t.slot - 1u) * 65536u + t.i / 4u] >> (8u * (t.i % 4u))) & 255u) / 255.0;
}
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) g: vec3u) {
    let gy = g.y + u.band;
    if g.x >= u.w || gy >= u.h { return; }
    let x = i32(g.x) + u.x0;
    let y = i32(gy) + u.y0;
    var s: array<vec4f, 16>;
    var al: array<f32, 16>;
    var sp = 0u;
    s[0] = vec4f(0.0);
    for (var n = 0u; n < u.n; n++) {
        let i = n * 12u;
        let m = src[i + 1u];
        let op = bitcast<f32>(src[i + 2u]);
        switch src[i] & 255u {
            case 1u: { sp++; s[sp] = vec4f(0.0); }
            case 2u: { s[sp] = premul(px(i, x, y)); }
            case 3u: { s[sp] *= mask(i, x, y); }
            case 4u: {
                let t = s[sp];
                sp--;
                if t.a > 0.0 {
                    var a = t.a * op;
                    if m == 2u { a = select(0.0, 1.0, noise(x, y) < a); }
                    s[sp] = over(s[sp], straight(t).rgb, a, m);
                }
            }
            case 5u: { let c = unpack4x8unorm(px(i, x, y)); s[sp] = over(s[sp], c.rgb, c.a * op, m); }
            case 6u: {
                let p = s[sp];
                if p.a > 0.0 {
                    var a = op;
                    if (src[i] >> 16u) != 0u { a *= mask(i, x, y); }
                    if a > 0.0 {
                        let c = p.rgb / p.a;
                        var o = clamp(adjust((src[i] >> 8u) & 255u, src[i + 10u], c), vec3f(0.0), vec3f(1.0));
                        if m != 0u { o = blend(m, c, o); }
                        s[sp] = vec4f((c + (o - c) * a) * p.a, p.a);
                    }
                }
            }
            case 7u: { s[sp + 1u] = s[sp]; sp++; }
            case 8u: {
                var a = op;
                if (src[i] >> 16u) != 0u { a *= mask(i, x, y); }
                let t = s[sp];
                sp--;
                s[sp] = s[sp] + (t - s[sp]) * a;
            }
            case 9u: { let t = s[sp]; al[sp] = t.a; let c = straight(t); s[sp] = vec4f(c.rgb, select(0.0, 1.0, c.a > 0.0)); }
            case 10u: { s[sp] *= al[sp]; }
            default: {}
        }
    }
    out[gy * u.w + g.x] = pack(s[0]);
}
