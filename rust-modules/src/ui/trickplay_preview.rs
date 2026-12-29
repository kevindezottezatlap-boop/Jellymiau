//! Seek-preview thumbnails over the playhead: one Jellyfin trickplay tile, fetched and decoded on
//! a worker, uploaded on the main thread and drawn by the player HUD while a scrub is in flight.
//!
//! Split of work, and why: the HUD draw must never block, so nothing here touches the network or
//! the decoder on the draw thread. The worker answers a single monotonically numbered request
//! ([`request`]) and publishes either pixels (a new tile) or the fact that the tile already on the
//! GPU is the right one (the playhead moved inside the same thumbnail). The main thread uploads
//! the pixels ([`prepare`]) and asks for the texture that answers THIS frame's request
//! ([`texture_for`]); a texture that answers an older request is never drawn, so a fast scrub shows
//! no thumbnail rather than a wrong one.
//!
//! Adapted from `sostk/native-jelly` (`appkit/scrub_preview.rs` and `jf/trickplay.rs`,
//! GPL-3.0-or-later): the tile maths lives in [`crate::jellyfin::trickplay`], and this file keeps
//! its coalescing rule and its one-shared-decode budget, simplified to the one preview Butaca
//! draws.

use std::sync::{Condvar, Mutex, OnceLock};

use crate::jellyfin::trickplay::Manifest;

struct Want {
    seq: u64,
    item: String,
    source: String,
    ms: i64,
}

struct Ready {
    seq: u64,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

#[derive(Default)]
struct State {
    seq: u64,
    want: Option<Want>,
    ready: Option<Ready>,
    tex: u32,
    tex_w: u32,
    tex_h: u32,
    /// The request the uploaded texture answers.
    tex_seq: u64,
}

static STATE: OnceLock<(Mutex<State>, Condvar)> = OnceLock::new();
/// Kept apart from [`STATE`] on purpose: the worker's first act is to call [`state`], and spawning
/// it inside `STATE`'s own initialiser would re-enter a `OnceLock` that is still being written.
static SPAWNED: OnceLock<()> = OnceLock::new();

fn state() -> &'static (Mutex<State>, Condvar) {
    let pair = STATE.get_or_init(|| (Mutex::new(State::default()), Condvar::new()));
    SPAWNED.get_or_init(|| {
        crate::task::spawn_small("trickplay-preview", worker);
    });
    pair
}

/// A GPU texture the HUD may draw, in the tile's own aspect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    pub tex: u32,
    pub w: u32,
    pub h: u32,
}

/// Ask for the preview of `ms` of `item`, coalescing with the request still in flight. Returns the
/// sequence number this frame must pass to [`prepare`] and [`texture_for`].
pub(crate) fn request(item: &str, source: &str, ms: i64) -> u64 {
    let (lock, cv) = state();
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    st.seq += 1;
    st.want = Some(Want { seq: st.seq, item: item.to_string(), source: source.to_string(), ms });
    cv.notify_one();
    st.seq
}

/// Main-thread GL step: upload the newest decoded tile, replacing the previous one. Cheap when
/// nothing is waiting (the common case: one upload per thumbnail crossed).
pub(crate) fn prepare() {
    let (lock, _) = state();
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    let Some(ready) = st.ready.take() else { return };
    if ready.w == 0 || ready.h == 0 || ready.rgba.len() != ready.w as usize * ready.h as usize * 4 {
        return;
    }
    if st.tex != 0 {
        crate::gfx::delete_tex(st.tex);
    }
    st.tex = crate::img::img_upload_rgba(ready.rgba.as_ptr(), ready.w as i32, ready.h as i32);
    st.tex_w = ready.w;
    st.tex_h = ready.h;
    st.tex_seq = ready.seq;
}

/// The texture that answers exactly this request, or `None` while the worker is still on it.
pub(crate) fn texture_for(seq: u64) -> Option<Preview> {
    let (lock, _) = state();
    let st = lock.lock().unwrap_or_else(|e| e.into_inner());
    (st.tex != 0 && st.tex_seq == seq).then_some(Preview { tex: st.tex, w: st.tex_w, h: st.tex_h })
}

