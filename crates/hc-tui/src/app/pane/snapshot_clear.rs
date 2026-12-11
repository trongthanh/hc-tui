// Derived from herdr-core crates/ghostty-vt/src/lib.rs (Apache-2.0).
//! A warm attach inherits image placements, but the core's text-only
//! snapshot starts by erasing the display. Ghostty's ED2 also deletes
//! visible Kitty placements; ED0 at home clears the same cells without
//! deleting images. Re-enter an existing alternate buffer without the
//! implicit DECSET 1049 clear. Only touch recognized core snapshots.

use std::borrow::Cow;

pub(in crate::app) const CORE_SNAPSHOT_HEADER: &[u8] = b"\x18\x1b[!p\x1b[?2026l\x1b[?9l\x1b[?1000l\x1b[?1001l\x1b[?1002l\x1b[?1003l\x1b[?1004l\
\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1016l\x1b[?2004l\x1b[?1l\x1b[?66l\x1b[?2031l\x1b[?2048l\x1b[=0;1u\
\x1b[?1049l\x1b[?1047l\x1b[?47l\x1b[H\x1b[2J";

use super::{
    Live,
    sync_output::{self, SyncOutput},
};
use hc_vt::Vt;
use std::time::Instant;

const ALT_ENTER: &[u8] = b"\x1b[?1049h";
const ALT_PREAMBLE: &[u8] = b"\x1b[?1049h\x1b[!p";
const BARRIER: &[u8] = b"\x1b[?9001";

#[derive(Default)]
pub(super) struct SnapshotClear {
    /// A proper prefix of the header is fully represented by its length.
    matched: usize,
    was_alternate: bool,
    tail: Vec<u8>,
}

impl SnapshotClear {
    pub(super) fn new(vt: &Vt) -> Self {
        Self {
            was_alternate: vt.alt_screen().unwrap_or(false),
            ..Self::default()
        }
    }

    fn filter<'a>(pending: &mut Option<Self>, bytes: &'a [u8]) -> (Cow<'a, [u8]>, Option<usize>) {
        let Some(state) = pending.as_mut() else {
            return (Cow::Borrowed(bytes), None);
        };
        if state.matched == CORE_SNAPSHOT_HEADER.len() {
            let mut tail = std::mem::take(&mut state.tail);
            let joined = if tail.is_empty() {
                Cow::Borrowed(bytes)
            } else {
                tail.extend_from_slice(bytes);
                Cow::Owned(tail)
            };
            return Self::find_alt(pending, joined, 0);
        }

        let matched = state.matched;
        let remaining = &CORE_SNAPSHOT_HEADER[matched..];
        if bytes.len() < remaining.len() && remaining.starts_with(bytes) {
            state.matched += bytes.len();
            return (Cow::Borrowed(&[]), None);
        }
        let replace = bytes.starts_with(remaining);
        let scan_alt = replace && state.was_alternate;
        if scan_alt {
            state.matched = CORE_SNAPSHOT_HEADER.len();
        } else {
            *pending = None;
        }
        if !replace && matched == 0 {
            return (Cow::Borrowed(bytes), None);
        }
        let mut output = CORE_SNAPSHOT_HEADER[..matched].to_vec();
        output.extend_from_slice(bytes);
        if replace {
            output[CORE_SNAPSHOT_HEADER.len() - 2] = b'0';
        }
        if scan_alt {
            Self::find_alt(pending, Cow::Owned(output), CORE_SNAPSHOT_HEADER.len())
        } else {
            (Cow::Owned(output), None)
        }
    }

    fn find_alt<'a>(
        pending: &mut Option<Self>,
        mut bytes: Cow<'a, [u8]>,
        from: usize,
    ) -> (Cow<'a, [u8]>, Option<usize>) {
        // The core emits this pair after the serialized primary screen.
        // Stop at the mode barrier so a live DECSET 1049 still clears
        // graphics, even if it arrives in the same DATA frame.
        for at in from..bytes.len() {
            let rest = &bytes[at..];
            if rest.starts_with(ALT_PREAMBLE) {
                *pending = None;
                return (bytes, Some(at));
            }
            if rest.starts_with(BARRIER) {
                *pending = None;
                return (bytes, None);
            }
            if ALT_PREAMBLE.starts_with(rest) || BARRIER.starts_with(rest) {
                pending.as_mut().unwrap().tail.extend_from_slice(rest);
                match &mut bytes {
                    Cow::Borrowed(slice) => *slice = &slice[..at],
                    Cow::Owned(vec) => vec.truncate(at),
                }
                break;
            }
        }
        (bytes, None)
    }

    pub(super) fn flush(self) -> Cow<'static, [u8]> {
        if self.matched == CORE_SNAPSHOT_HEADER.len() {
            Cow::Owned(self.tail)
        } else {
            Cow::Borrowed(&CORE_SNAPSHOT_HEADER[..self.matched])
        }
    }
}

