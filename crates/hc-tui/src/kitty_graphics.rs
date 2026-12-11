// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Host-side Kitty commands built from decoded VT state, never raw pane APCs.

use std::io::Write;

use hc_vt::{GraphicsPlacement, PixelFormat};
use ratatui::layout::Rect;

#[derive(Default)]
pub struct Frame {
    pub(crate) bytes: Vec<u8>,
    pub(crate) live_ids: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placement {
    pub cells: Rect,
    source: (u32, u32, u32, u32),
    offset: (u32, u32),
    z: i32,
}

impl Placement {
    pub(crate) fn clipped(
        image: &GraphicsPlacement<'_>,
        area: Rect,
        pitch: (u32, u32),
    ) -> Option<Self> {
        let (x, cols, sx, sw, dx) = clip_axis(
            image.cell.0,
            image.grid_size.0,
            area.width,
            pitch.0,
            image.offset_px.0,
            image.render_px.0,
            (image.source.0, image.source.2, image.image_px.0),
        )?;
        let (y, rows, sy, sh, dy) = clip_axis(
            image.cell.1,
            image.grid_size.1,
            area.height,
            pitch.1,
            image.offset_px.1,
            image.render_px.1,
            (image.source.1, image.source.3, image.image_px.1),
        )?;
        Some(Self {
            cells: Rect::new(area.x + x, area.y + y, cols, rows),
            source: (sx, sy, sw, sh),
            offset: (dx, dy),
            z: image.z,
        })
    }

    pub(crate) fn encode(self, out: &mut Vec<u8>, id: u32, placement_id: usize) {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.cells;
        let (sx, sy, sw, sh) = self.source;
        let (dx, dy) = self.offset;
        let z = self.z;
        // C=1: placement never advances the outer cursor.
        let _ = write!(
            out,
            "\x1b[{};{}H\x1b_Ga=p,i={id},p={placement_id},c={width},r={height},z={z},C=1,q=2,x={sx},y={sy},w={sw},h={sh},X={dx},Y={dy};\x1b\\",
            y + 1,
            x + 1
        );
    }
}

/// Intersect the placement's grid with the pane and map clipped cell
/// boundaries to source pixels. Unclipped edges keep the full source crop.
fn clip_axis(
    cell: i32,
    cells: u32,
    extent: u16,
    pitch: u32,
    offset: u32,
    render: u32,
    (source, length, image): (u32, u32, u32),
) -> Option<(u16, u16, u32, u32, u32)> {
    let start = i64::from(cell);
    let end = start + i64::from(cells);
    let visible_start = start.max(0);
    let visible_end = end.min(i64::from(extent));
    let available = image.checked_sub(source)?;
    let source_len = if length == 0 {
        available
    } else {
        available.min(length)
    };
    if visible_end <= visible_start || source_len == 0 || pitch == 0 {
        return None;
    }
    let scale = |cell_delta: i64| {
        let pixels = (cell_delta as u64 * u64::from(pitch)).saturating_sub(u64::from(offset));
        let render = u64::from(if render == 0 {
            cells.saturating_mul(pitch).max(1)
        } else {
            render
        });
        (pixels.min(render) * u64::from(source_len) / render) as u32
    };
    let first = if visible_start == start {
        0
    } else {
        scale(visible_start - start)
    };
    let last = if visible_end == end {
        source_len
    } else {
        scale(visible_end - start)
    };
    (last > first).then(|| {
        (
            visible_start as u16,
            (visible_end - visible_start) as u16,
            source + first,
            last - first,
            if visible_start == start {
                offset.min(pitch - 1)
            } else {
                0
            },
        )
    })
}

pub(crate) fn delete_image(out: &mut Vec<u8>, id: u32) {
    let _ = write!(out, "\x1b_Ga=d,d=I,i={id},q=2;\x1b\\");
}

pub(crate) fn delete_placement(out: &mut Vec<u8>, id: u32, placement_id: usize) {
    let _ = write!(out, "\x1b_Ga=d,d=i,i={id},p={placement_id},q=2;\x1b\\");
}

pub(crate) fn upload(out: &mut Vec<u8>, id: u32, image: &GraphicsPlacement<'_>) {
    let (w, h) = image.image_px;
    let format = match image.format {
        PixelFormat::Rgb => 24,
        PixelFormat::Rgba => 32,
    };
    let control = format!("a=t,t=d,f={format},s={w},v={h},i={id},q=2,");
    // 3072 raw bytes encode to the Kitty protocol's 4096-byte chunk limit.
    let mut chunks = image.pixels.chunks(3072).peekable();
    let mut prefix = control.as_str();
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        let encoded = crate::selection::base64_encode(chunk);
        let _ = write!(out, "\x1b_G{prefix}m={more};{encoded}\x1b\\");
        prefix = "";
    }
}
