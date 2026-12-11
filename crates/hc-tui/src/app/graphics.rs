// Derived from herdr src/kitty_graphics.rs and src/kitty_graphics/surface.rs (Apache-2.0).
//! Reconcile the visible pane VT images with the images owned on the host.

use std::collections::{BTreeMap, hash_map::RandomState};
use std::hash::BuildHasher;

use hc_vt::GraphicsPlacement;
use ratatui::layout::Rect;

use super::App;
use crate::kitty_graphics::{self, Frame, Placement};

const MAX_PLACEMENTS: usize = 256;
const MAX_VISIBLE_BYTES: usize = 32 * 1024 * 1024;

type Source = (u64, u32); // VT incarnation, image id within that VT

struct Visible<'a> {
    image: GraphicsPlacement<'a>,
    placements: Vec<Placement>,
}

struct Displayed {
    id: u32,
    generation: u64,
    placements: Vec<Placement>,
}

#[derive(Default)]
pub(super) struct Scene {
    displayed: BTreeMap<Source, Displayed>,
    area: Rect,
    next_id: u32,
    frame: Frame,
}

impl Scene {
    pub(super) fn take_frame(&mut self) -> Frame {
        std::mem::take(&mut self.frame)
    }

    fn allocate_id(&mut self) -> u32 {
        // A private ID namespace in practice: don't use pane-supplied IDs
        // or start from 1, which a program in the outer shell might use.
        if self.next_id == 0 {
            self.next_id = RandomState::new().hash_one(()) as u32 | (1 << 31);
        }
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        id
    }

    fn update(&mut self, area: Rect, visible: BTreeMap<Source, Visible<'_>>) {
        let mut frame = Frame::default();
        let resized = self.area != area;
        self.area = area;
        self.displayed.retain(|source, old| {
            let keep = !resized
                && visible
                    .get(source)
                    .is_some_and(|entry| old.generation == entry.image.generation);
            if !keep {
                kitty_graphics::delete_image(&mut frame.bytes, old.id);
            }
            keep
        });
        for (source, entry) in visible {
            let id = if let Some(old) = self.displayed.get(&source) {
                if old.placements == entry.placements {
                    continue;
                }
                for p in 1..=old.placements.len() {
                    kitty_graphics::delete_placement(&mut frame.bytes, old.id, p);
                }
                old.id
            } else {
                let id = self.allocate_id();
                kitty_graphics::upload(&mut frame.bytes, id, &entry.image);
                id
            };
            for (index, placement) in entry.placements.iter().enumerate() {
                placement.encode(&mut frame.bytes, id, index + 1);
            }
            self.displayed.insert(
                source,
                Displayed {
                    id,
                    generation: entry.image.generation,
                    placements: entry.placements,
                },
            );
        }
        frame
            .live_ids
            .extend(self.displayed.values().map(|image| image.id));
        self.frame = frame;
    }
}

impl App {
    pub(super) fn compose_graphics(&mut self, area: Rect, mode_bar: Option<Rect>, covered: bool) {
        if !self.shell.kitty_graphics {
            return;
        }
        let mut scene = std::mem::take(&mut self.graphics);
        let mut visible: BTreeMap<Source, Visible<'_>> = BTreeMap::new();
        // Until the overlay compositor provides exact graphics occlusion,
        // hide images under modal UI rather than draw over chrome or dimming.
        if !covered {
            let mut bytes_left = MAX_VISIBLE_BYTES;
            let mut placements_left = MAX_PLACEMENTS;
            for hit in &self.hit_map.panes {
                let Some(vt) = self
                    .displayed_pane(&hit.pane_id)
                    .and_then(|pane| pane.vt_ref())
                else {
                    continue;
                };
                for image in vt.graphics_placements(placements_left) {
                    let Some(placement) = Placement::clipped(&image, hit.inner_rect, vt.cell_px())
                    else {
                        continue;
                    };
                    if mode_bar.is_some_and(|bar| bar.intersects(placement.cells)) {
                        continue;
                    }
                    use std::collections::btree_map::Entry;
                    match visible.entry((vt.id(), image.image_id)) {
                        Entry::Occupied(mut entry) => entry.get_mut().placements.push(placement),
                        Entry::Vacant(entry) => {
                            if image.pixels.len() > bytes_left {
                                continue;
                            }
                            bytes_left -= image.pixels.len();
                            entry.insert(Visible {
                                image,
                                placements: vec![placement],
                            });
                        }
                    }
                    placements_left -= 1;
                }
            }
        }
        scene.update(area, visible);
        self.graphics = scene;
    }
}

#[cfg(test)]
#[path = "graphics_tests.rs"]
mod tests;