/// The worker: one request at a time, newest wins, one manifest and one decoded tile in hand.
fn worker() {
    let mut cached_item = String::new();
    let mut cached_source = String::new();
    let mut manifest: Option<Manifest> = None;
    let mut tile_key: Option<(u32, u64, u32, u32)> = None;

    loop {
        let want = {
            let (lock, cv) = state();
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            while st.want.is_none() {
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            st.want.take().expect("guarded above")
        };

        let Some(client) = crate::jellyfin::client() else {
            answer(want.seq);
            continue;
        };

        if want.item != cached_item || want.source != cached_source {
            manifest = client.trickplay_info(&want.item).and_then(|m| Manifest::select(&m, &want.source));
            cached_item = want.item.clone();
            cached_source = want.source.clone();
            tile_key = None;
            if manifest.is_none() {
                crate::log("trickplay: this item has no usable manifest");
            }
        }
        let Some(manifest) = manifest.as_ref() else {
            answer(want.seq);
            continue;
        };
        let Some(tile) = manifest.tile(want.ms) else {
            answer(want.seq);
            continue;
        };
        let key = (manifest.width, tile.sheet, tile.x, tile.y);
        if tile_key == Some(key) {
            // The playhead moved to another position inside the thumbnail already on the GPU.
            same_tile(want.seq);
            continue;
        }

        let path = manifest.sheet_path(&want.item, &want.source, tile.sheet);
        let Some(bytes) = client.get_media_bytes(&path) else {
            crate::log("trickplay: the sheet fetch failed");
            answer(want.seq);
            continue;
        };
        let Some((w, h, rgba)) = crate::img::img_decode_owned(&bytes) else {
            crate::log("trickplay: the sheet did not decode");
            answer(want.seq);
            continue;
        };
        let Some((tw, th, tile_rgba)) = crop(&rgba, w, h, tile.x, tile.y, tile.w, tile.h) else {
            crate::log("trickplay: the tile lies outside the decoded sheet");
            answer(want.seq);
            continue;
        };
        tile_key = Some(key);
        let (lock, _) = state();
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.ready = Some(Ready { seq: want.seq, w: tw, h: th, rgba: tile_rgba });
    }
}

/// This position maps to the tile already fetched. The texture in hand may be uploaded or still
/// waiting in `ready`; only when nothing is pending does the GPU hold that tile, and only then may
/// the new sequence be pinned to it. Pinning it earlier would let the OLD texture answer a request
/// for a NEW position.
fn same_tile(seq: u64) {
    let (lock, _) = state();
    let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
    if st.ready.is_none() {
        st.tex_seq = seq;
    }
}

/// The worker could not answer `seq` (no client, no manifest, a failed fetch or decode). No
/// sequence is pinned: [`texture_for`] must refuse to draw a still for a position it does not
/// represent.
fn answer(_seq: u64) {}

/// Crop one tile out of a decoded RGBA sheet. `None` when the rectangle does not fit, which is a
/// malformed manifest talking, not a decode failure.
pub(crate) fn crop(
    rgba: &[u8],
    sheet_w: u32,
    sheet_h: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    if w == 0 || h == 0 || rgba.len() != sheet_w as usize * sheet_h as usize * 4 {
        return None;
    }
    if x.checked_add(w)? > sheet_w || y.checked_add(h)? > sheet_h {
        return None;
    }
    let stride = sheet_w as usize * 4;
    let row = w as usize * 4;
    let mut out = Vec::with_capacity(row * h as usize);
    for line in 0..h as usize {
        let start = (y as usize + line) * stride + x as usize * 4;
        out.extend_from_slice(&rgba[start..start + row]);
    }
    Some((w, h, out))
}

#[cfg(test)]
mod tests {
    use super::crop;

    fn sheet(w: u32, h: u32) -> Vec<u8> {
        // Each pixel encodes its own coordinates, so a wrong crop is visible byte for byte.
        (0..w * h)
            .flat_map(|i| {
                let x = i % w;
                let y = i / w;
                [x as u8, y as u8, 0, 255]
            })
            .collect()
    }

    #[test]
    fn a_tile_is_cropped_row_by_row_from_the_sheet() {
        let px = sheet(4, 3);
        let (w, h, tile) = crop(&px, 4, 3, 1, 1, 2, 2).expect("inside the sheet");
        assert_eq!((w, h), (2, 2));
        assert_eq!(tile, vec![1, 1, 0, 255, 2, 1, 0, 255, 1, 2, 0, 255, 2, 2, 0, 255]);
        // The last tile of the last row is legal.
        assert!(crop(&px, 4, 3, 2, 2, 2, 1).is_some());
    }

    #[test]
    fn a_tile_that_does_not_fit_or_a_short_buffer_is_refused() {
        let px = sheet(4, 3);
        assert!(crop(&px, 4, 3, 3, 0, 2, 1).is_none(), "past the right edge");
        assert!(crop(&px, 4, 3, 0, 2, 1, 2).is_none(), "past the bottom edge");
        assert!(crop(&px, 4, 3, 0, 0, 0, 1).is_none(), "empty tile");
        assert!(crop(&px[..px.len() - 4], 4, 3, 0, 0, 1, 1).is_none(), "buffer disagrees with the size");
    }
}
