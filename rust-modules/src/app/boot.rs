//! Boot-time helpers of the app core: the desktop window size, the panic logger, the replay
//! budget, the direct-server trigger, the cursor and the loop-rate tick. Moved out of `app.rs`
//! verbatim in phase 1a of the UI restructure (a pure move; `pub(crate)` widening only).

use super::*;

/// The window size a DESKTOP should open at, in points: the authored 1920x1080 canvas divided by
/// the smallest whole number that fits the usable display area.
///
/// **An exact divisor, never a best fit.** `surface::scale` will letterbox any drawable it is
/// given, so an arbitrary size would *work* — it would just be soft, because every glyph and icon
/// mask in this app is rasterized for a 1:1 surface (`gfx::snap`, and the crispness contract in
/// `theme.rs`) and a fractional scale resamples all of it. 1/1, 1/2 and 1/3 keep whole texels whole.
///
/// The television is untouched by any of this: it takes the panel, and the canvas IS the surface.
/// A Mac is the case the `surface` doc was written against — 1920x1080 exceeds the usable area of
/// every laptop display Apple ships, so asking for it flatly would put the title bar above the
/// screen and the bottom of the interface under the Dock.
///
/// Falls back to the canvas size if SDL cannot answer, which is the behaviour this replaced.
#[cfg(feature = "hostsim")]
pub(crate) fn desktop_window_size() -> (c_int, c_int) {
    // `BUTACA_WIN=<w>x<h>` overrides the fit entirely.
    // It exists because the fit below is chosen for a HUMAN looking at a window, and a screenshot
    // is not that: on a 1x display the divisor lands on 2 and every shot comes back 960x540, which
    // is half the canvas the UI is authored at. A hairline, a 1px edge-sheen and a snapped glyph
    // are exactly the things that do not survive that, so a shot taken to JUDGE the interface has
    // to be asked for at full size. Off-screen edges are fine for a headless grab: the drawable is
    // the window's own framebuffer, not the part of it the compositor happens to show.
    if let Some(v) = std::env::var_os("BUTACA_WIN") {
        let v = v.to_string_lossy().to_lowercase();
        if let Some((w, h)) = v.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.trim().parse::<c_int>(), h.trim().parse::<c_int>()) {
                if w > 0 && h > 0 {
                    return (w, h);
                }
            }
        }
    }
    let mut r = [0 as c_int; 4]; // SDL_Rect: x, y, w, h
    let ok = unsafe { SDL_GetDisplayUsableBounds(0, r.as_mut_ptr()) } == 0;
    let (uw, uh) = (r[2], r[3]);
    if !ok || uw <= 0 || uh <= 0 {
        return (SCR_W, SCR_H);
    }
    // A little headroom under the usable bounds: a window flush against them reads as a fullscreen
    // that went wrong rather than as a deliberate size.
    for div in 1..=3 {
        let (w, h) = (SCR_W / div, SCR_H / div);
        if w <= (uw as f32 * 0.95) as c_int && h <= (uh as f32 * 0.95) as c_int {
            return (w, h);
        }
    }
    (SCR_W / 3, SCR_H / 3)
}

/// Log every Rust panic (message + source location + thread) to the event log AND the
/// persistent crash log BEFORE it unwinds. A panic that crosses an extern "C" boundary
/// (e.g. libav calling ff::read_cb/seek_cb) aborts the process (SIGABRT) — by then the
/// message is gone, so capturing it here is the only way to see WHAT panicked. Pairs with
/// `src/crashtrace.c` — not `main.c`, which the tracer left in 2026-08-29 — whose re-raise buys SAM
/// a real `WIFSIGNALED` status and **nothing else**: `core_pattern` on this firmware is the bare
/// string `core` and `RLIMIT_CORE` is 0, so no core is written and no crashd report is ever
/// generated. `crashtrace.c` says so itself. Two deliberate SIGSEGVs produced the signal status and
/// an empty `/var/log/reports/librdx/`.
///
/// The line this hook writes is also the crash channel's PANIC input: `telemetry::crashreport`
/// reads the log on the next launch, hashes the message and sends the location only.
pub(crate) fn install_panic_logger() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "?".into());
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "<non-string panic>".into());
        let cur = std::thread::current();
        let thread = cur.name().unwrap_or("?");
        let line = format!("*** RUST PANIC [{thread}] at {loc}: {msg}");
        log(&line);
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&crate::paths::in_runtime_dir(crate::paths::runtime_file::CRASH))
        {
            let _ = writeln!(f, "{line}");
        }
        default(info); // preserve default behaviour (stderr -> butaca-stderr.log)
    }));
}

/// Hide the Magic Remote's on-screen pointer. A webOS-only concept: there is no such cursor to
/// hide on a desktop, and `SDL_webOSCursorVisibility` exists in no SDL but LG's fork.
///
/// One door rather than a branch at each caller, so the platform question is asked once and the
/// callers read the same on LG's extension and on the transparent-cursor path.
///
/// Without LG's extension the pointer is SDL's own cursor, and it is swapped for a transparent one
/// rather than switched off. `SDL_ShowCursor(SDL_DISABLE)` also stops pointer motion reaching the
/// app on webOS 3.x, so no motion could bring it back. With a transparent cursor motion keeps
/// arriving, and [`show_cursor_after_motion`] restores the previous cursor. Every SDL cursor call
/// is resolved at run time, so the binary gains no import that webOS 3.x cannot satisfy.
#[inline]
pub(crate) unsafe fn hide_cursor() {
    #[cfg(not(feature = "hostsim"))]
    {
        hide_through(cursor_door(), &SHOWN_CURSOR);
    }
}

/// Bring the pointer back after [`hide_cursor`] swapped in the transparent cursor. A no-op wherever
/// LG's extension exists: there the compositor shows its own pointer on motion, as it always has.
#[inline]
pub(crate) unsafe fn show_cursor_after_motion() {
    #[cfg(not(feature = "hostsim"))]
    {
        show_through(cursor_door(), &SHOWN_CURSOR);
    }
}

#[cfg(not(feature = "hostsim"))]
unsafe fn hide_through(door: CursorDoor, shown: &std::sync::atomic::AtomicUsize) {
    match door {
        CursorDoor::Lg(f) => {
            f(0);
        }
        CursorDoor::Sdl { set, get, def, blank } => {
            let cur = get() as usize;
            if cur != blank {
                let keep = if cur != 0 { cur } else { def() as usize };
                if keep == 0 {
                    return; // nothing to restore, so leave the pointer alone
                }
                shown.store(keep, std::sync::atomic::Ordering::Relaxed);
            }
            set(blank as *mut std::ffi::c_void);
        }
        CursorDoor::None => {}
    }
}

#[cfg(not(feature = "hostsim"))]
unsafe fn show_through(door: CursorDoor, shown: &std::sync::atomic::AtomicUsize) {
    if let CursorDoor::Sdl { set, .. } = door {
        let shown = shown.load(std::sync::atomic::Ordering::Relaxed);
        if shown != 0 {
            set(shown as *mut std::ffi::c_void);
        }
    }
}

/// Shorten LG's own idle hide to five seconds where its visibility extension is absent. SDL reads
/// this hint during `SDL_Init`, so the call must happen during boot, before video initialisation.
#[cfg(not(feature = "hostsim"))]
unsafe fn webos3_cursor_sleep_hint() {
    if let Some(ms) = cursor_sleep_hint(self_sym("SDL_webOSCursorVisibility").is_some()) {
        SDL_SetHint(c"SDL_WEBOS_CURSOR_SLEEP_TIME".as_ptr(), ms.as_ptr());
        log("cursor: SDL_WEBOS_CURSOR_SLEEP_TIME=5000 (no SDL_webOS* in this SDL)");
    }
}

#[cfg(feature = "hostsim")]
unsafe fn webos3_cursor_sleep_hint() {}

#[cfg(not(feature = "hostsim"))]
fn cursor_sleep_hint(has_lg_extension: bool) -> Option<&'static std::ffi::CStr> {
    (!has_lg_extension).then_some(c"5000")
}

/// A symbol of the running process (the system SDL), resolved at run time; `None` if absent or NULL.
#[cfg(not(feature = "hostsim"))]
fn self_sym(name: &str) -> Option<*mut std::ffi::c_void> {
    crate::dynlib::Handle::self_handle().sym(name).filter(|p| !p.is_null())
}

/// The cursor [`hide_cursor`] replaced with the transparent one, for the motion that restores it.
#[cfg(not(feature = "hostsim"))]
static SHOWN_CURSOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(not(feature = "hostsim"))]
type CursorVisibilityFn = unsafe extern "C" fn(c_int) -> c_int;
#[cfg(not(feature = "hostsim"))]
type SetCursorFn = unsafe extern "C" fn(*mut std::ffi::c_void);
#[cfg(not(feature = "hostsim"))]
type GetCursorFn = unsafe extern "C" fn() -> *mut std::ffi::c_void;
#[cfg(not(feature = "hostsim"))]
type CreateCursorFn =
    unsafe extern "C" fn(*const u8, *const u8, c_int, c_int, c_int, c_int) -> *mut std::ffi::c_void;

/// Which call hides the pointer on this firmware, resolved once: LG's extension when the system SDL
/// has it, else a transparent SDL cursor.
#[cfg(not(feature = "hostsim"))]
#[derive(Clone, Copy)]
enum CursorDoor {
    Lg(CursorVisibilityFn),
    Sdl { set: SetCursorFn, get: GetCursorFn, def: GetCursorFn, blank: usize },
    None,
}

/// Resolved on the first hide, after `SDL_Init`, because `SDL_CreateCursor` needs the video subsystem.
#[cfg(not(feature = "hostsim"))]
fn cursor_door() -> CursorDoor {
    static DOOR: std::sync::OnceLock<CursorDoor> = std::sync::OnceLock::new();
    *DOOR.get_or_init(|| {
        use std::ffi::c_void;
        use std::mem::transmute;
        // SAFETY: each symbol has the signature SDL2's public API (or LG's fork) gives it, and is
        // called on the main thread.
        let door = unsafe {
            if let Some(f) = self_sym("SDL_webOSCursorVisibility") {
                CursorDoor::Lg(transmute::<*mut c_void, CursorVisibilityFn>(f))
            } else if let (Some(set), Some(get), Some(def), Some(create)) = (
                self_sym("SDL_SetCursor"),
                self_sym("SDL_GetCursor"),
                self_sym("SDL_GetDefaultCursor"),
                self_sym("SDL_CreateCursor"),
            ) {
                // 8x1 with every data and mask bit clear: SDL's transparent pixel throughout.
                let bits = [0u8; 1];
                let create = transmute::<*mut c_void, CreateCursorFn>(create);
                let blank = create(bits.as_ptr(), bits.as_ptr(), 8, 1, 0, 0);
                if blank.is_null() {
                    CursorDoor::None
                } else {
                    CursorDoor::Sdl {
                        set: transmute::<*mut c_void, SetCursorFn>(set),
                        get: transmute::<*mut c_void, GetCursorFn>(get),
                        def: transmute::<*mut c_void, GetCursorFn>(def),
                        blank: blank as usize,
                    }
                }
            } else {
                CursorDoor::None
            }
        };
        log(match door {
            CursorDoor::Lg(_) => "cursor: SDL_webOSCursorVisibility",
            CursorDoor::Sdl { .. } => "cursor: transparent SDL cursor (no SDL_webOS* in this SDL)",
            CursorDoor::None => "cursor: no way to hide the pointer",
        });
        door
    })
}