pub(super) fn feed(
    sync: &mut SyncOutput,
    live: &mut Live,
    vt: &mut Option<Vt>,
    bytes: &[u8],
    now: Instant,
) {
    let (bytes, alt_at) = SnapshotClear::filter(&mut live.snapshot_clear, bytes);
    if let Some(at) = alt_at {
        sync_output::feed(sync, live, vt, &bytes[..at], now);
        if let Some(vt) = vt.as_mut() {
            if let Some(repaint) = &mut live.repaint {
                repaint.flush_tail(vt);
            }
            if let Err(error) = vt.enter_alt_for_repaint() {
                live.vt_broken = Some(format!("alternate screen repaint: {error}"));
            }
        }
        sync_output::feed(sync, live, vt, &bytes[at + ALT_ENTER.len()..], now);
    } else {
        sync_output::feed(sync, live, vt, &bytes, now);
    }
    if !live.paint_gate.await_paint()
        && live.repaint.is_none()
        && let Some(pending) = live.snapshot_clear.take()
        && let Some(vt) = vt.as_mut()
    {
        vt.feed(&pending.flush());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_clear_keeps_image_but_live_clear_still_removes_it() {
        for split in 0..=CORE_SNAPSHOT_HEADER.len() {
            let mut vt = Vt::new(20, 12, 4096);
            vt.set_cell_px(8, 16);
            vt.set_graphics_budget(1024 * 1024).unwrap();
            vt.feed(b"old text\x1b[5;5H\x1b_Ga=T,t=d,f=24,i=7,s=1,v=1,c=1,r=1,q=2;/wAA\x1b\\");
            let mut pending = Some(SnapshotClear::default());
            let mut rest = CORE_SNAPSHOT_HEADER[split..].to_vec();
            rest.extend_from_slice(b"new text\x1b[?9001l");
            vt.feed(&SnapshotClear::filter(&mut pending, &CORE_SNAPSHOT_HEADER[..split]).0);
            vt.feed(&SnapshotClear::filter(&mut pending, &rest).0);
            assert!(pending.is_none());
            assert!(vt.screen_row_text(0, 20).unwrap().starts_with("new text"));
            let images = vt.graphics_placements(2);
            assert_eq!(images.len(), 1, "split at {split}");
            assert_eq!(images[0].cell, (4, 4));
            vt.feed(&SnapshotClear::filter(&mut pending, b"\x1b[H\x1b[2J").0);
            assert!(vt.graphics_placements(2).is_empty());
        }
    }

    #[test]
    fn a_live_alternate_enter_after_the_snapshot_is_not_intercepted() {
        let mut pending = Some(SnapshotClear {
            was_alternate: true,
            ..Default::default()
        });
        let mut input = CORE_SNAPSHOT_HEADER.to_vec();
        let live = b"primary text\x1b[?9001l\x1b[?1049h\x1b[!p";
        input.extend(live);
        let (bytes, alt) = SnapshotClear::filter(&mut pending, &input);
        assert!(pending.is_none());
        assert!(alt.is_none());
        assert_eq!(&bytes[CORE_SNAPSHOT_HEADER.len()..], live);
    }

    #[test]
    fn prefix_mismatch_passes_through_and_never_looks_for_later_clears() {
        let mut pending = Some(SnapshotClear::default());
        assert!(
            SnapshotClear::filter(&mut pending, b"\x18\x1b[")
                .0
                .is_empty()
        );
        let next = b"H\x1b[2J";
        assert_eq!(
            SnapshotClear::filter(&mut pending, next).0.as_ref(),
            b"\x18\x1b[H\x1b[2J"
        );
        assert_eq!(
            SnapshotClear::filter(&mut pending, CORE_SNAPSHOT_HEADER)
                .0
                .as_ref(),
            CORE_SNAPSHOT_HEADER
        );
    }
}
