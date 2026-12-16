//! A warm attach replays the screen into the VT the pane already has. The
//! replay carries no pixels, so images the program still shows must survive
//! it; an erase the program itself sends later still clears them.

use super::*;

/// The screen-only replay the core sends for a warm attach.
const WARM_PREFIX: &[u8] = b"\x18\x1b[!p\x1b[H\x1b[2J";
/// A 2x2 RGBA image shown over 4x2 cells at the cursor.
const IMAGE: &[u8] = b"\x1b_Ga=T,f=32,s=2,v=2,i=7,c=4,r=2,q=2;/wAA/wD/AP8AAP///////w==\x1b\\";

/// Paints `screen` on an active pane with images on, hands its VT to an
/// observer, and returns the observer once its warm attach is live.
async fn warm_observer(
    screen: &[u8],
) -> (
    Pane,
    mpsc::Receiver<PaneEv>,
    FakeCore,
    mpsc::Receiver<(FakeCore, AttachParams)>,
) {
    let (mut active, mut rx, mut accept) = rig();
    active.set_kitty_graphics(true);
    active.want(Some(spec(Role::Active)));
    let mut core = serve(&mut accept, true).await;
    step(&mut active, &mut rx).await;
    paint(&mut active, &mut rx, &mut core, b"first screen").await;
    raw_paint(&mut active, &mut rx, &mut core, screen).await;
    assert_eq!(active.vt().unwrap().kitty_placements().unwrap().len(), 1);

    let retained = active.take_retained().expect("a screen to hand over");
    let (mut observer, mut orx, mut oaccept) = rig();
    observer.want_retained(Some(spec(Role::Observe)), Some(retained));
    let (mut ocore, params) = timeout(T, oaccept.recv()).await.unwrap().unwrap();
    assert_eq!(params.history, 0);
    ocore
        .serve_attach(testcore::attach_result(
            CH,
            testcore::minimal_terminal(),
            true,
        ))
        .await;
    step_until_live(&mut observer, &mut orx).await;
    (observer, orx, ocore, oaccept)
}

fn placements(pane: &mut Pane) -> usize {
    pane.vt().unwrap().kitty_placements().unwrap().len()
}

#[tokio::test]
async fn a_warm_repaint_keeps_the_images_the_program_shows() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"warm screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(vt_text(&mut observer).contains("warm screen"));
    assert_eq!(placements(&mut observer), 1);
    let image = observer.vt().unwrap().kitty_image(7).expect("pixels kept");
    assert_eq!((image.info.width, image.info.height), (2, 2));
}

#[tokio::test]
async fn a_warm_repaint_of_the_alternate_screen_keeps_its_images() {
    let mut screen = b"\x1b[?1049h\x1b[H\x1b[2J".to_vec();
    screen.extend_from_slice(IMAGE);
    let (mut observer, mut rx, mut core, _accept) = warm_observer(&screen).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"\x1b[?1049h\x1b[H\x1b[2Jfull-screen app");
    paint(&mut observer, &mut rx, &mut core, &replay).await;

    assert!(observer.vt().unwrap().alt_screen().unwrap());
    assert!(vt_text(&mut observer).contains("full-screen app"));
    assert_eq!(placements(&mut observer), 1);
}

#[tokio::test]
async fn an_erase_the_program_sends_after_the_replay_still_clears_images() {
    let (mut observer, mut rx, mut core, _accept) = warm_observer(IMAGE).await;
    let mut replay = WARM_PREFIX.to_vec();
    replay.extend_from_slice(b"warm screen");
    paint(&mut observer, &mut rx, &mut core, &replay).await;
    raw_paint(&mut observer, &mut rx, &mut core, b"\x1b[H\x1b[2J").await;

    assert_eq!(placements(&mut observer), 0);
}
