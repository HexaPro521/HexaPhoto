//! Writes the app icon as PNG: cargo run --example icon -- <size> <file>
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = a[1].parse().expect("size");
    let i = hexaphoto::ui::icon_sized(n);
    image::save_buffer(&a[2], &i.rgba, i.width, i.height, image::ColorType::Rgba8).expect("save");
}
