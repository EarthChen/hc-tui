//! A warm attach replays the screen into the VT the pane already has. The
//! core's replay erases the display with `ED2` and re-enters the alternate
//! screen with `?1049h`; both make libghostty delete the screen's images, and
//! the replay carries no pixels to bring them back. The program is still
//! showing those images, so the replay is rewritten to erase and switch
//! screens without touching them. Only the core's own replay passes through
//! here; an `ED2` the program sends later still clears its images.

/// Home, then erase the display: what the core sends before every screen.
const HOME_ERASE_DISPLAY: &[u8] = b"\x1b[H\x1b[2J";
/// The same erase from the home position, which images survive.
const HOME_ERASE_BELOW: &[u8] = b"\x1b[H\x1b[0J";
/// Enter the alternate screen, clearing it and saving the cursor.
const ENTER_ALT_CLEARING: &[u8] = b"\x1b[?1049h";
/// Save the cursor, then enter the alternate screen without clearing it.
const ENTER_ALT_KEEPING: &[u8] = b"\x1b7\x1b[?47h";

/// The core's screen replay in a form that keeps the screen's images.
pub(super) fn keep_images(replay: &[u8]) -> Vec<u8> {
    let erased = replace_all(replay, HOME_ERASE_DISPLAY, HOME_ERASE_BELOW);
    replace_all(&erased, ENTER_ALT_CLEARING, ENTER_ALT_KEEPING)
}

fn replace_all(bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(at) = rest.windows(from.len()).position(|window| window == from) {
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(to);
        rest = &rest[at + from.len()..];
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erase_and_alt_screen_entry_stop_deleting_images() {
        let replay = b"\x18\x1b[!p\x1b[?1049h\x1b[H\x1b[2Jtext\x1b[H\x1b[2J";
        assert_eq!(
            keep_images(replay),
            b"\x18\x1b[!p\x1b7\x1b[?47h\x1b[H\x1b[0Jtext\x1b[H\x1b[0J"
        );
    }

    #[test]
    fn a_replay_without_either_sequence_is_unchanged() {
        let replay = b"\x18\x1b[!p\x1b[1;1Hrow";
        assert_eq!(keep_images(replay), replay);
    }
}
