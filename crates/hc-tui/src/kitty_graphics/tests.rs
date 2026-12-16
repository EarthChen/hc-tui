//! What the host terminal receives for the images a pane's VT holds. The
//! expected bytes are written out by hand from the kitty graphics
//! protocol, not produced by the encoder.

use hc_vt::{KittyFormat, KittyImage, KittyImageInfo, KittyPlacement};
use ratatui::layout::Rect;

use super::{HostGraphics, Wanted};

const AREA: Rect = Rect {
    x: 10,
    y: 5,
    width: 20,
    height: 10,
};

fn image(id: u32, generation: u64) -> KittyImageInfo {
    KittyImageInfo {
        id,
        width: 2,
        height: 2,
        format: KittyFormat::Rgba,
        generation,
    }
}

/// A 4x2 cell placement of a 2x2 image, 10x20 pixel cells.
fn placement(col: i32, row: i32) -> KittyPlacement {
    KittyPlacement {
        image_id: 7,
        placement_id: 0,
        z: 0,
        col,
        row,
        cols: 4,
        rows: 2,
        pixel_width: 40,
        pixel_height: 40,
        source_x: 0,
        source_y: 0,
        source_width: 2,
        source_height: 2,
        x_offset: 0,
        y_offset: 0,
    }
}

fn wanted(pane: &str, generation: u64, placement: KittyPlacement) -> Wanted {
    Wanted {
        pane: pane.into(),
        area: AREA,
        cell: (10, 20),
        image: image(placement.image_id, generation),
        placement,
        duplicate: 0,
    }
}

/// Four RGBA pixels: red, green, blue, white. Base64 computed outside
/// the code under test.
const PIXELS_B64: &str = "/wAA/wD/AP8AAP///////w==";

fn load(w: &Wanted) -> Option<KittyImage> {
    let data = vec![
        255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
    ];
    Some(KittyImage {
        info: w.image,
        data,
    })
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

#[test]
fn a_new_image_is_uploaded_then_placed_at_the_pane_cell() {
    let mut host = HostGraphics::default();
    let out = text(host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load));
    // Pane origin (10,5) plus viewport cell (2,1) is screen column 13,
    // row 7 in one-based coordinates.
    let expected = format!(
        "\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10000,q=2,m=0;{PIXELS_B64}\x1b\\\
         \x1b[7;13H\x1b_Ga=p,i=10000,p=1,c=4,r=2,z=0,C=1,q=2;\x1b\\"
    );
    assert_eq!(out, expected);
}

#[test]
fn an_unchanged_frame_sends_nothing() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    host.encode(&frame, &mut load);
    assert!(host.encode(&frame, &mut load).is_empty());
}

#[test]
fn a_moved_placement_is_placed_again_without_a_new_upload() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[wanted("p1", 1, placement(2, 3))], &mut load));
    assert_eq!(
        out,
        "\x1b[9;13H\x1b_Ga=p,i=10000,p=1,c=4,r=2,z=0,C=1,q=2;\x1b\\"
    );
}

#[test]
fn a_placement_that_goes_away_is_deleted_and_its_image_freed() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[], &mut load));
    assert_eq!(
        out,
        "\x1b_Ga=d,d=i,i=10000,p=1,q=2;\x1b\\\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\"
    );
    // Nothing left to say about it.
    assert!(host.encode(&[], &mut load).is_empty());
}

#[test]
fn new_pixels_under_the_same_image_id_replace_the_upload() {
    let mut host = HostGraphics::default();
    host.encode(&[wanted("p1", 1, placement(2, 1))], &mut load);
    let out = text(host.encode(&[wanted("p1", 2, placement(2, 1))], &mut load));
    let expected = format!(
        "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\\
         \x1b_Ga=t,t=d,f=32,s=2,v=2,i=10001,q=2,m=0;{PIXELS_B64}\x1b\\\
         \x1b[7;13H\x1b_Ga=p,i=10001,p=1,c=4,r=2,z=0,C=1,q=2;\x1b\\"
    );
    assert_eq!(out, expected);
}

#[test]
fn large_images_upload_in_3072_byte_chunks() {
    let mut host = HostGraphics::default();
    let big = |w: &Wanted| {
        Some(KittyImage {
            info: w.image,
            data: vec![0; 3072 * 2 + 3],
        })
    };
    let out = text(host.encode(&[wanted("p1", 1, placement(0, 0))], &mut { big }));
    let chunk = "AAAA".repeat(1024); // 3072 zero bytes
    let expected_start = format!(
        "\x1b_Ga=t,t=d,f=32,s=2,v=2,i=10000,q=2,m=1;{chunk}\x1b\\\
         \x1b_Gm=1;{chunk}\x1b\\\x1b_Gm=0;AAAA\x1b\\"
    );
    assert!(out.starts_with(&expected_start), "{out:.200}");
}

#[test]
fn a_placement_scrolled_partly_above_the_pane_is_cropped_to_what_shows() {
    let mut host = HostGraphics::default();
    // A 3x3 cell placement of a 30x30 image whose top row has scrolled out.
    let p = KittyPlacement {
        cols: 3,
        rows: 3,
        pixel_width: 30,
        pixel_height: 30,
        source_width: 30,
        source_height: 30,
        ..placement(0, -1)
    };
    let mut w = wanted("p1", 1, p);
    w.cell = (10, 10);
    w.image.width = 30;
    w.image.height = 30;
    let out = text(host.encode(&[w], &mut load));
    // Two rows show, from pixel row 10 down, drawn at the pane's top row.
    assert!(
        out.ends_with("\x1b[6;11H\x1b_Ga=p,i=10000,p=1,c=3,r=2,z=0,C=1,q=2,y=10,h=20;\x1b\\"),
        "{out:?}"
    );
}

#[test]
fn placements_outside_the_pane_draw_nothing() {
    let mut host = HostGraphics::default();
    let beside = wanted("p1", 1, placement(20, 0));
    let below = wanted("p1", 1, placement(0, 10));
    assert!(host.encode(&[beside, below], &mut load).is_empty());

    let mut empty = wanted("p1", 1, placement(0, 0));
    empty.area.height = 0;
    assert!(host.encode(&[empty], &mut load).is_empty());
}

#[test]
fn a_cleared_host_screen_frees_its_images_and_gets_everything_again() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    host.encode(&frame, &mut load);
    // A full clear drops images on some hosts and keeps them on others, so
    // the old upload is freed (a silent no-op where the host dropped it).
    let freed = text(host.release_all());
    assert_eq!(freed, "\x1b_Ga=d,d=I,i=10000,q=2;\x1b\\");
    let out = text(host.encode(&frame, &mut load));
    assert!(out.contains("i=10001,q=2,m=0"), "{out:?}");
    assert!(out.contains("a=p,i=10001"), "{out:?}");
    assert!(!out.contains("a=d"), "{out:?}");
    // Nothing is left to free twice.
    assert!(HostGraphics::default().release_all().is_empty());
}

