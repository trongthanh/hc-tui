//! Read-only Kitty graphics placements from the pane's Ghostty VT.

use std::{mem, ptr, slice};

use crate::{Error, Vt, ffi, ffi::graphics::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgb,
    Rgba,
}

/// A visible, non-virtual placement. Pixel data is borrowed from the VT;
/// holding the placement prevents feeding, resizing or dropping the VT.
#[derive(Debug)]
pub struct GraphicsPlacement<'vt> {
    pub image_id: u32,
    pub generation: u64,
    pub format: PixelFormat,
    pub image_px: (u32, u32),
    pub pixels: &'vt [u8],
    /// Top-left cell of the placement, possibly outside the viewport.
    pub cell: (i32, i32),
    pub grid_size: (u32, u32),
    pub render_px: (u32, u32),
    pub offset_px: (u32, u32),
    pub z: i32,
    /// Source crop in pixels: `(x, y, width, height)`.
    pub source: (u32, u32, u32, u32),
}

struct Placements(PlacementIterator);

impl Drop for Placements {
    fn drop(&mut self) {
        // SAFETY: constructed only with a successfully allocated iterator.
        unsafe { ghostty_kitty_graphics_placement_iterator_free(self.0) };
    }
}

impl Vt {
    /// Set a per-VT image storage budget in bytes (zero disables storage).
    /// File and shared-memory transfers remain at Ghostty's disabled defaults.
    pub fn set_graphics_budget(&mut self, bytes: u64) -> Result<(), Error> {
        // SAFETY: this option takes a pointer to u64 and reads it synchronously.
        let rc = unsafe {
            ffi::ghostty_terminal_set(self.raw, OPT_IMAGE_STORAGE_LIMIT, (&raw const bytes).cast())
        };
        (rc == ffi::SUCCESS).then_some(()).ok_or(Error::Ghostty(rc))
    }

    /// Re-enter the alternate screen for a trusted text-only snapshot.
    /// Preserve its image placements, while keeping the cursor save and
    /// mode state of a real DECSET 1049. Never use for live program output.
    pub fn enter_alt_for_repaint(&mut self) -> Result<(), Error> {
        self.feed(b"\x1b7\x1b[?47h\x1b[H\x1b[0J");
        for (mode, value) in [(47, false), (1049, true)] {
            let config = ffi::ModeConfig { mode, value };
            // SAFETY: OPT_MODE takes a ModeConfig and sets the mode bit
            // synchronously without performing an alternate-screen switch.
            let rc = unsafe {
                ffi::ghostty_terminal_set(self.raw, ffi::OPT_MODE, (&raw const config).cast())
            };
            if rc != ffi::SUCCESS {
                return Err(Error::Ghostty(rc));
            }
        }
        Ok(())
    }

    /// Visit up to `limit` visible placements with resident RGB/RGBA pixels.
    pub fn graphics_placements(&self, limit: usize) -> Vec<GraphicsPlacement<'_>> {
        let mut graphics: Graphics = ptr::null_mut();
        let mut iter: PlacementIterator = ptr::null_mut();
        let mut result = Vec::new();
        // SAFETY: the VT lives for the duration of the query, the output slots
        // match the C API, and iteration uses its own owned iterator. The image
        // pixel borrows remain valid until the VT is mutated, not just until
        // the iterator moves or is freed.
        unsafe {
            if limit == 0
                || ffi::ghostty_terminal_get(self.raw, DATA_GRAPHICS, (&raw mut graphics).cast())
                    != ffi::SUCCESS
                || graphics.is_null()
                || ghostty_kitty_graphics_placement_iterator_new(ptr::null(), &raw mut iter)
                    != ffi::SUCCESS
                || iter.is_null()
            {
                return result;
            }
            let mut iter = Placements(iter);
            if ghostty_kitty_graphics_get(
                graphics,
                GRAPHICS_PLACEMENT_ITERATOR,
                (&raw mut iter.0).cast(),
            ) != ffi::SUCCESS
            {
                return result;
            }
            while result.len() < limit && ghostty_kitty_graphics_placement_next(iter.0) {
                if let Some(placement) = self.graphics_placement(graphics, &iter) {
                    result.push(placement);
                }
            }
        }
        result
    }

    /// The caller must provide graphics storage and a positioned iterator from this VT.
    unsafe fn graphics_placement(
        &self,
        graphics: Graphics,
        iter: &Placements,
    ) -> Option<GraphicsPlacement<'_>> {
        let mut image_id = 0u32;
        let mut info = PlacementInfo {
            size: mem::size_of::<PlacementInfo>(),
            ..Default::default()
        };
        // SAFETY: the caller supplies live handles. Getter output types match
        // the selectors documented in kitty_graphics.h. The image data has the
        // VT's lifetime and is immutable for the duration of the shared borrow.
        unsafe {
            if ghostty_kitty_graphics_placement_get(
                iter.0,
                PLACEMENT_IMAGE_ID,
                (&raw mut image_id).cast(),
            ) != ffi::SUCCESS
            {
                return None;
            }
            let image = ghostty_kitty_graphics_image(graphics, image_id);
            if image.is_null()
                || ghostty_kitty_graphics_placement_render_info(
                    iter.0,
                    image,
                    self.raw,
                    &raw mut info,
                ) != ffi::SUCCESS
                || !info.viewport_visible
            {
                return None;
            }
            macro_rules! read {
                ($key:expr, $ty:ty, $init:expr) => {{
                    let mut value: $ty = $init;
                    if ghostty_kitty_graphics_image_get(image, $key, (&raw mut value).cast())
                        != ffi::SUCCESS
                    {
                        return None;
                    }
                    value
                }};
            }
            let (format, channels) = match read!(IMAGE_FORMAT, i32, 0) {
                FORMAT_RGB => (PixelFormat::Rgb, 3),
                FORMAT_RGBA => (PixelFormat::Rgba, 4),
                _ => return None,
            };
            macro_rules! placement_data {
                ($key:expr, $ty:ty) => {{
                    let mut value: $ty = 0;
                    if ghostty_kitty_graphics_placement_get(iter.0, $key, (&raw mut value).cast())
                        != ffi::SUCCESS
                    {
                        return None;
                    }
                    value
                }};
            }
            let width = read!(IMAGE_WIDTH, u32, 0);
            let height = read!(IMAGE_HEIGHT, u32, 0);
            let len = read!(IMAGE_DATA_LEN, usize, 0);
            let data = read!(IMAGE_DATA_PTR, *const u8, ptr::null());
            let expected = (width as usize)
                .checked_mul(height as usize)?
                .checked_mul(channels)?;
            if len == 0 || len != expected || len > isize::MAX as usize || data.is_null() {
                return None;
            }
            Some(GraphicsPlacement {
                image_id,
                generation: read!(IMAGE_GENERATION, u64, 0),
                format,
                image_px: (width, height),
                pixels: slice::from_raw_parts(data, len),
                cell: (info.viewport_col, info.viewport_row),
                grid_size: (info.grid_cols, info.grid_rows),
                render_px: (info.pixel_width, info.pixel_height),
                offset_px: (
                    placement_data!(PLACEMENT_X_OFFSET, u32),
                    placement_data!(PLACEMENT_Y_OFFSET, u32),
                ),
                z: placement_data!(PLACEMENT_Z, i32),
                source: (
                    info.source_x,
                    info.source_y,
                    info.source_width,
                    info.source_height,
                ),
            })
        }
    }
}
