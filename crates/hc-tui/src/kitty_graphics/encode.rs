// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Kitty graphics command bytes for the host terminal.

use std::fmt::Write as _;

use hc_vt::KittyFormat;

use super::clip::Clipped;
use crate::selection::base64_encode;

/// Raw bytes per upload chunk. A multiple of three, so each chunk encodes
/// to base64 on its own.
const CHUNK_BYTES: usize = 3072;

const fn format_code(format: KittyFormat) -> u32 {
    match format {
        KittyFormat::Rgb => 24,
        KittyFormat::Rgba => 32,
    }
}

/// `a=t`: store pixels under `host_id`, split into chunks. Quiet, so the
/// host sends no reply into the pane's input.
pub(super) fn upload(
    out: &mut Vec<u8>,
    host_id: u32,
    (width, height): (u32, u32),
    format: KittyFormat,
    data: &[u8],
) {
    let control = format!(
        "a=t,t=d,f={},s={width},v={height},i={host_id},q=2",
        format_code(format)
    );
    let mut chunks = data.chunks(CHUNK_BYTES).peekable();
    let Some(first) = chunks.next() else {
        return;
    };
    let more = u8::from(chunks.peek().is_some());
    push_apc(out, &format!("{control},m={more}"), &base64_encode(first));
    while let Some(chunk) = chunks.next() {
        let more = u8::from(chunks.peek().is_some());
        push_apc(out, &format!("m={more}"), &base64_encode(chunk));
    }
}

/// `a=p`: show the stored image at a screen cell without moving the cursor.
pub(super) fn place(out: &mut Vec<u8>, host_id: u32, placement_id: u32, z: i32, c: Clipped) {
    out.extend_from_slice(format!("\x1b[{};{}H", c.y + 1, c.x + 1).as_bytes());
    let mut control = format!(
        "a=p,i={host_id},p={placement_id},c={},r={},z={z},C=1,q=2",
        c.cols, c.rows
    );
    for (key, value) in [
        ("x", c.source_x),
        ("y", c.source_y),
        ("w", c.source_width),
        ("h", c.source_height),
        ("X", c.x_offset),
        ("Y", c.y_offset),
    ] {
        if value > 0 {
            let _ = write!(control, ",{key}={value}");
        }
    }
    push_apc(out, &control, "");
}

/// Remove one placement; the image stays stored.
pub(super) fn delete_placement(out: &mut Vec<u8>, host_id: u32, placement_id: u32) {
    push_apc(
        out,
        &format!("a=d,d=i,i={host_id},p={placement_id},q=2"),
        "",
    );
}

/// Remove an image and free its pixels.
pub(super) fn delete_image(out: &mut Vec<u8>, host_id: u32) {
    push_apc(out, &format!("a=d,d=I,i={host_id},q=2"), "");
}

fn push_apc(out: &mut Vec<u8>, control: &str, payload: &str) {
    out.extend_from_slice(format!("\x1b_G{control};{payload}\x1b\\").as_bytes());
}