#[test]
fn pixels_that_are_not_ready_are_retried_on_the_next_frame() {
    let mut host = HostGraphics::default();
    let frame = [wanted("p1", 1, placement(2, 1))];
    assert!(host.encode(&frame, &mut |_: &Wanted| None).is_empty());
    assert!(!host.encode(&frame, &mut load).is_empty());
}

#[test]
fn two_panes_keep_separate_images_with_the_same_program_id() {
    let mut host = HostGraphics::default();
    let out = text(host.encode(
        &[
            wanted("p1", 1, placement(0, 0)),
            wanted("p2", 1, placement(0, 0)),
        ],
        &mut load,
    ));
    assert!(out.contains("i=10000,q=2,m=0"), "{out:?}");
    assert!(out.contains("i=10001,q=2,m=0"), "{out:?}");
    // Closing one pane's image leaves the other alone.
    let out = text(host.encode(&[wanted("p2", 1, placement(0, 0))], &mut load));
    assert!(out.contains("d=I,i=10000"), "{out:?}");
    assert!(!out.contains("i=10001"), "{out:?}");
}

#[test]
fn graphics_answers_are_cut_out_of_a_mixed_reply() {
    let mixed = b"\x1b[?62;22c\x1b_Gi=31;OK\x1b\\\x1b[0n\x1b_Gi=32;EINVAL\x1b\\";
    assert_eq!(
        super::without_graphics_answers(mixed),
        b"\x1b[?62;22c\x1b[0n"
    );
    assert_eq!(super::without_graphics_answers(b"abc"), b"abc");
    // An answer cut short is kept: dropping it would swallow what follows.
    assert_eq!(
        super::without_graphics_answers(b"a\x1b_Gi=1;OK"),
        b"a\x1b_Gi=1;OK"
    );
}

#[test]
fn anonymous_and_explicit_placements_of_one_image_all_reach_the_host() {
    // The VT numbers a program's anonymous placements and its explicit ones
    // from the same counter, so these three report ids that collide.
    let mut vt = hc_vt::Vt::new(80, 24, 0);
    vt.enable_kitty_graphics().unwrap();
    vt.feed(b"\x1b_Ga=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2;/wAA/wD/AP8AAP///////w==\x1b\\");
    vt.feed(b"\x1b[5;1H\x1b_Ga=p,i=7,c=4,r=2,q=2\x1b\\");
    vt.feed(b"\x1b[9;1H\x1b_Ga=p,i=7,p=1,c=4,r=2,q=2\x1b\\");
    let mut frame = Vec::new();
    super::collect(&mut frame, "p1", AREA, &vt);
    assert_eq!(frame.len(), 3);
    assert!(
        frame.iter().any(|w| w.duplicate > 0),
        "the VT must report a colliding id for this test to mean anything"
    );
    let ids: std::collections::HashSet<_> = frame
        .iter()
        .map(|w| (w.placement.placement_id, w.duplicate))
        .collect();
    assert_eq!(ids.len(), 3, "each placement needs its own key: {ids:?}");

    let mut host = HostGraphics::default();
    let mut load_from_vt = |w: &Wanted| vt.kitty_image(w.image.id);
    let out = text(host.encode(&frame, &mut load_from_vt));
    assert_eq!(out.matches("a=p,").count(), 3, "{out:?}");
    // The frame is the same next time: nothing thrashes.
    assert!(host.encode(&frame, &mut load_from_vt).is_empty());
}
