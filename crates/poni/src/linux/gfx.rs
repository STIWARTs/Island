//! Linux graphics types (Phase 1 stubs).
//!
//! Full rendering implementation will be in Phase 3 (GNOME extension handles UI).
//! The backend only needs to handle image data for artwork/thumbnails.

use std::sync::Arc;

/// Image data: RGBA pixels.
#[derive(Clone, Debug)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>, // RGBA8
    pub id: u32,       // For compatibility with Windows gfx
}

pub type Image = Arc<ImageData>;

impl ImageData {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            data: vec![0; (width * height * 4) as usize],
            id: 0,
        }
    }

    pub fn from_rgba(width: u32, height: u32, data: Vec<u8>) -> Image {
        Arc::new(Self {
            width,
            height,
            data,
            id: 0,
        })
    }

    pub fn pixels(&self) -> &[u8] {
        &self.data
    }
}

/// Font weight
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

/// Text alignment
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Type scale constants (DIPs)
pub mod ts {
    pub const CAPTION: f32 = 11.0;
    pub const FOOTNOTE: f32 = 12.0;
    pub const BODY: f32 = 13.0;
    pub const HEADLINE: f32 = 15.0;
    pub const VALUE: f32 = 18.0;
    pub const DISPLAY: f32 = 30.0;
    pub const HERO: f32 = 50.0;
}

/// Text style
#[derive(Clone, Debug)]
pub struct TextStyle {
    pub size: f32,
    pub weight: Weight,
    pub color: u32,
    pub align: Align,
    // Additional fields as stubs
}

impl TextStyle {
    pub fn new(size: f32) -> Self {
        Self {
            size,
            weight: Weight::Regular,
            color: 0xFFFFFF,
            align: Align::Left,
        }
    }

    pub fn caption() -> Self {
        Self::new(ts::CAPTION)
    }
    pub fn footnote() -> Self {
        Self::new(ts::FOOTNOTE)
    }
    pub fn body() -> Self {
        Self::new(ts::BODY)
    }
    pub fn headline() -> Self {
        Self::new(ts::HEADLINE)
    }
    pub fn value() -> Self {
        Self::new(ts::VALUE)
    }
    pub fn display() -> Self {
        Self::new(ts::DISPLAY)
    }
    pub fn hero() -> Self {
        Self::new(ts::HERO)
    }

    pub fn weight(mut self, w: Weight) -> Self {
        self.weight = w;
        self
    }

    pub fn color(mut self, c: u32) -> Self {
        self.color = c;
        self
    }

    pub fn center(mut self) -> Self {
        self.align = Align::Center;
        self
    }

    pub fn right(mut self) -> Self {
        self.align = Align::Right;
        self
    }
}

/// Canvas stub (not used in Linux backend, extension does rendering)
pub struct Canvas;

impl Canvas {
    pub fn fill_rect(&mut self, _x: f32, _y: f32, _w: f32, _h: f32, _color: u32) {}
    pub fn text(&mut self, _s: &str, _x: f32, _y: f32, _w: f32, _h: f32, _style: &TextStyle) {}
}

/// Decode image from bytes (stub for Phase 1)
pub fn decode(_data: &[u8], _max_width: u32, _max_height: u32) -> Option<Image> {
    None
}