#[cfg(all(test, not(feature = "hostsim")))]
mod cursor_door_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    const BLANK: usize = 0x99;

    thread_local! {
        static CURRENT: Cell<usize> = const { Cell::new(0) };
        static DEFAULT: Cell<usize> = const { Cell::new(0) };
        static SET: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
        static LG: RefCell<Vec<c_int>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn set(c: *mut c_void) {
        SET.with(|s| s.borrow_mut().push(c as usize));
        CURRENT.with(|cur| cur.set(c as usize));
    }

    unsafe extern "C" fn get() -> *mut c_void {
        CURRENT.with(Cell::get) as *mut c_void
    }

    unsafe extern "C" fn def() -> *mut c_void {
        DEFAULT.with(Cell::get) as *mut c_void
    }

    unsafe extern "C" fn lg(visible: c_int) -> c_int {
        LG.with(|l| l.borrow_mut().push(visible));
        0
    }

    fn sdl(current: usize, default: usize) -> CursorDoor {
        CURRENT.with(|c| c.set(current));
        DEFAULT.with(|d| d.set(default));
        SET.with(|s| s.borrow_mut().clear());
        CursorDoor::Sdl { set, get, def, blank: BLANK }
    }

    fn installed() -> Vec<usize> {
        SET.with(|s| s.borrow().clone())
    }

    #[test]
    fn hiding_swaps_in_the_blank_cursor_and_motion_puts_the_previous_one_back() {
        let shown = AtomicUsize::new(0);
        let door = sdl(0x10, 0x20);
        unsafe {
            hide_through(door, &shown);
            assert_eq!(installed(), [BLANK]);
            show_through(door, &shown);
        }
        assert_eq!(installed(), [BLANK, 0x10]);
    }

    #[test]
    fn with_no_current_cursor_the_default_one_is_what_comes_back() {
        let shown = AtomicUsize::new(0);
        let door = sdl(0, 0x20);
        unsafe {
            hide_through(door, &shown);
            show_through(door, &shown);
        }
        assert_eq!(installed(), [BLANK, 0x20]);
    }

    #[test]
    fn hiding_again_while_hidden_keeps_the_cursor_to_restore() {
        let shown = AtomicUsize::new(0);
        let door = sdl(0x10, 0x20);
        unsafe {
            hide_through(door, &shown);
            hide_through(door, &shown);
            show_through(door, &shown);
        }
        assert_eq!(installed(), [BLANK, BLANK, 0x10]);
    }

    #[test]
    fn with_nothing_to_restore_the_cursor_is_left_alone() {
        let shown = AtomicUsize::new(0);
        let door = sdl(0, 0);
        unsafe {
            hide_through(door, &shown);
            show_through(door, &shown);
        }
        assert_eq!(installed(), Vec::<usize>::new());
        assert_eq!(shown.load(Relaxed), 0);
    }

    #[test]
    fn lgs_extension_is_asked_to_hide_and_motion_leaves_it_to_the_compositor() {
        let shown = AtomicUsize::new(0);
        LG.with(|l| l.borrow_mut().clear());
        unsafe {
            hide_through(CursorDoor::Lg(lg), &shown);
            show_through(CursorDoor::Lg(lg), &shown);
        }
        assert_eq!(LG.with(|l| l.borrow().clone()), [0]);
    }

    #[test]
    fn the_idle_hide_hint_is_asked_for_only_where_lgs_extension_is_absent() {
        assert_eq!(cursor_sleep_hint(false), Some(c"5000"));
        assert_eq!(cursor_sleep_hint(true), None);
    }

    #[test]
    fn the_cursor_sleep_hint_is_set_before_sdl_init() {
        let source = include_str!("boot.rs");
        let body = source
            .split_once(concat!("pub(crate) unsafe fn ", "construct("))
            .expect("construct")
            .1;
        let hint = body
            .find(concat!("webos3_cursor_", "sleep_hint()"))
            .expect("construct must set the cursor sleep hint");
        let init = body.find(concat!("SDL_Init(", "SDL_INIT_VIDEO)")).expect("construct's SDL_Init");
        assert!(hint < init, "the cursor sleep hint must come before SDL_Init");
    }
}
/// Advance the once-per-second LOOP-RATE window: bump `iters_ct` and, when a full second has
/// elapsed, recompute `loop_shown`, reset the window, and return `true` so the caller logs the
/// heartbeat with its own route/overlay tag. Shared by the player and home/detail draw paths.
///
/// This counts **loop iterations, not frames**. Since the present gate (`ui::idle`) landed the two
/// are different numbers, and conflating them is the single most reliable way to misread this app:
/// a settled screen runs the loop at the `IDLE_POLL_MS` rate while swapping nothing. The frame
/// count lives beside it in the heartbeat as `fps=`, from `ui::idle::take_presents`.
pub(crate) fn loop_tick(iters_ct: &mut i32, loop_t: &mut u32, loop_shown: &mut i32, now: u32) -> bool {
    *iters_ct += 1;
    if now.wrapping_sub(*loop_t) < 1000 {
        return false;
    }
    *loop_shown = (*iters_ct as f32 * 1000.0 / now.wrapping_sub(*loop_t) as f32 + 0.5) as i32;
    *iters_ct = 0;
    *loop_t = now;
    true
}
/// How many times a finished `butaca-playurl` playback may start itself AGAIN — the
/// `/tmp/butaca-replay` trigger's content, as a number (LG App Self Checklist #46).
///
/// A named function rather than a closure at the one call site, for `note_global_press`'s reason
/// one step removed: the call site is inside the SDL event loop, which no host test can enter, and
/// this half touches no SDL at all. Splitting it puts the parsing under `make check` instead of
/// leaving it gradeable only by a television — which matters more here than it looks, because
/// EVERY value this returns is a plausible one and a misparse is invisible on the panel: 0 reads
/// as "the replay arm is missing from this binary" and 2 reads as a loop.
///
/// `None` (no file) is 0 — the one-shot behaviour every other boot has always had. An EMPTY file
/// is 1, which is the whole idiom of this trigger surface (`touch` it and get the obvious thing).
/// An explicit `0` is honoured, so a script can arm the file and turn it off without deleting it.
/// Anything unparseable is 1 rather than 0: this file is armed by hand, and answering a typo with
/// "silently do nothing" is how a green run comes to mean the opposite of what it says.
pub(crate) fn replay_budget(raw: Option<&str>) -> u32 {
    match raw {
        None => 0,
        Some(s) => match s.trim() {
            "" => 1,
            t => t.parse::<u32>().unwrap_or(1),
        },
    }
}

#[cfg(test)]
mod replay_budget_tests {
    #[test]
    fn absent_is_one_shot_and_empty_is_one_replay() {
        assert_eq!(
            super::replay_budget(None),
            0,
            "no trigger must change nothing"
        );
        assert_eq!(super::replay_budget(Some("")), 1);
        assert_eq!(super::replay_budget(Some("  ")), 1);
    }

    #[test]
    fn a_number_is_honoured_including_a_deliberate_zero() {
        assert_eq!(super::replay_budget(Some("1")), 1);
        assert_eq!(super::replay_budget(Some("3")), 3);
        assert_eq!(super::replay_budget(Some(" 2 ")), 2);
        // An armed-but-off file, so a script can stop replaying without deleting the trigger.
        assert_eq!(super::replay_budget(Some("0")), 0);
    }

    #[test]
    fn a_typo_replays_once_rather_than_silently_doing_nothing() {
        // The file is armed by hand. Answering `-1` or `one` with 0 would make the case fail as
        // "the app never re-entered the player", i.e. as a missing feature rather than a typo.
        for bad in ["one", "-1", "1.5", "999999999999999999999"] {
            assert_eq!(super::replay_budget(Some(bad)), 1, "{bad}");
        }
    }
}

/// Resolve the server half of a direct dev-screen request.
///
/// An absent trigger preserves the historical `butaca-play=<rk>` contract and uses the current
/// server. Once an explicit slot was written, however, failure is terminal: rating keys are local
/// to one server, so falling back could open a different item on another server.
pub(crate) fn resolve_direct_server(
    requested: Option<Result<u16, String>>,
    current: crate::registry::ServerId,
    registered: impl Fn(crate::registry::ServerId) -> bool,
) -> Result<crate::registry::ServerId, String> {
    let Some(slot) = requested else {
        return Ok(current);
    };
    let raw = slot?;
    let sid = crate::registry::ServerId::from_raw(raw);
    registered(sid)
        .then_some(sid)
        .ok_or_else(|| format!("server slot {raw} is not registered"))
}

#[cfg(test)]
mod direct_server_tests {
    //! The direct-screen server rule, beside the function that decides it. It stood in
    //! `app/mod.rs`'s `route_tests` — a module named for a concept D1 deleted — with a doc that
    //! called it a "route-classification rule"; it never was one. Pure, parallel, no global.
    use super::resolve_direct_server;

    #[test]
    fn an_explicit_direct_screen_server_never_falls_back_to_current() {
        let current = crate::registry::ServerId::from_raw(0);
        let secondary = crate::registry::ServerId::from_raw(1);
        assert_eq!(
            resolve_direct_server(None, current, |_| false),
            Ok(current),
            "an absent selector preserves the historical current-server contract"
        );
        assert_eq!(
            resolve_direct_server(Some(Ok(1)), current, |sid| sid == secondary),
            Ok(secondary)
        );
        let missing = resolve_direct_server(Some(Ok(2)), current, |sid| sid == secondary)
            .expect_err("an explicit missing slot must not become current");
        assert!(missing.contains("slot 2"), "{missing}");
        assert_eq!(
            resolve_direct_server(Some(Err("bad selector".into())), current, |_| true),
            Err("bad selector".into())
        );
    }
}

