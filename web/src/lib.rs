//! Browser entry points; see `static/index.html` for the page side.
#![cfg(target_arch = "wasm32")]
use hexaphoto::{platform::{self, Incoming, Pick}, ui};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
    let options = eframe::WebOptions::default();
    eframe::WebRunner::new().start(canvas, options, Box::new(|cc| Ok(Box::new(ui::App::new(&cc.egui_ctx, None, vec![]))))).await
}
/// Hands a file chosen or dropped on the page to the editor.
#[wasm_bindgen]
pub fn deliver(kind: u32, name: String, bytes: Vec<u8>) {
    platform::deliver(Incoming::File { pick: Pick::from(kind), name, uri: String::new(), bytes });
}
