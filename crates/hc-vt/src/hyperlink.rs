//! OSC 8 hyperlink reads: the URI a cell was printed under, for the
//! link-open gesture. Rows are absolute screen rows (scrollback plus
//! viewport), the space selection and copy mode already use.

use std::ptr;

use crate::ffi;
use crate::screen_text::{ok, screen_point};
use crate::vt::{Error, Vt};

/// One run of cells on a row that share an OSC 8 URI: `[start, end)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub start: u16,
    pub end: u16,
    pub uri: String,
}

impl Vt {
    /// Every linked run on absolute screen row `row`, left to right. Rows
    /// whose hyperlink flag is clear cost one call; others read each cell.
    pub fn hyperlink_spans(&self, row: u32) -> Result<Vec<LinkSpan>, Error> {
        let (cols, _) = self.size()?;
        if usize::try_from(row).map_or(true, |row| row >= self.total_rows().unwrap_or(0)) {
            return Ok(Vec::new());
        }
        let grid_ref = self.grid_ref(screen_point(0, row))?;
        let mut raw_row: ffi::Row = 0;
        let mut flagged = false;
        // SAFETY: `grid_ref` was just resolved; the row handle is read at once.
        unsafe {
            ok(ffi::ghostty_grid_ref_row(&grid_ref, &mut raw_row))?;
            ok(ffi::ghostty_row_get(
                raw_row,
                ffi::ROW_DATA_HYPERLINK,
                (&raw mut flagged).cast(),
            ))?;
        }
        let mut spans: Vec<LinkSpan> = Vec::new();
        if !flagged {
            return Ok(spans);
        }
        for col in 0..cols {
            let Some(uri) = self.hyperlink_uri(col, row)? else {
                continue;
            };
            match spans.last_mut() {
                Some(last) if last.end == col && last.uri == uri => last.end = col + 1,
                _ => spans.push(LinkSpan {
                    start: col,
                    end: col + 1,
                    uri,
                }),
            }
        }
        Ok(spans)
    }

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