pub(crate) fn direct_trigger_server() -> Result<crate::registry::ServerId, String> {
    resolve_direct_server(
        crate::dev::server_slot(),
        crate::registry::current(),
        // The only live server: the Jellyfin slot, while its client is signed in. The registry
        // half this closure used (`client_for(sid).is_some()`) went with the client slots (#166).
        |sid| sid == crate::jellyfin::SERVER_ID && crate::jellyfin::client().is_some(),
    )
}

// ---- boot, and the loop's own between-frame state ---------------------------------------------
/// Which screen the boot gate landed on: controlled fixture Home, live Jellyfin Home, or sign-in.
pub(crate) enum BootTo {
    Home,
    Login,
}

/// Extract the deep-link item id from a webOS launch-params JSON body (the envelope SAM hands
/// a native app in argv[1]). Measured on device, the envelope nests the launcher's own params
/// under a `parameters` key (`{"event":"launch",...,"parameters":{"jellyfinItemId":"..."}}`),
/// so BOTH the nested and a bare top-level key are accepted — the top-level read costs nothing
/// and keeps unit tests honest about the shape. Malformed JSON, a missing key and a non-string
/// value all answer None: a launcher that cannot read our log must never get a crash for its
/// typo.
pub(crate) fn deeplink_item_id(params: &str) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(params).ok()?;
    // `jellyfinItemId` is this app's own spelling and wins where both are written. `itemId` is
    // what third-party launchers send (the Jellyfin continue-watching add-on for CleanYourTV
    // among them), and refusing it only means those launchers open the app on Home.
    let as_id = |v: &serde_json::Value| {
        ["jellyfinItemId", "itemId"]
            .into_iter()
            .find_map(|key| v.get(key).and_then(|x| x.as_str()))
            // Any app on the television can launch this one with parameters, and the id goes into a
            // request path. One that is not id-shaped is treated as absent: Home, no request.
            .filter(|id| crate::jellyfin::valid_id(id))
            .map(str::to_owned)
    };
    as_id(&value).or_else(|| value.get("parameters").and_then(as_id))
}

#[cfg(test)]
mod deeplink_tests {
    use super::deeplink_item_id;

    /// The launcher is another app: an id that could reshape the request is no id at all.
    #[test]
    fn an_id_that_is_not_id_shaped_is_dropped() {
        for bad in ["", "../Users", "a b", "a?x=1", "x HTTP/1.1\\r\\nHost: h", "a%0d%0a"] {
            for key in ["jellyfinItemId", "itemId"] {
                let params = format!("{{\"parameters\":{{\"{key}\":\"{bad}\"}}}}");
                assert!(serde_json::from_str::<serde_json::Value>(&params).is_ok(), "{params}");
                assert_eq!(deeplink_item_id(&params), None, "{bad:?} through {key}");
            }
        }
    }

    #[test]
    fn parses_a_plain_item_id() {
        assert_eq!(
            deeplink_item_id("{\"jellyfinItemId\":\"a1b2c3\"}").as_deref(),
            Some("a1b2c3")
        );
    }

    /// #586: a third-party launcher spells it `itemId`. Accepted both bare and nested, with this
    /// app's own spelling winning where a launcher writes both.
    #[test]
    fn a_third_party_launcher_may_spell_it_item_id() {
        assert_eq!(
            deeplink_item_id("{\"itemId\":\"a1b2c3\"}").as_deref(),
            Some("a1b2c3")
        );
        assert_eq!(
            deeplink_item_id(
                "{\"event\":\"launch\",\"parameters\":{\"itemId\":\"f7e357\",\"serverId\":\"s1\"}}"
            )
            .as_deref(),
            Some("f7e357")
        );
        assert_eq!(
            deeplink_item_id("{\"itemId\":\"theirs\",\"jellyfinItemId\":\"ours\"}").as_deref(),
            Some("ours"),
            "this app's own spelling wins"
        );
        assert_eq!(deeplink_item_id("{\"itemId\":42}"), None, "a non-string is no id");
    }

    #[test]
    fn extra_keys_are_ignored() {
        assert_eq!(
            deeplink_item_id("{\"foo\":1,\"jellyfinItemId\":\"x9\",\"bar\":true}").as_deref(),
            Some("x9")
        );
    }

    #[test]
    fn sams_envelope_nests_the_id_under_parameters() {
        // The shape argv[1] actually carries on device (measured 2026-10-09): the launcher's
        // params arrive nested under "parameters", beside event/reason/appId/interfaceMethod.
        let envelope = "{\"event\":\"launch\",\"reason\":\"undefined\",\"appId\":\"com.butaca.debug\",\"interfaceVersion\":2,\"parameters\":{\"jellyfinItemId\":\"f7e357\"},\"interfaceMethod\":\"registerApp\"}";
        assert_eq!(deeplink_item_id(envelope).as_deref(), Some("f7e357"));
        // Nested beats nothing; a top-level id still wins when both exist.
        assert_eq!(
            deeplink_item_id("{\"jellyfinItemId\":\"top\",\"parameters\":{\"jellyfinItemId\":\"nested\"}}").as_deref(),
            Some("top")
        );
        // parameters present but carrying no id → None, not a panic.
        assert_eq!(deeplink_item_id("{\"parameters\":{}}"), None);
    }

    #[test]
    fn missing_key_malformed_json_and_non_string_all_answer_none() {
        assert_eq!(deeplink_item_id("{\"other\":1}"), None);
        assert_eq!(deeplink_item_id("not json"), None);
        assert_eq!(deeplink_item_id("{\"jellyfinItemId\":42}"), None);
        assert_eq!(deeplink_item_id(""), None);
    }
}

    // Everything that has to happen when the server `server::client()` answers with CHANGES —
    // whether because a new identity signed in or because the user walked into another source.
    // EVERY store below is keyed to whichever server was current when it was filled, and none
    // of them carries a server in its keys, so leaving one behind means server A's ratingKeys
    // being fetched from server B: the same catalog index opening a different film.
pub(super) fn activate_server_owned(
    bridge: &mut super::bridge::Bridge,
) {
    bridge.browse_run(crate::stores::browse::BrowseCmd::Reset);
    bridge.refresh_browse_directory();
    bridge.search_run(crate::stores::search::SearchCmd::Reset);
    let _ = bridge.hubs_run(crate::stores::hubs::HubsCmd::Reset).changed;
    bridge.person_run(crate::stores::person::PersonCmd::Reset);
    bridge.collection_run(crate::stores::collection::CollectionCmd::Reset);
    // Every Jellyfin server shares one `sid`, so without this the page reopens on the previous
    // server's playlists (and a removal goes to the new server with the old one's ids).
    bridge.playlists_run(crate::stores::playlists::PlaylistsCmd::Close);
    bridge.viewstate_run(crate::stores::viewstate::ViewStateCmd::Reset);
    bridge.metadata_run(crate::stores::metadata::MetadataCmd::Reset);
    let _ = bridge.hubs_run(crate::stores::hubs::HubsCmd::RefetchHubs);
    let _ = bridge.browse_discover_pump();
    log("server: catalog activation queued");
}
/// Everything before the loop: SDL and the window, GL, text, the poster workers, the boot gate
/// (login / token / session / picker), every dev trigger read once, and the `App` literal —
/// `butaca_run`'s former body up to `while app.running`, moved verbatim in phase 1b-ii. An early
/// exit is the process exit code `butaca_run` returns.
///
/// `mt`, THE main-thread token, is minted once by `butaca_run` itself (`crate::task::MainThread::
/// assume()` — that function IS the SDL main thread) and MOVES into `App.adapters.player` here,
/// from where a `&mut PlayerAdapter` is the proof it is still held: the ACB/Starfish seam takes
/// `&MainThread` (which is `!Send`, so `task::spawn` rejects any closure that captured one), and
/// the native session slot takes the adapter itself. See `task::MainThread` and `player::adapter`.
/// Restore the persisted subtitle appearance into `route`'s process globals.
///
/// These three steps are written by Settings and read by the ASS composer
/// (`route::subtitle_style_overrides`). They are the only install preferences whose write path
/// existed with no read path: the file carried them, and a restart drew the factory appearance
/// again (#319). Kept as its own function so the boot wiring is what a test grades.
pub(crate) fn restore_subtitle_appearance(session: &crate::server::session::Session) {
    crate::route::restore_subtitle_scale_step(session.subtitle_scale());
    crate::route::restore_subtitle_position_step(session.subtitle_position());
    crate::route::restore_subtitle_background_step(session.subtitle_background());
}

pub(crate) unsafe fn boot(
    mt: crate::task::MainThread,
    preflight: super::bootstrap::Preflight,
    launch_params: Option<String>,
) -> Result<App, c_int> {
    let initial = match &preflight {
        super::bootstrap::Preflight::Live => None,
        super::bootstrap::Preflight::Record => {
            match super::bootstrap::Initial::capture_home() {
                Ok(initial) => Some(initial),
                Err(reason) => { log(&format!("rec: REFUSED — {reason}")); return Err(1); }
            }
        }
        super::bootstrap::Preflight::Replay { initial, .. } => Some((initial.clone(), None)),
    };
    match initial {
        Some((initial, deferred)) => App::from_init(initial, preflight, mt, deferred, launch_params),
        None => construct(mt, preflight, None, None, launch_params),
    }
}

pub(super) fn apply_deferred_capture(rec: &mut super::recorder::Recplay,
    gate: &crate::ui::landgate::Gate,
    deferred: crate::server::session::DeferredLoad) -> Result<(), &'static str> {
    if let Err(reason) = deferred.apply() {
        rec.abort_startup(gate)?;
        return Err(reason);
    }
    Ok(())
}

