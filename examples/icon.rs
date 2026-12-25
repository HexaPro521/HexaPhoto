//! Writes the app icon as PNG: cargo run --example icon -- <size> <file>
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: u32 = a[1].parse().expect("size");
    image::save_buffer(&a[2], &hexa_ui::icon::rgba(&hexa_ui::PHOTO, n as usize), n, n, image::ColorType::Rgba8).expect("save");
}
