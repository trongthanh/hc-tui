//! OSC 8 hyperlink reads: the URI a cell was printed under, for the
//! link-open gesture. Rows are absolute screen rows (scrollback plus
//! viewport), the space selection and copy mode already use.

use std::ptr;

use crate::ffi;
use crate::screen_text::{ok, screen_point};
use crate::vt::{Error, Vt};

impl Vt {
    /// The OSC 8 URI of the cell at `col` on absolute screen row `row`,
    /// or `None` when the cell carries no hyperlink. Positions outside
    /// the buffer read as `None`.
    pub fn hyperlink_uri(&self, col: u16, row: u32) -> Result<Option<String>, Error> {
        let (cols, _) = self.size()?;
        let rows = self.total_rows()?;
        if col >= cols || usize::try_from(row).map_or(true, |row| row >= rows) {
            return Ok(None);
        }
        let grid_ref = self.grid_ref(screen_point(col, row))?;
        let mut required = 0usize;
        // SAFETY: `grid_ref` was just resolved and nothing mutates the
        // terminal before the reads below; a NULL buffer only asks for size.
        let result = unsafe {
            ffi::ghostty_grid_ref_hyperlink_uri(&grid_ref, ptr::null_mut(), 0, &mut required)
        };
        if result != ffi::OUT_OF_SPACE {
            ok(result)?;
        }
        if required == 0 {
            return Ok(None);
        }
        let mut buffer = vec![0u8; required];
        unsafe {
            ok(ffi::ghostty_grid_ref_hyperlink_uri(
                &grid_ref,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut required,
            ))?;
        }
        buffer.truncate(required);
        Ok(Some(String::from_utf8_lossy(&buffer).into_owned()))
    }
}
