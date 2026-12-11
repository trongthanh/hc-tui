// Derived from herdr crates/ghostty-vt/src/lib.rs (Apache-2.0).
//! Decode in-band PNGs for Ghostty without permitting file transports.

use std::{ffi::c_void, io::Cursor, ptr, slice, sync::Once};

const MAX_RGBA_BYTES: usize = 16 * 1024 * 1024;

#[repr(C)]
struct SysImage {
    width: u32,
    height: u32,
    data: *mut u8,
    data_len: usize,
}

unsafe extern "C" {
    fn ghostty_sys_set(option: i32, value: *const c_void) -> i32;
    fn ghostty_alloc(allocator: *const c_void, len: usize) -> *mut u8;
}

pub(super) fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        // SAFETY: before any VT is constructed, register a process-lifetime
        // callback with GHOSTTY_SYS_OPT_DECODE_PNG (sys.h).
        unsafe { ghostty_sys_set(1, (decode as *const ()).cast()) };
    });
}

unsafe extern "C" fn decode(
    _: *mut c_void,
    allocator: *const c_void,
    data: *const u8,
    len: usize,
    out: *mut SysImage,
) -> bool {
    if data.is_null() || out.is_null() || len > MAX_RGBA_BYTES {
        return false;
    }
    // SAFETY: Ghostty provides len readable bytes, a live allocator (or
    // null for its default), and a writable SysImage during the call.
    let bytes = unsafe { slice::from_raw_parts(data, len) };
    let Some((width, height, rgba)) = rgba(bytes) else {
        return false;
    };
    let dest = unsafe { ghostty_alloc(allocator, rgba.len()) };
    if dest.is_null() {
        return false;
    }
    // SAFETY: dest is a fresh buffer of exactly rgba.len() bytes. Ghostty
    // takes ownership with the matching allocator when we return true.
    unsafe {
        ptr::copy_nonoverlapping(rgba.as_ptr(), dest, rgba.len());
        out.write(SysImage {
            width,
            height,
            data: dest,
            data_len: rgba.len(),
        });
    }
    true
}

fn rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: MAX_RGBA_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if len > MAX_RGBA_BYTES || reader.output_buffer_size() > len {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    if info.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    match info.color_type {
        png::ColorType::Rgba => out = buf,
        png::ColorType::Rgb => {
            for p in buf.as_chunks::<3>().0 {
                out.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for p in buf {
                out.extend_from_slice(&[p, p, p, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for p in buf.as_chunks::<2>().0 {
                out.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    (out.len() == len).then_some((width, height, out))
}
