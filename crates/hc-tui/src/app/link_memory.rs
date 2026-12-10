//! hc-tui only (`[ui.local_links]`): remembered OSC 8 links.
//!
//! hc core replays a screen without its OSC 8 hyperlinks: after a focus
//! switch the pane is repainted (a warm screen-only paint, or a cold
//! history replay) and every link it showed is gone from the VT, though
//! the text is the same. Before a switch hands the panes over, the
//! visible panes' linked rows are remembered by their text; a click on a
//! cell without a live link falls back to the remembered span of an
//! identical row.

use std::collections::HashMap;

use hc_vt::LinkSpan;

use super::App;

/// Scrollback rows above the screen read on each remember, so links that
/// scrolled off shortly before a switch survive a cold replay too.
const SCROLLBACK_ROWS: usize = 500;
/// Remembered rows kept per terminal; the oldest go first.
const ROWS_PER_TERMINAL: usize = 2000;

/// One terminal's remembered linked rows, keyed by row text.
#[derive(Debug, Default)]
pub(super) struct LinkMemory {
    rows: HashMap<String, (u64, Vec<LinkSpan>)>,
    stamp: u64,
}

impl LinkMemory {
    fn remember(&mut self, text: String, spans: Vec<LinkSpan>) {
        self.stamp += 1;
        self.rows.insert(text, (self.stamp, spans));
        if self.rows.len() > ROWS_PER_TERMINAL {
            let oldest = self
                .rows
                .iter()
                .min_by_key(|(_, (stamp, _))| *stamp)
                .map(|(text, _)| text.clone());
            if let Some(oldest) = oldest {
                self.rows.remove(&oldest);
            }
        }
    }

    /// The URI remembered under `col` of a row whose text is `text`.
    pub(super) fn uri_at(&self, text: &str, col: u16) -> Option<&str> {
        self.rows
            .get(text)?
            .1
            .iter()
            .find(|span| span.start <= col && col < span.end)
            .map(|span| span.uri.as_str())
    }
}

impl App {
    /// Remember the linked rows of every pane on screen. Called before a
    /// focus switch repaints them; a no-op while the gesture is off.
    pub(super) fn remember_links(&mut self) {
        if !self.shell.local_links.enabled {
            return;
        }
        for id in self.visible_panes() {
            let Some(vt) = self.displayed_pane(&id).and_then(|pane| pane.vt_ref()) else {
                continue;
            };
            let (Ok((cols, rows)), Ok(total)) = (vt.size(), vt.total_rows()) else {
                continue;
            };
            let first = total.saturating_sub(usize::from(rows) + SCROLLBACK_ROWS);
            let mut found = Vec::new();
            for row in first..total {
                let Ok(row) = u32::try_from(row) else {
                    break;
                };
                let spans = vt.hyperlink_spans(row).unwrap_or_default();
                if spans.is_empty() {
                    continue;
                }
                if let Ok(text) = vt.screen_row_text(row, cols)
                    && !text.trim().is_empty()
                {
                    found.push((text, spans));
                }
            }
            if found.is_empty() {
                continue;
            }
            let memory = self.link_memory.entry(id).or_default();
            for (text, spans) in found {
                memory.remember(text, spans);
            }
        }
    }

    /// The remembered URI for a click on `row`/`col` of `pane_id`'s VT,
    /// matched by the row's current text.
    pub(super) fn remembered_link(
        &self,
        pane_id: &str,
        vt: &hc_vt::Vt,
        row: u32,
        col: u16,
    ) -> Option<String> {
        let memory = self.link_memory.get(pane_id)?;
        let (cols, _) = vt.size().ok()?;
        let text = vt.screen_row_text(row, cols).ok()?;
        memory.uri_at(&text, col).map(str::to_owned)
    }
}
