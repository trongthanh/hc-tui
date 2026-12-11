//! Kitty graphics ABI from `vendor/ghostty/include/ghostty/vt/kitty_graphics.h`.

use std::ffi::c_void;

use super::Terminal;

pub type Graphics = *mut c_void;
pub type Image = *mut c_void;
pub type PlacementIterator = *mut c_void;

pub const OPT_IMAGE_STORAGE_LIMIT: i32 = 15;
pub const DATA_GRAPHICS: i32 = 30;
pub const GRAPHICS_PLACEMENT_ITERATOR: i32 = 1;
pub const PLACEMENT_IMAGE_ID: i32 = 1;
pub const PLACEMENT_X_OFFSET: i32 = 4;
pub const PLACEMENT_Y_OFFSET: i32 = 5;
pub const PLACEMENT_Z: i32 = 12;
pub const IMAGE_WIDTH: i32 = 3;
pub const IMAGE_HEIGHT: i32 = 4;
pub const IMAGE_FORMAT: i32 = 5;
pub const IMAGE_DATA_PTR: i32 = 7;
pub const IMAGE_DATA_LEN: i32 = 8;
pub const IMAGE_GENERATION: i32 = 9;
pub const FORMAT_RGB: i32 = 0;
pub const FORMAT_RGBA: i32 = 1;

#[derive(Default)]
#[repr(C)]
pub struct PlacementInfo {
    pub size: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub grid_cols: u32,
    pub grid_rows: u32,
    pub viewport_col: i32,
    pub viewport_row: i32,
    pub viewport_visible: bool,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
}

unsafe extern "C" {
    pub fn ghostty_kitty_graphics_get(graphics: Graphics, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_kitty_graphics_image(graphics: Graphics, id: u32) -> Image;
    pub fn ghostty_kitty_graphics_image_get(image: Image, data: i32, out: *mut c_void) -> i32;
    pub fn ghostty_kitty_graphics_placement_iterator_new(
        allocator: *const c_void,
        out: *mut PlacementIterator,
    ) -> i32;
    pub fn ghostty_kitty_graphics_placement_iterator_free(iter: PlacementIterator);
    pub fn ghostty_kitty_graphics_placement_next(iter: PlacementIterator) -> bool;
    pub fn ghostty_kitty_graphics_placement_get(
        iter: PlacementIterator,
        data: i32,
        out: *mut c_void,
    ) -> i32;
    pub fn ghostty_kitty_graphics_placement_render_info(
        iter: PlacementIterator,
        image: Image,
        terminal: Terminal,
        out: *mut PlacementInfo,
    ) -> i32;
}