pub(crate) unsafe fn construct(
    mt: crate::task::MainThread,
    preflight: super::bootstrap::Preflight, initial: Option<super::bootstrap::Initial>,
    deferred: Option<crate::server::session::DeferredLoad>,
    launch_params: Option<String>,
) -> Result<App, c_int> {
    // The build's own name on one line, before any store is opened: a support report is about ONE
    // packaged binary, and this is the only place that names the artifact beside the commit it came
    // from. `ci/check-package.py` grades the `butaca@` literal in the binary's bytes, so the shape
    // of this line is a contract, not decoration: keep the prefix and the version adjacent.
    log(concat!(
        "boot: butaca@",
        env!("BUTACA_VERSION"),
        " sha=",
        env!("BUTACA_BUILD_SHA")
    ));
    let controlled = preflight.controlled();
    if let Some(initial) = &initial {
        super::bootstrap::stores::init(preflight.replay());
        initial.home.restore(&mt).map_err(|_| 1)?;
        crate::registry::restore_generation_seed(initial.primary_client).map_err(|_| 1)?;
    }
    SDL_SetMainReady();
    // The SAM lifecycle claim (`webos::lifecycle`) is NOT made here any more. It used to run
    // before SDL to win the app-id LS2 name race against SDL's wayland driver (butaca#71), which
    // is what let SAM route `relaunch` deep links to us instead of SDL dropping them. The same
    // pre-SDL claim leaves SDL's driver hung in `SDL_CreateWindow`/`SDL_GL_CreateContext` on
    // firmware 03.53.45 (webOS 6.5.3, issue #400), so the claim now runs after the GL bring-up -
    // see the call beside `surface::probe`. Boot has to win over the relaunch deep link.
    // DEAD END, measured 2026-07-31 — do not re-try this. The obvious answer to "a parked TV
    // should blank itself" is to stop inhibiting the platform screensaver here (and re-allow it
    // per route, since webOS BACKGROUNDS the app to run one and `0x103` suspends the
    // buffer-feed, so it could never be on during playback). It does not work, for a reason
    // upstream of this app: the TV's SDL 2.0.4 fork carries the
    // `SDL_VIDEO_ALLOW_SCREENSAVER` hint STRING but implements no wayland idle-inhibit
    // (`strings libSDL2-2.0.so.0` finds no `idle_inhibit`/`suspend_screensaver` symbol), so
    // this call and `SDL_EnableScreenSaver` are both no-ops. Soaked 34 min on Home with the
    // TV's own `screenSaverEnabled: on`: no screensaver, no `LIFECYCLE: background`, CPU flat,
    // our UI still at full brightness on the panel. webOS does not blank a foreground native
    // app, and nothing reachable from SDL changes that. The line stays because it costs
    // nothing and states the intent; it is not what keeps the screensaver away.
    SDL_SetHint(c"SDL_VIDEO_ALLOW_SCREENSAVER".as_ptr(), c"0".as_ptr());
    webos3_cursor_sleep_hint();
    if SDL_Init(SDL_INIT_VIDEO) != 0 {
        log("SDL_Init failed");
        return Err(1);
    }
    {
        let d = SDL_GetCurrentVideoDriver();
        if !d.is_null() {
            log(&format!(
                "video driver: {}",
                std::ffi::CStr::from_ptr(d).to_string_lossy()
            ));
        }
    }
    // The television has a real GLES2 driver (a shim over libmali). A desktop has none at all —
    // it ships desktop GL only, capped at 4.1 core — so asking for ES here fails context
    // creation outright. 4.1 core is the closest thing that exists, and it is a superset for
    // everything this renderer does: a real VBO (never client arrays) and RGBA/UNSIGNED_BYTE
    // textures, both core-profile-legal. The shader sources are adapted at compile time by
    // `gfx::glsl_preamble`, which reads the driver's GLSL version rather than assuming.
    if cfg!(feature = "hostsim") {
        SDL_GL_SetAttribute(A_CTX_PROFILE_MASK, CTX_PROFILE_CORE);
        SDL_GL_SetAttribute(A_CTX_MAJOR, 4);
        SDL_GL_SetAttribute(A_CTX_MINOR, 1);
    } else {
        SDL_GL_SetAttribute(A_CTX_PROFILE_MASK, CTX_PROFILE_ES);
        SDL_GL_SetAttribute(A_CTX_MAJOR, 2);
        SDL_GL_SetAttribute(A_CTX_MINOR, 0);
    }
    // full 32-bit RGBA so the video plane shows through
    SDL_GL_SetAttribute(A_RED, 8);
    SDL_GL_SetAttribute(A_GREEN, 8);
    SDL_GL_SetAttribute(A_BLUE, 8);
    SDL_GL_SetAttribute(A_ALPHA, 8);
    SDL_GL_SetAttribute(A_BUFFER_SIZE, 32);
    // ...and NO depth or stencil, which SDL would otherwise give us anyway: its defaults are
    // 16 bits of depth and 0 of stencil, and asking for neither had simply never been written
    // down. **This renderer has no use for either.** There is no `GL_DEPTH_TEST`, no
    // `glDepthFunc`, no `glDepthMask` and no `glClear(GL_DEPTH_BUFFER_BIT)` anywhere in the
    // crate — every screen is painter's-algorithm 2-D, drawn back to front — and the one
    // scissor user (`gfx::clip_set`) is a scissor, not a stencil.
    //
    // On a TILER this is not merely 4 MB of address space. Midgard allocates the depth buffer
    // per tile alongside colour and, unless the driver proves it dead, RESOLVES it to memory at
    // end-of-frame: 1920x1080x2 bytes written per presented frame for a buffer nothing ever
    // reads. `system.rs` logs what the config actually came back with — a request is not a
    // grant, and the only honest confirmation is `FB bits: … depth=0`.
    SDL_GL_SetAttribute(A_DEPTH, 0);
    SDL_GL_SetAttribute(A_STENCIL, 0);
    // The television is placed at 0,0 at exactly canvas size and takes the panel. A desktop
    // window is centred (`SDL_WINDOWPOS_CENTERED`) at whatever fits — see `desktop_window_size`.
    #[cfg(feature = "hostsim")]
    let (wx, wy, ww_req, wh_req) = {
        let (w, h) = desktop_window_size();
        (0x2FFF_0000u32 as c_int, 0x2FFF_0000u32 as c_int, w, h)
    };
    #[cfg(not(feature = "hostsim"))]
    let (wx, wy, ww_req, wh_req) = (0, 0, SCR_W, SCR_H);
    // The title is furniture a television never draws (no window manager, no decoration) and
    // the first thing a desktop shows, so the two builds spell it differently: the device keeps
    // the process-shaped name every log, `pidof` recipe and skill already uses.
    #[cfg(feature = "hostsim")]
    let title = c"Jellymiau";
    #[cfg(not(feature = "hostsim"))]
    let title = c"butaca";
    log(&format!("boot: creating window {ww_req}x{wh_req} flags=0x{SDL_WINDOW_FLAGS:x}"));
    let win = SDL_CreateWindow(title.as_ptr(), wx, wy, ww_req, wh_req, SDL_WINDOW_FLAGS);
    if win.is_null() {
        log("CreateWindow failed");
        return Err(1);
    }
    log("boot: window created");
    let ctx = SDL_GL_CreateContext(win);
    if ctx.is_null() {
        log("GL ctx failed");
        return Err(1);
    }
    log("boot: GL context created");
    crate::surface::probe(win);
    // The SAM lifecycle claim, run only AFTER SDL has taken the app id. Before SDL it wins the
    // name race and SAM routes `relaunch` deep links to us, but it also hangs SDL's wayland driver
    // on firmware 03.53.45 (issue #400). Deferred, it fails cleanly with -1028 (SDL owns the name),
    // logs it, and the app boots; the initial-launch deep link from argv[1] is unaffected.
    // Relaunch-while-running deep links are lost until there is a conflict-free way to subscribe
    // to registerApp.
    crate::webos::lifecycle::start();
    // The platform's own saver would blank the panel under a UI that is still painting, so it is
    // turned off for as long as this app is up. Best effort: a firmware that refuses the setting
    // changes nothing else (issue #413).
    crate::webos::suppress_platform_screensaver();
    // vsync on → the frame rate locks to the panel refresh. `/tmp/butaca-novsync` uncaps it so
    // `fps=` reports the true GPU render rate. WSLg's X11/GLX swap accepts interval 1 without
    // blocking, so the software budget in `run` follows the same switch.
    let vsync_enabled = controlled || !crate::dev::scenarios::novsync_armed();
    SDL_GL_SetSwapInterval(if vsync_enabled { 1 } else { 0 });
    #[cfg(all(feature = "hostsim", target_os = "linux"))]
    let wslg_frame_pacing = vsync_enabled
        && std::env::var_os("WSL_DISTRO_NAME").is_some()
        && std::env::var("SDL_VIDEODRIVER").as_deref() == Ok("x11");
    {
        let r = glGetString(GL_RENDERER);
        let v = glGetString(GL_VERSION);
        let renderer = (!r.is_null()).then(|| std::ffi::CStr::from_ptr(r).to_string_lossy());
        if let (Some(renderer), false) = (&renderer, v.is_null()) {
            log(&format!("GL: {} / {}", renderer, std::ffi::CStr::from_ptr(v).to_string_lossy()));
        }
        // A CPU rasterizer's frame time is not a main-thread hang (`task::runtime_check`).
        #[cfg(feature = "threadcheck")]
        crate::task::runtime_check::note_renderer(renderer.as_deref());
    }
    // The system on-screen keyboard, PROBED — see `crate::textinput`'s module doc. Both facts
    // on this line are preconditions that fail in complete silence, and nothing in this tree
    // had ever read either of them:
    //   support= `SDL_HasScreenKeyboardSupport` — does this firmware's SDL have a panel at all.
    //   focus=   `SDL_WINDOW_INPUT_FOCUS` — `SDL_StartTextInput` shows the panel only
    //            `if (SDL_GetKeyboardFocus())`. Clear, and it enables text events, returns
    //            void, and no panel appears.
    //   active=  whether text events are already on. It is 1 on a desktop and 0 here, because
    //            SDL only auto-starts text input on platforms with NO screen keyboard — which
    //            is precisely why `textinput` tracks its own started flag instead of this one.
    // A `focus=0` HERE is not yet a verdict: the flag arrives with the wayland keyboard
    // `enter`, which needs the event loop below. `textinput::start` logs it again at the
    // moment the field asks for the panel, which is the reading that decides anything.
    // What EGL this set has — extension string, swap behaviour, buffer age. One boot-time
    // read, logged and used for nothing: `docs/egl-partial-update-and-damage.md` is what it
    // was for. Deliberately NOT a new link dependency; see `egl.rs`'s module doc for why
    // `-lEGL` would kill the process at exec() on the very firmwares this app runs on.
    // No platform carve-out: the probe asks EGL nothing unless an EGL context is current on this
    // thread (`egl::current_with`), which is what makes it safe on a GLX-backed Linux simulator.
    crate::egl::probe();
    crate::textinput::bind(win);
    // …and the same handshake for the ROOT press: `webos::go_home`'s fallback leg minimizes
    // this window, and the window is created here, a long way from where BACK is decided.
    crate::webos::bind_window(win);
    let wflags = SDL_GetWindowFlags(win);
    log(&format!(
        "keyboard: support={} active={} focus={} winflags=0x{wflags:x}",
        SDL_HasScreenKeyboardSupport(),
        SDL_IsTextInputActive(),
        i32::from(wflags & SDL_WINDOW_INPUT_FOCUS != 0)
    ));

    crate::system::sys_grab_wayland(win);
    // EXPERIMENT (`/tmp/butaca-opaque`), no-op without the trigger: build the full-surface
    // wl_region once, so `opaque_route` below can declare the UI plane opaque on every screen
    // that has nothing behind it. See `system.rs`'s section on it.
    crate::system::opaque_region_init();
    crate::gfx::init_gl();
    crate::text::init_text();
    crate::gfx::init_image();
    crate::gfx::init_blur();
    // One-time libcurl bind + init (main thread) before any threaded HTTPS call. A false here
    // means this device has no libcurl we can bind, so HTTPS Jellyfin sign-in will not work - the
    // app still runs, and `net::global_init` has already said so in the event log.
    let _ = crate::net::global_init();

    // NO token is compiled into this binary. Controlled recordings inject their own fixture
    // identity. Live onboarding reads only the Jellyfin configuration. The Jellyfin controlled
    // world carries NO vendor dev token: its boot arm installs the client from the Initial's own
    // identity. The C shim's host/port pair names nothing this function reads anymore, and the
    // dev world that configured an address from it is gone (#166).

    // UI infra + poster workers always come up — the owned login/profiles screens use them too.
    //
    // **No `ui::login::init()` / `ui::profiles::init()` here any more (phase 6 retirement).**
    // Both calls used to allocate the legacy `Scene` statics `ui::login`/`ui::profiles` drew
    // from; `screens::jf_login::JfLoginScreen` is owned
    // `Screen`s constructed fresh by `AppMounter::mount` on each entry (`app/bridge.rs`) and
    // read no module global at all, so nothing left in the boot path calls into either legacy
    // module's `scene()` and the `.expect("…::init not called")` guard those calls carried is no
    // longer reachable. BOTH legacy modules are deleted outright: `ui/login.rs`'s one surviving
    // reader (`screens::login::LoginScreen::resync`'s `delete_leftovers` count) moved to `auth`,
    // and `ui/profiles.rs`'s last reader was a single `const` — `screens::onboard.rs`'s
    // `CRUMB_PROFILES`, the breadcrumb over the Favourites editor — which now reads
    // `screens::profiles::TITLE`, the owned screen's own title. Worth remembering when the next
    // family is retired: what kept 1,250 dead lines in the tree was not a hard dependency but one
    // string constant nobody had moved, and it was invisible because the file still compiled.
    if !preflight.controlled() {
        super::adapters::poster::init();
        crate::capture::init(); // dev live UI capture stream
    }

    // Any dev trigger under /tmp marks the boot as automated (the harness token override,
    // autoplay/detail captures, playback-path knobs): those runs need a deterministic Home,
    // so the boot who's-watching picker is skipped. Pure diagnostics (the logs, the profiler,
    // the anim overlay) don't count as automation.
    // The scan itself, and the DIAG exemption list that decides what does NOT count as
    // automation, live in `dev::any_trigger_present` — together with the `butaca-anim.log`
    // bug that list was rewritten for. It is the one dev-trigger surface that names no file,
    // so it is also the one a release build had to be taught about explicitly.
    let automated_boot = || controlled || crate::dev::any_trigger_present();

    // Boot gate. Order matters:
    //  1. /tmp/butaca-login forces the Jellyfin sign-in screen on demand.
    //  2. Controlled recordings activate their injected fixture identity.
    //  3. A stored Jellyfin configuration authenticates and goes Home.
    //  4. Nothing else goes to Jellyfin sign-in. Live boot never loads a legacy session, and the
    //     dev-token world (ActivateDevBootstrap) is gone with the DevServer authority.
    // The destination itself is [`BootTo`], at module scope with the rest of the vocabulary.
    //
    // A live boot reads the session file with minting enabled, not a default `Session`. The
    // default carries an empty `client_id`, and an empty `client_id` is what makes every
    // preference write refuse itself: the file was therefore never created on a real install,
    // and every preference a viewer picked came back factory on the next launch (#358). `load`
    // mints the id, seeds the product defaults and commits the first file.
    let session = match &initial {
        Some(initial) => initial.session.persisted.clone(),
        None => crate::server::session::load(),
    };
    crate::log(&format!("session: boot id_len={} scale={}", session.client_id.len(), session.subtitle_scale()));
    #[cfg(not(test))]
    crate::i18n::initialize(controlled);
    let forced_login = !controlled && crate::dev::scenarios::login_forced();
    let session_init = match &initial {
        Some(initial) => initial.session.clone(),
        None => crate::auth::SessionInit::captured(session.clone()),
    };
    let mut bridge = if controlled {
        super::bridge::Bridge::controlled_home(crate::diag::heartbeat::now_us,
            initial.as_ref().expect("controlled initialization"), &mt, preflight.replay())
    } else {
        super::bridge::Bridge::new(crate::diag::heartbeat::now_us, session_init, &mt)
    };
    // Construct the one dispatcher before bootstrap commands; move this same queue into App.
    let mut pages = crate::ui::dispatch::Dispatcher::with_transition(Box::new(
        crate::ui::containers::transition::PageDip::new(),
    ));
    // Install-wide playback preference, restored before any route can resolve a stream.
    // A legacy file with no value resolves to Original; a new file can choose Auto only
    // through route's explicit readiness gate (session::load records that decision once).
    crate::route::restore_quality(
        if controlled { session.playback_quality() }
        else { crate::dev::playback_quality_override().unwrap_or_else(|| session.playback_quality()) },
    );
    crate::route::restore_direct_play_mode(session.direct_play_mode());
    crate::route::restore_lip_sync_offset_ms(session.lip_sync_offset_ms());
    crate::route::restore_up_next_policy(session.up_next_policy());
    crate::route::restore_up_next_window_s(session.up_next_window_s());
    crate::route::restore_still_watching(session.still_watching());
    crate::route::restore_marker_policy(session.marker_policy());
    crate::route::restore_text_scale(session.text_scale());
    crate::route::restore_card_labels(session.card_labels());
    crate::route::restore_backdrop_blur(session.backdrop_blur());
    crate::route::restore_show_clock(session.show_clock());
    crate::route::restore_collections(session.collections());
    crate::route::restore_series_tracks(session.series_tracks.as_slice());
    crate::route::restore_library_view_modes(session.library_view_modes.as_slice());
    restore_subtitle_appearance(&session);
    // The install's look rides the same file and the same moment: a preference, restored once.
    crate::ui::theme::set_accent_index(session.accent_index);
    crate::ui::theme::set_theme_index(session.theme_index);
    // The subtitle tone rides the same file and the same moment: a preference, restored once.
    crate::player::restore_subtitle_tone(session.subtitle_tone());
    crate::player::restore_audio_enhancements(session.audio_enhancements());
    // dev: /tmp/butaca-audioenh=off|boost|loudness — force the PERSISTED enhancement
    // preference right after it was restored from whatever the install actually has saved, so a
    // harness case's starting preference never depends on what an earlier run's pick left behind.
    // Unlike every other boot override on this page, this one calls the real persisting setter —
    // see `dev::scenarios::arm_audio_enhancements`'s own doc for why.
    if !controlled { crate::dev::scenarios::arm_audio_enhancements(); }
    // The Jellyfin controlled world's client identity, lifted once: the boot arm below installs
    // it unprobed (`JfClient::synthetic`), so recording and replay construct the exact world the
    // typed Initial names — no config file, no network round-trip, no /tmp trigger. `None`
    // without the feature: that build cannot construct the world at all.
    let jf_world = initial.as_ref().and_then(|initial| match &initial.session.authority {
        crate::auth::owner::BootstrapAuthority::DevJf { origin, token, user_id, user_name } =>
            Some((origin.clone(), token.clone(), user_id.clone(), user_name.clone())),
        _ => None,
    });
    #[cfg(any())]
    let jf_world: Option<(String, String, String, String)> = None;
    // Lifted beside `jf_world` for the same reason: the closure borrows,
    // and `initial` itself moves into the `App`.
    let jf_device = initial.as_ref().map(|i| i.session.persisted.client_id.clone());
    let activate_session = |bridge: &mut super::bridge::Bridge,
        pages: &mut crate::ui::dispatch::Dispatcher<super::bridge::AppHost>,
        rec: &mut super::recorder::Recplay| {
        if forced_login {
        #[cfg(feature = "devtriggers")]
        log("boot: /tmp/butaca-login - starting Jellyfin sign-in");
        BootTo::Login
    } else if let Some((origin, token, user_id, user_name)) = &jf_world {
        // The controlled Jellyfin world: install the fixture client and fill Home through the
        // SAME store commands every controlled arm issues (the recorded admissions and
        // results are what replay answers them with). No session-owner activation runs —
        // `activate_dev` refuses this authority, there is no registry primary to bind, and the
        // recorded-result decoders bind this flavor's clients through the install itself.
        let Some(origin) = crate::origin::Origin::parse(origin) else {
            log("bootstrap: REFUSED — invalid controlled Jellyfin origin");
            return BootTo::Login;
        };
        // The device id is minted from the fixture identity, never the host: two boots of one
        // recording describe themselves to the mock identically.
        let client = crate::jellyfin::JfClient::synthetic(origin,
            jf_device.clone().unwrap_or_default(),
            token.clone(), user_id.clone(), user_name.clone());
        crate::jellyfin::install(client);
        log("boot: controlled jellyfin world — client installed, to Home");
        use crate::stores::{StoreCmd, StoreWork};
        use crate::ui::machine::{Fx, MachineId};
        use crate::screens::registry::AppFx;
        for cmd in [
            StoreCmd::Browse(crate::stores::browse::BrowseCmd::Reset),
            StoreCmd::Hubs(crate::stores::hubs::HubsCmd::Reset),
            StoreCmd::Hubs(crate::stores::hubs::HubsCmd::RefetchHubs),
        ] { pages.emit(MachineId::Nav, Fx::App(AppFx::Store(cmd.store(), cmd))); }
        pages.emit(MachineId::Nav, Fx::App(AppFx::StoreWork(StoreWork::BrowseDiscovery)));
        pages.frame_with(bridge, crate::ui::machine::Tick::default(), Vec::new(), Vec::new(),
            rec, false);
        BootTo::Home
    } else if crate::jellyfin::boot::try_boot() {
        // The live Jellyfin boot: a config file named a server, the server accepted the
        // credentials, and the client is installed.
        // The store resets mirror `activate_server`: the boot gate must never carry the
        // previous user's cached grid, shelves, searches or queued view-state writes, and
        // the refetch is what fills Home now that the client is installed.
        use crate::stores::{StoreCmd, StoreWork};
        use crate::ui::machine::{Fx, MachineId};
        use crate::screens::registry::AppFx;
        for cmd in [
            StoreCmd::Browse(crate::stores::browse::BrowseCmd::Reset),
            StoreCmd::Search(crate::stores::search::SearchCmd::Reset),
            StoreCmd::Person(crate::stores::person::PersonCmd::Reset),
            StoreCmd::ViewState(crate::stores::viewstate::ViewStateCmd::Reset),
            StoreCmd::Hubs(crate::stores::hubs::HubsCmd::Reset),
            StoreCmd::Hubs(crate::stores::hubs::HubsCmd::RefetchHubs),
        ] { pages.emit(MachineId::Nav, Fx::App(AppFx::Store(cmd.store(), cmd))); }
        pages.emit(MachineId::Nav, Fx::App(AppFx::StoreWork(StoreWork::BrowseDiscovery)));
        pages.frame_with(bridge, crate::ui::machine::Tick::default(), Vec::new(), Vec::new(),
            rec, false);
        log("boot: jellyfin config — signed in, to Home");
        BootTo::Home
    } else {
        log("boot: no Jellyfin session - starting sign-in");
        crate::jellyfin::boot::resume_stored();
        BootTo::Login
    }
    };
    // Controlled Home constructs its App before executing the same bootstrap command path.
    let boot_to = if controlled { BootTo::Home } else {
        activate_session(&mut bridge, &mut pages, &mut super::recorder::Recplay::Off)
    };
    if !controlled {
        crate::player::acb_init(&mt);
        crate::ff::boot(); // Live playback resource boot; controlled Home cannot invoke ABI probes.
    }
    // dev: the animation-diagnostic overlay is OFF by default; /tmp/butaca-anim enables it (its
    // trace goes to /tmp/butaca-anim.log, a separate stream from the main event log)
    if !controlled { crate::dev::scenarios::arm_anim(); }
    // dev: /tmp/butaca-stillclock=<ms> holds every free-running animation clock (spinners)
    // still, so a screenshot of a waiting screen settles on one deterministic frame.
    if !controlled { crate::dev::scenarios::arm_stillclock(); }
    // dev: profile is asynchronous EXT_disjoint_timer_query timing; hwcnt is the serialized
    // direct Mali counter-attribution run. Their content names ONE phase (empty = frame.ui).
    // Combining them would perturb the timer result, so fail closed when both are present.
    // dev: /tmp/butaca-glassload is the backdrop-glass LOAD DIAL — a sweep of glass-surface
    // count, size and refresh cadence that cycles its own steps inside one launch, so legs are
    // interleaved by construction. /tmp/butaca-navblur is the blurred-route-transition
    // prototype. Both live in `ui::glassload`; both are absent from a release build.
    // The plan is built HERE rather than in the `App` literal below so the dial is armed at the
    // point in boot it always was: `configure` logs what it will run, and that line's position in
    // the event log is what a sweep is read against.
    let mut glass = crate::ui::frame::glass::GlassPlan::new();
    if !controlled {
        crate::dev::scenarios::arm_glassload(&mut glass);
        crate::dev::scenarios::arm_navblur(&mut glass);
    }
    // dev: the two OVERDRAW surfaces (`ui::overdraw`, docs/backdrop-blur-profiling.md Part 5).
    // `butaca-overdraw` arms the CPU-side per-draw-class ledger — how much screen-visible
    // quad area this app submits, per primitive family, per frame. It is not billed for the
    // wayland compositor's work and is not `glFinish`-serialised, which is what the GPU's
    // global FRAG_QUADS_RAST cannot say. `butaca-drawmask=<classes>` REFUSES every draw of
    // the named classes, so a whole-frame `frame.ui` A/B against the unmasked control prices
    // that class as the frame sees it; `all` draws nothing and is therefore the compositor
    // floor. A masked leg is a broken picture on purpose.
    if !controlled {
        crate::dev::scenarios::arm_overdraw();
        crate::dev::scenarios::arm_drawmask();
    }
    // dev: /tmp/butaca-heroground — draw the hero's photograph and BOTH of its scrim fields
    // in one pass instead of the art plus four blended gradient quads over it. Absent, the
    // shipped four-quad path draws, which is what makes this an A/B on one binary.
    if !controlled { crate::dev::scenarios::arm_heroground(); }
    // dev: /tmp/butaca-nobudget — the frame budget's A/B CONTROL leg (spec §8.1). Read here
    // with the other boot triggers; applied to the one `Budget` below, once the tree exists.
    let nobudget = !controlled && crate::dev::scenarios::nobudget_armed();
    if !controlled { crate::dev::scenarios::arm_profile_hwcnt(); }
    // dev: /tmp/butaca-cpuprof — the render thread's OWN time per phase, every phase at
    // once, no glFinish. The one mode that can see a frame the frame-drop detector reports as
    // all `draw=` and no `swap=`; the two GPU modes above are blind to it by construction.
    if !controlled { crate::dev::scenarios::arm_cpuprof(); }
    // dev: /tmp/butaca-noidle turns the whole-frame present gate (ui::idle) OFF, so a still
    // screen goes back to repainting at panel rate. It is a DIAG trigger (see the list above)
    // precisely so an A/B costs one file and does not also change which screen you boot to —
    // and so that if a frame ever looks wrong on the panel, ruling this feature out is one
    // `rm` rather than a redeploy.
    if !controlled {
        crate::ui::testpat::boot();
        crate::player::seed_dev_track_names();
    }
    if let Some(initial) = &initial {
        crate::ui::idle::set_enabled(!crate::dev::listed(&initial.triggers, "noidle"));
    } else { crate::dev::scenarios::arm_noidle(); }
    // dev: /tmp/butaca-detailosc (read once at boot, like the other triggers) makes the detail scroll
    // perpetually swing hero<->bottom so the FPS heartbeat samples the transition, not the ends.
    let detail_osc = !controlled && crate::dev::scenarios::detailosc_armed();
    // dev: /tmp/butaca-homeosc — perpetually sweep the home grid focus DOWN to the bottom then
    // UP to the top (~3s each way, one row per 350ms), so a headless run reproduces the top↔bottom
    // vertical-scroll judder for the frame-drop detector / retui profiler.
    let home_osc = !controlled && crate::dev::scenarios::homeosc_armed();
    let home_osc_last = 0u32;
    // dev: the two Home transition scenes the old home-hero/home-grid pair could not see.
    // `heroosc` continuously pages the real carousel; `homefoldosc` alternates the real
    // hero↔first-shelf snap. Their intervals overlap the spring lifetime so the FPS heartbeat
    // samples motion rather than the efficient idle gaps at either end.
    let hero_osc = !controlled && crate::dev::scenarios::heroosc_armed();
    let hero_osc_last = 0u32;
    let home_fold_osc = !controlled && crate::dev::scenarios::homefoldosc_armed();
    let home_fold_osc_last = 0u32;
    let home_fold_down = true;
    // dev: /tmp/butaca-libosc — the Library twin of homeosc: sweep the browse grid focus
    // down↔up perpetually for the library_scroll FPS scene.
    let lib_osc = !controlled && crate::dev::scenarios::libosc_armed();
    let lib_osc_last = 0u32;
    // dev: /tmp/butaca-libswitch — exercise EVERY Library switch on a timer (tab switch,
    // sort menu open/move/close, unwatched on/off, filter open/close) for the library_switch
    // FPS scene, so the re-query + popover paths are perf-gated, not just the scroll.
    let lib_switch = !controlled && crate::dev::scenarios::libswitch_armed();
    let lib_switch_last = 0u32;
    let lib_switch_step = 0u32;
    // dev: /tmp/butaca-searchosc — the Search twin of homeosc/libosc: sweep the result
    // shelves' focus down↔up perpetually for the `fps:search-type` scene. It does NOT reach the
    // screen on its own — pair it with `/tmp/butaca-search=<query>`, and with a query the
    // library actually matches, or there are no shelves to sweep and the scene grades nothing.
    let search_osc = !controlled && crate::dev::scenarios::searchosc_armed();
    let search_osc_last = 0u32;
    // dev: /tmp/butaca-settings=<root|home|privacy|legal> opens the Settings modal (and,
    // optionally, one of its real child panels) once Home is available. `settingsosc` turns
    // that settled modal into a continuous render-throughput scene: it alternates the focused
    // row and explicitly keeps the present gate awake. Without the latter an efficient,
    // completely healthy modal intentionally reports ~0 fps after its springs settle, which
    // cannot grade the screen's fill cost. The paired settings-idle scene omits the oscillator
    // and guards the inverse contract.
    let settings_boot = if controlled {
        initial.as_ref().and_then(|initial| initial.settings.clone())
    } else {
        crate::dev::scenarios::settings_boot_value()
    };
    let settingspicker_boot = if controlled {
        None
    } else {
        crate::dev::scenarios::settingspicker_boot_value()
    };
    let settings_osc = !controlled && crate::dev::scenarios::settingsosc_armed();
    let settings_osc_last = 0u32;
    let settings_osc_down = true;
    // dev: /tmp/butaca-modalosc — with `butaca-settings=root`, OPEN and DISMISS the
    // Settings modal every 1500 ms through the same `open`/`on_back` the chip and BACK use, so
    // `fps:modal-ramp` grades the appear/disappear RAMP (host snapshot, scrim, ground) under
    // `worst_ceiling_ms` rather than a settled modal. It reverses on a clock because the ramp
    // itself has no end the app reports.
    let modal_osc = !controlled && crate::dev::scenarios::modalosc_armed();
    let modal_osc_last = 0u32;
    // The profile menu freezes its host and uses one cached backdrop. Drive the menu's own
    // TableView for a strict FPS scene; reusing `homeosc` would now correctly move nothing and
    // would grade the idle keepalive rather than the popover.
    let account_osc = !controlled && crate::dev::scenarios::acctosc_armed();
    let account_osc_last = 0u32;
    let account_osc_down = true;
    let onboard_osc = !controlled && crate::dev::scenarios::onboardosc_armed();
    let onboard_osc_last = 0u32;
    let onboard_osc_right = true;
    // dev: /tmp/butaca-navosc — bounce the ROUTE on a timer, so the page cross-fade
    // (`ui::nav`) is FPS-gated like every other motion in the app. These are the only scenes
    // that change route, and therefore the only ones that sample a whole-screen cascade alpha
    // over both screens' full draw. 1400 ms matches `libswitch`: long enough that the ~225 ms
    // transition is measured against a settled screen on either side.
    //
    // EMPTY file = Home↔the first library section (the `home-library-nav` scene, whose two
    // pages share the top tab bar). A `<ratingKey>` = Home↔that item's DETAIL page instead
    // (`home-detail-nav`) — the arm phase 2 added, and a genuinely different cost: no shared
    // chrome, a hero backdrop and an ambient wash on the far side, and a real teardown at the
    // floor. Both bounce through the SAME `nav_open`/`nav_back` the interactive presses use, so
    // the scene measures the transition rather than an imitation of it.
    let nav_osc_rk = if controlled { None } else { crate::dev::scenarios::navosc_value() };
    let nav_osc = nav_osc_rk.is_some();
    let nav_osc_rk = nav_osc_rk.unwrap_or_default();
    let nav_osc_last = 0u32;

    // dev: /tmp/butaca-pushbench[=<n>[,<ratingKey>]] — the counted, deterministic stress
    // benchmark twin of `navosc` (spec: `docs/agent-reference.md`'s fps-scene section). Its
    // Detail leg reuses `navosc`'s own ratingKey when the bench's own trigger carries none, so
    // `butaca-navosc=<rk>` alone is enough to point both oscillators at the same item.
    let push_bench = (!controlled)
        .then(crate::dev::scenarios::pushbench_value)
        .flatten()
        .map(|(n, rk)| {
            let rk = if rk.is_empty() { nav_osc_rk.clone() } else { rk };
            crate::dev::scenarios::bench::PushBench::new(n, rk)
        });
    // dev: /tmp/butaca-modalbench[=<n>[,<ratingKey>]] — the modal-ramp twin of the above, same
    // n,rk shape. Its item-menu leg reuses `navosc`'s ratingKey ONLY when the bench's own trigger
    // carries none, exactly like the push leg above — see `modalbench_value`'s doc for why a
    // scene that wants the item menu but not navosc's own competing bounce sets its own rk here
    // instead. See `ModalBench::new`'s doc for the two modal Styles it deliberately leaves out of
    // the rotation.
    let modal_bench = (!controlled)
        .then(crate::dev::scenarios::modalbench_value)
        .flatten()
        .map(|(n, rk)| {
            let rk = if rk.is_empty() { nav_osc_rk.clone() } else { rk };
            crate::dev::scenarios::bench::ModalBench::new(n, rk)
        });
    // dev: /tmp/butaca-deepbench[=<depth>[,<ratingKey>]] — the DEEP-stack twin of the two
    // above: pushes `depth` pages with no pop in between (rotating Detail/Person — never Library,
    // see `bench::DeepBench::targets`'s doc), then pops all the way back to the root one page at a
    // time. Same empty-ratingKey resolution against `navosc`'s own value as the two legs above.
    let deep_bench = (!controlled)
        .then(crate::dev::scenarios::deepbench_value)
        .flatten()
        .map(|(depth, rk)| {
            let rk = if rk.is_empty() { nav_osc_rk.clone() } else { rk };
            crate::dev::scenarios::bench::DeepBench::new(depth, rk)
        });

    // dev: /tmp/butaca-framedrop — the FRAME-DROP DETECTOR. When present, each frame is timed with
    // the high-res perf counter (pump / draw / swap, NO glFinish so it doesn't perturb the pipeline),
    // and any frame whose total exceeds a threshold (ms; file content overrides the 22ms default) is
    // logged with its phase breakdown + GL texture-upload count — so a scroll judder shows *what* stalled
    // (high `pump`+`up` ⇒ synchronous poster uploads; high `swap` with low pump/draw ⇒ GPU fill).
    let framedrop = if controlled { None } else { crate::dev::scenarios::framedrop_value() };
    let framedrop_on = framedrop.is_some();
    let framedrop_thresh: f64 = framedrop
        .and_then(|s| s.parse().ok())
        .filter(|v: &f64| *v > 0.0)
        .unwrap_or(22.0);
    let instr = crate::diag::heartbeat::Instruments::new(framedrop_on, framedrop_thresh);
    if framedrop_on {
        crate::diag::spans::arm();
    }

    let last_input = initial.as_ref().map_or_else(clock::now, |initial| initial.clock_start);
    let t0 = last_input;
    let loop_t = t0;
    let iters_ct = 0i32;
    let loop_shown = 0i32;
    // (media ns, SDL ticks) at the previous heartbeat, for `play=` below. `None` while
    // nothing is presenting, so the first beat of a playback reports no rate rather than a
    // fabricated one.
    let play_prev: Option<(i64, u32)> = None;
    let running = true;

    // All that is left of `HeldKey` on the loop's side (phase 10) — see `App::down_sym`.
    let down_sym = 0u32;
    // Item 13: rate-limits a hardware auto-repeat forwarded into the Settings family, which is
    // owned by the dispatcher since phase 5b — so the gate is applied at the loop's hand-over,
    // to the DIRECTIONS only. See `run`'s auto-repeat arm for why the OK edges go through
    // ungated, and `on_auto_repeat`'s doc for the one thing left on the legacy side (the
    // deferred press's liveness beat, and nothing else since phase 12).
    let modal_repeat = RepeatGate::IDLE;
    let marker_tried = false; // dev: the /tmp/butaca-marker jump has been resolved
    let player = crate::player::machine::Player::new();
    // The token stops being an argument here and becomes a field. `PlayerAdapter::new` CONSUMES
    // it, so the adapter is the only thing in the process that holds one, and a `&mut` to it is
    // what every native-session call now asks for. See `player::adapter`.
    let adapters = super::Adapters {
        player: crate::player::adapter::PlayerAdapter::new(mt),
        play_on: crate::jellyfin::play_on::PlayOnAdapter::default(),
    };
    let repause_at = 0i64;
    // ui::press click state: a grid-card OK is deferred (press-in on down, activate on the
    // spring-back after key-up) so `ok_armed` marks "a press is in flight, commit it from the
    // per-frame loop when press::take_commit fires". Only ever set on Home's grid.
    let ok_armed = false;
    // Which route name was last REPORTED as an event. Not `route` itself: several `Route`
    // values share one name (every `Route::Player` is "player"), and an overlay
    // opening is not a screen change.
    let last_route_reported: &'static str = "";
    let press_tried = false; // dev: /tmp/butaca-press fires one simulated grid-card press
    let press_release_at = 0u32; // …and the tick at which that simulated press releases
    let itemmenu_tried = false; // dev: /tmp/butaca-itemmenu opens the card context menu once
    let acct_tried = false; // dev: /tmp/butaca-acct opens the profile menu once
    let ptr = Pointer::IDLE;

    // Initial route from the boot gate: Jellyfin sign-in when we have no usable credentials,
    // else Home.
    //
    // …and Home is intercepted by the first-run question when this profile has never been
    // asked it and the roster holds more than one source (`screens::onboard`). It belongs HERE as
    // well as on the login path, because an account with a single source never meets the
    // picker at all: the two paths into Home are the picker's `take_ready` and this gate, and
    // a question asked on only one of them is a question half the accounts never see.
    // `install_server` above has already registered the stored roster, so "more than one source"
    // has a real answer by this line. An AUTOMATED boot is exempt for the reason the picker is
    // — a harness run must land on a deterministic Home.
    //
    // dev: `/tmp/butaca-firstrun` forces it — a screen that is by definition asked once is
    // otherwise unreachable the moment you have answered it, and the two-source roster it
    // needs comes from `/tmp/butaca-servers`, which marks the boot automated. Both halves
    // are why looking at this screen headlessly requires a trigger of its own.
    bridge.refresh_browse_directory();
    let ask_first_run = || !controlled && (crate::dev::scenarios::firstrun_armed()
        || (!automated_boot()
            && crate::stores::browse::onboard::asks(bridge.browse_directory())));
    let route = match boot_to {
        // **Both Home arms ask, and the shared call is the point.** This is the one boot that
        // has no earlier hook — an install already signed in, either never asked or asked
        // against an older policy — and the sign-in's question has to come before every
        // per-profile step, the Home-sources wizard included. Asking only in the second arm
        // (which is what shipped for an hour) meant a stored session that still owed the
        // sources answer walked Onboard → Home and was never asked at all.
        BootTo::Home => {
            if ask_first_run() {
                log("boot: asking which sources feed Home");
                // No `enter()`: the first-run editor is an OWNED screen, and naming the route is
                // the whole of mounting it — `bridge`'s mounter builds `OnboardScreen::first_run`
                // when the tree follows this route on the loop's first NAV COMMIT.
                AppArg::Onboard
            } else {
                AppArg::Home
            }
        }
        BootTo::Login => AppArg::Login,
    };
    // (dev: /tmp/butaca-acct used to open the profile menu HERE, beside a
    // `route = Route::Account { over: BarHost::Home }`. The menu is a `ModalStack` surface since
    // phase 10 and the container does not exist yet at this point in the boot, so the trigger is
    // an ordinary per-frame arm — `dev::scenarios::acct_arm`, beside `itemmenu_arm`.)
    // Home is the product landing after the credential gates; its Hero / Continue Watching
    // rows own resume. Never override this route from an old last-page bookmark. The cleanup is
    // intentionally unconditional so automated and ordinary upgrades retire the same state.
    crate::coldstart::retire();
    // Launch-param deep link: seed only when the boot gate landed on Home ITSELF - a Login
    // or Onboard landing owns the screen, and a detail page pushed over it would
    // strand BACK. Dropping the id in those cases is the issue's "fall back to Home, no error
    // loop" contract. Parsed here (not in the frame arm) so malformed params cost one
    // serde_json call at boot, never a per-frame one.
    let deeplink_rk = if matches!(route, AppArg::Home) {
        launch_params.as_deref().and_then(deeplink_item_id)
    } else {
        None
    };
    #[cfg(any())]
    let deeplink_rk: Option<String> = {
        // A build without deep links still accepts the param: acknowledging it keeps the signature
        // honest without a second signature behind cfg.
        let _ = &launch_params;
        None
    };
    // (`play_from`, the BACK trail and `nav_pending` were three run-loop locals here — the page
    // the live session returns to, the pages behind the one on screen, and the route change a fade
    // is carrying. All three are the container's since restructure phase 12: `PlayerScreen::origin`
    // is an `EntryId`, the `NavStack` IS the history, and a pending op lives on it under a
    // `PageDip`.)

    let auto_tried = false;
    // dev: `/tmp/butaca-replay[=N]` — how many times a finished `butaca-playurl`
    // playback may be started AGAIN (LG App Self Checklist #46, "replay after completion").
    //
    // A COUNTER re-arming `auto_tried`, rather than the latch being lifted: `auto_tried` also
    // guards the `autoplay`+`playidx` arm below, which does a `request_play_movie` +
    // `load_detail_now`, so an unconditionally re-armable latch would re-fetch a catalog item
    // on every player exit and loop a real playback forever. Bounded and opt-in instead — an
    // absent file is 0, which leaves every existing boot byte-identical, and every pipeline
    // case but the one that asks for a replay is untouched.
    //
    // Why the app needs this at all: the synthetic tier boots with NO stored session, so after a
    // stream ends there is no detail page, no Play control and no key path back into the
    // player. Everything else was already in place — `teardown` clears the URL and `ended` on a
    // real stop, and `engine::start_bufferfeed` re-reads `dev::playurl()` whenever
    // `route::url()` is empty — so a replay is a second trip through the entry below.
    let replay_left: u32 = if controlled { 0 } else { replay_budget(crate::dev::scenarios::replay_trigger_value().as_deref()) };
    let grid_tried = false;
    let settings_tried = settings_boot.is_none();
    let settingspicker_tried = settingspicker_boot.is_none();
    let settingspicker_step = 0u8;
    let settingspicker_last_ms = 0u32;
    let seek_tried = false;
    // /tmp/butaca-autoseek seek script (see the parse site): pending steps, the tick of
    // the last fired step, the gap between steps, and the last REQUESTED target (the base
    // for "+10"/"-10" tap-relative steps, like taps on the HUD's frozen scrub playhead).
    let seek_script: Vec<String> = Vec::new();
    let seek_script_at = 0u32;
    let seek_gap_ms = 300u32;
    let seek_script_last = 0i64;
    // /tmp/butaca-qualityswitch: the rungs still to switch to, the tick of the last one
    // fired, and the gap between them. Same shape as the seek script above, for the same
    // reason — a person changing quality mid-playback does it more than once.
    let quality_script: Vec<crate::server::session::PlaybackQuality> = Vec::new();
    let quality_script_at = 0u32;
    let quality_gap_ms = 0u32;
    let quality_tried = false;
    let quality_playing_since: Option<u32> = None;
    let detail_tried = false;
    let collection_tried = false;
    let playlists_tried = false;
    let play_tried = false;
    let menu_tried = false;
    let menupick_tried = false;
    let menupick_target = None;
    let pause_tried = false;
    // `/tmp/butaca-autopause`: an authored Pause edge, plus the optional Resume edge which
    // owns the same script. External effects retry until the synchronized player state machine
    // accepts them; a busy native transition cannot silently consume the test operation.
    let pause_script: Option<(u32, Option<u32>, Option<u32>)> = None;
    let pause_resume_at: Option<u32> = None;
    let prev = 0u32;
    // Home data refresh, armed on every player exit (Stop/BACK/EOS): the hubs are refetched a
    // beat later so the final timeline PUT lands first — Continue Watching then shows the new
    // resume point / next episode instead of the state from boot.
    let refresh_hubs_at = 0u32;

    let ev = [0u8; 128];
    // dev/testing remote: drain any tokens written to /tmp/butaca-remote and push
    // them as synthetic key events BEFORE the poll loop, so they're consumed this frame
    // by the ONE real key handler (see crate::remote / tools/stream-screen.py).
    let remote = crate::remote::Remote::open();
    // A LAB package may opt into the outbound long-poll command channel. Start only now: curl
    // has been initialised and, unlike the earlier boot/discovery work, the SDL loop below is
    // ready to dispatch a delivered command within one frame. Compile-time no-op otherwise.
    if !controlled { crate::lab::start_control(); }
    let mut app = App {
        last_input,
        loop_t,
        iters_ct,
        loop_shown,
        play_prev,
        running,
        window_activity: crate::system::WindowActivity::new(),
        down_sym,
        modal_repeat,
        diagnostics: crate::app::diagnostics::Diagnostics::default(),
        player,
        adapters,
        repause_at,
        ok_armed,
        last_route_reported,
        ptr,
        menu_play_await: None,
        prev,
        refresh_hubs_at,
        ev,
        remote,
        win,
        #[cfg(all(feature = "hostsim", target_os = "linux"))]
        wslg_frame_pacing,
        t0,
        instr,
        measure_fault_logged: false,
        input: crate::ui::input::Input::new(),
        rec: super::recorder::Recplay::Off,
        boot_initial: initial,
        present: crate::ui::present::Present::new(),
        glass,
        // **The application's page stack runs the route DIP** (§6.2). It ran `Immediate` until
        // phase 12 while `ui::nav` held a second fader and the loop applied its own route change
        // at THAT floor; `PageDip` is the same schedule in the container that owns the op.
        pages,
        inputs: Vec::new(),
        bridge,
        // The launch-param deep link, seeded above; consumed once by the frame arm.
        deeplink_rk,
        // Every dev-trigger arm's own state (spec: `dev/scenarios.rs`'s module doc).
        scenarios: crate::dev::scenarios::Scenarios {
            #[cfg(feature = "devtriggers")]
            poster_gate: Default::default(),
            home_osc_last,
            hero_osc_last,
            home_fold_osc_last,
            home_fold_down,
            lib_osc_last,
            lib_switch_last,
            lib_switch_step,
            search_osc_last,
            settings_osc_last,
            settings_osc_down,
            modal_osc_last,
            account_osc_last,
            account_osc_down,
            onboard_osc_last,
            onboard_osc_right,
            nav_osc_last,
            push_bench,
            modal_bench,
            deep_bench,
            marker_tried,
            press_tried,
            press_release_at,
            itemmenu_tried,
            acct_tried,
            acct_rest: None,
            shots: Default::default(),
            auto_tried,
            replay_left,
            grid_tried,
            settings_tried,
            settingspicker_tried,
            settingspicker_step,
            settingspicker_last_ms,
            seek_tried,
            seek_script,
            seek_script_at,
            seek_gap_ms,
            seek_script_last,
            quality_script,
            quality_script_at,
            quality_gap_ms,
            quality_tried,
            quality_playing_since,
            detail_tried,
            collection_tried,
            playlists_tried,
            content_boot: None,
            play_tried,
            play_await: None,
            menu_tried,
            menupick_tried,
            menupick_target,
            subtiming: Default::default(),
            pause_tried,
            pause_script,
            pause_resume_at,
            dev: crate::dev::scenarios::DevFlags {
                detail_osc,
                home_osc,
                hero_osc,
                home_fold_osc,
                lib_osc,
                lib_switch,
                search_osc,
                settings_boot,
                settingspicker_boot,
                settings_osc,
                modal_osc,
                account_osc,
                onboard_osc,
                nav_osc,
                nav_osc_rk,
                nobudget,
            },
        },
    };
    // dev: /tmp/butaca-nobudget — put the ONE frame budget (the tree's, spec §2.2) into its
    // pre-phase-11 shape for the A/B's control leg. The tree exists now, which is why this is
    // here rather than beside the trigger read.
    //
    // The log line is gated on its own: the flag reaches here through a struct field, and the
    // optimizer does not always prove that field `false` in a release build, so the literal
    // shipped (`ci/check-package.py` failed on it). See `dev.rs`'s module doc.
    if app.scenarios.dev.nobudget {
        app.pages.budget = crate::ui::frame::Budget::pre_phase_11();
        #[cfg(feature = "devtriggers")]
        crate::log("budget: pre-phase-11 admission (quota only) by /tmp/butaca-nobudget");
    }
    if controlled {
        let initial = app.snapshot_init().expect("controlled constructor retains initial inputs");
        initial.validate().map_err(|reason| { log(&format!("rec: REFUSED — {reason}")); 1 })?;
        let replay = preflight.replay();
        app.rec = super::recorder::Recplay::controlled(preflight, &initial)
            .map_err(|reason| { log(&format!("rec: REFUSED — {reason}")); 1 })?;
        app.rec.arm_landgate(app.bridge.landgate());
        log("bootstrap: captured pre-effect initial state");
        if let Some(deferred) = deferred {
            apply_deferred_capture(&mut app.rec, app.bridge.landgate(), deferred)
                .map_err(|reason| { log(&format!("rec: REFUSED — {reason}")); 1 })?;
            log("bootstrap: captured session persistence applied");
        }
        if !replay { super::adapters::poster::init(); }
        app.rec.tick(initial.clock_start, 0.0);
        app.rec.prepare_resources(&mut app.bridge);
        if !matches!(activate_session(&mut app.bridge, &mut app.pages, &mut app.rec), BootTo::Home) {
            log("bootstrap: controlled Home activation refused");
            return Err(1);
        }
        let tree = app.pages.state_hash();
        app.rec.resource_requests(app.bridge.take_resource_requests());
        if let Some(reason) = app.rec.failure().or_else(|| app.bridge.controlled_failure()) {
            log(&format!("bootstrap: REFUSED — {reason}"));
            return Err(1);
        }
        super::run::recorder_end_frame(&mut app.rec, &app.bridge, &app.input.press,
            "home", "", "bootstrap", tree);
        if let Some(ms) = app.rec.clock_start() {
            super::clock::set_replay(ms);
            app.t0 = ms;
            app.loop_t = ms;
            app.last_input = ms;
        }
    }
    // **ROOT THE TREE AT THE BOOT PAGE.** The `route` chosen above used to be a field of `App`
    // that `bridge::sync_page` mirrored onto the container on the loop's first frame; there is no
    // mirror, so the boot says what it wants once, here, the moment the tree exists. A `Root` on
    // an empty stack mints the first entry, which is what makes this a hard CUT — there is no
    // outgoing screen to dip.
    if controlled {
        app.pages.emit(crate::ui::machine::MachineId::Nav,
            crate::ui::machine::Fx::Nav(crate::ui::machine::NavOp::Root(route)));
    } else {
        super::bridge::nav_root(&mut app.pages, route);
    }
    if controlled { log(&format!("bootstrap: root-request tree={:016x}", app.pages.state_hash())); }
    Ok(app)
}

#[cfg(test)]
#[path = "boot_preference_tests.rs"]
mod preference_tests;
