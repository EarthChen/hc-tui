// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Inline images for the host terminal. A pane's VT stores what its
//! program draws; each frame this module turns the visible placements into
//! kitty graphics commands for the host: upload pixels once, place them at
//! the pane's cells, and delete what is gone. It sends only what changed
//! since the last frame, so a quiet screen costs no bytes.
//!
//! The host terminal draws the pixels. Placements are clipped to their
//! pane but not to popups or floating panes above it.

mod clip;
mod encode;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet};

use hc_vt::{KittyImage, KittyImageInfo, KittyPlacement};
use ratatui::layout::Rect;

use clip::{Clipped, clip};

/// Host image ids start here, clear of ids other programs on the host
/// terminal tend to pick.
const FIRST_HOST_IMAGE_ID: u32 = 10_000;

/// One placement a pane wants shown this frame.
#[derive(Debug, Clone)]
pub(crate) struct Wanted {
    /// Identifies the pane, so two panes may reuse the same program ids.
    pub pane: String,
    /// The pane's content rectangle on the host screen.
    pub area: Rect,
    /// Host cell size in pixels, as the pane's VT scales placements.
    pub cell: (u32, u32),
    pub image: KittyImageInfo,
    pub placement: KittyPlacement,
}

type ImageKey = (String, u32);
type PlacementKey = (String, u32, u32);

#[derive(Debug)]
struct HostImage {
    host_id: u32,
    info: KittyImageInfo,
    /// Placement ids are scoped to their image, so each upload counts from 1.
    placements_made: u32,
}

#[derive(Debug)]
struct HostPlacement {
    host_placement_id: u32,
    shown: (Clipped, i32),
}

/// `bytes` without the kitty graphics answers (`ESC _ G … ESC \`) in it.
/// Without `automatic_input`, answers travel as ordinary input; a graphics
/// answer there would type itself into the program.
pub(crate) fn without_graphics_answers(bytes: &[u8]) -> Vec<u8> {
    const START: &[u8] = b"\x1b_G";
    const END: &[u8] = b"\x1b\\";
    let mut kept = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(start) = find(rest, START) {
        let Some(len) = find(&rest[start..], END) else {
            break;
        };
        kept.extend_from_slice(&rest[..start]);
        rest = &rest[start + len + END.len()..];
    }
    kept.extend_from_slice(rest);
    kept
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The placements a pane's VT shows now, ready for [`HostGraphics::encode`].
/// A VT that cannot report them contributes none, so its images leave the
/// screen rather than linger stale.
pub(crate) fn collect(out: &mut Vec<Wanted>, pane: &str, area: Rect, vt: &hc_vt::Vt) {
    let Ok(placements) = vt.kitty_placements() else {
        return;
    };
    for placement in placements {
        let Some(image) = vt.kitty_image_info(placement.image_id) else {
            continue;
        };
        out.push(Wanted {
            pane: pane.to_owned(),
            area,
            cell: vt.cell_px(),
            image,
            placement,
        });
    }
}

/// What the host terminal holds for us, and the commands to bring it in
/// line with a frame.
#[derive(Debug, Default)]
pub(crate) struct HostGraphics {
    // Ordered maps keep the delete commands in a fixed order.
    images: BTreeMap<ImageKey, HostImage>,
    placements: BTreeMap<PlacementKey, HostPlacement>,
    next_image: u32,
}

impl HostGraphics {
    /// Commands that make the host show exactly `frame`. `load` supplies
    /// pixels and runs only for an image the host does not hold yet; when
    /// it returns `None` the placement waits for the next frame.
    pub(crate) fn encode(
        &mut self,
        frame: &[Wanted],
        load: &mut dyn FnMut(&Wanted) -> Option<KittyImage>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        let visible: Vec<(&Wanted, Clipped)> = frame
            .iter()
            .filter_map(|wanted| clip(wanted).map(|clipped| (wanted, clipped)))
            .collect();
        self.delete_gone(&visible, &mut out);
        for (wanted, clipped) in visible {
            // `None`: the pixels are not ready; the next frame retries.
            let _ = self.show(wanted, clipped, load, &mut out);
        }
        out
    }

    /// The host terminal dropped its images and placements, for example
    /// after a full screen clear: send everything again.
    pub(crate) fn forget_host_state(&mut self) {
        self.images.clear();
        self.placements.clear();
    }

    fn delete_gone(&mut self, visible: &[(&Wanted, Clipped)], out: &mut Vec<u8>) {
        let keep_placements: HashSet<PlacementKey> =
            visible.iter().map(|(w, _)| placement_key(w)).collect();
        let keep_images: HashSet<ImageKey> = visible.iter().map(|(w, _)| image_key(w)).collect();

        let images = &self.images;
        self.placements.retain(|key, placement| {
            let keep = keep_placements.contains(key);
            if !keep && let Some(image) = images.get(&(key.0.clone(), key.1)) {
                encode::delete_placement(out, image.host_id, placement.host_placement_id);
            }
            keep
        });
        self.images.retain(|key, image| {
            let keep = keep_images.contains(key);
            if !keep {
                encode::delete_image(out, image.host_id);
            }
            keep
        });
    }

    fn show(
        &mut self,
        wanted: &Wanted,
        clipped: Clipped,
        load: &mut dyn FnMut(&Wanted) -> Option<KittyImage>,
        out: &mut Vec<u8>,
    ) -> Option<()> {
        let host_id = self.ensure_image(wanted, load, out)?;
        let z = wanted.placement.z;
        let key = placement_key(wanted);
        let held = self.placements.get(&key);
        if held.is_some_and(|shown| shown.shown == (clipped, z)) {
            return Some(());
        }
        let host_placement_id = match held {
            Some(shown) => shown.host_placement_id,
            None => {
                let image = self.images.get_mut(&(key.0.clone(), key.1))?;
                image.placements_made += 1;
                image.placements_made
            }
        };
        encode::place(out, host_id, host_placement_id, z, clipped);
        self.placements.insert(
            key,
            HostPlacement {
                host_placement_id,
                shown: (clipped, z),
            },
        );
        Some(())
    }

    /// The host id holding `wanted`'s current pixels, uploading them if the
    /// host has none or has an older picture.
    fn ensure_image(
        &mut self,
        wanted: &Wanted,
        load: &mut dyn FnMut(&Wanted) -> Option<KittyImage>,
        out: &mut Vec<u8>,
    ) -> Option<u32> {
        let key = image_key(wanted);
        if let Some(held) = self.images.get(&key) {
            if held.info == wanted.image {
                return Some(held.host_id);
            }
            // New pixels: free the old upload. Its placements go with it.
            encode::delete_image(out, held.host_id);
            self.images.remove(&key);
            self.placements
                .retain(|(pane, image, _), _| (pane, image) != (&key.0, &key.1));
        }
        let pixels = load(wanted)?;
        self.next_image = self.next_image.max(FIRST_HOST_IMAGE_ID - 1) + 1;
        let host_id = self.next_image;
        encode::upload(
            out,
            host_id,
            (pixels.info.width, pixels.info.height),
            pixels.info.format,
            &pixels.data,
        );
        self.images.insert(
            key,
            HostImage {
                host_id,
                info: wanted.image,
                placements_made: 0,
            },
        );
        Some(host_id)
    }
}

fn image_key(wanted: &Wanted) -> ImageKey {
    (wanted.pane.clone(), wanted.image.id)
}

fn placement_key(wanted: &Wanted) -> PlacementKey {
    (
        wanted.pane.clone(),
        wanted.image.id,
        wanted.placement.placement_id,
    )
}
