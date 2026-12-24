// Shared by every GPU pass. `u.p` holds filter settings, `u.k` blur weights.
struct U { w: u32, h: u32, x0: i32, y0: i32, band: u32, n: u32, a: u32, b: u32, p: array<vec4f, 4>, k: array<vec4f, 10> }
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(2) var<storage, read> aa: array<u32>;
@group(0) @binding(3) var<storage, read> bb: array<u32>;
@group(0) @binding(4) var<storage, read_write> out: array<u32>;

fn premul(p: u32) -> vec4f { let c = unpack4x8unorm(p); return vec4f(c.rgb * c.a, c.a); }
fn straight(p: vec4f) -> vec4f { let a = clamp(p.a, 0.0, 1.0); if a <= 0.0005 { return vec4f(0.0); } return vec4f(p.rgb / a, a); }
fn pack(p: vec4f) -> u32 {
    let v = vec4u(clamp(straight(p), vec4f(0.0), vec4f(1.0)) * 255.0 + 0.5);
    return v.x | (v.y << 8u) | (v.z << 16u) | (v.w << 24u);
}
fn lum(c: vec3f) -> f32 { return 0.3 * c.r + 0.59 * c.g + 0.11 * c.b; }
fn noise(x: i32, y: i32) -> f32 {
    var h = (bitcast<u32>(x) * 0x9E3779B1u) ^ (bitcast<u32>(y) * 0x85EBCA77u);
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    h = (h ^ (h >> 12u)) * 0x297A2D39u;
    return f32((h ^ (h >> 15u)) >> 8u) / 16777216.0;
}
