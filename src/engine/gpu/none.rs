//! Stand-in for the browser, where results can't be read back while the page waits.
use super::{adjust::Compiled, doc::Layer, filters::Filter, tiles::*};
pub fn composite(_: &[Layer], _: IRect) -> Option<Vec<[u8; 4]>> { None }
pub fn filter(_: Filter, _: &[f32], _: &Pixels, _: IRect) -> Option<Vec<[u8; 4]>> { None }
pub fn adjust(_: &Compiled, _: &Pixels, _: IRect) -> Option<Vec<[u8; 4]>> { None }
pub fn release() {}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Api { #[default] Auto, Vulkan, Dx12, Metal, OpenGl }
