//! Image processing service (Linux stub for Phase 1).

use crate::gfx::Image;

pub const THUMB_DIP: u32 = 128;

#[derive(Debug, Clone, Copy)]
pub enum PathKind {
    Unknown,
    Image,
    Video,
    Audio,
    Document,
}

pub fn path_kind(_path: &str) -> PathKind {
    PathKind::Unknown
}

pub fn decode_thumbnail(_path: &str) -> Option<Image> {
    None
}
