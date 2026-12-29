//! Styled subtitles, rendered by our pinned libass on one worker. The SDL thread
//! only replaces a bounded request slot and reads an immutable RGBA publication;
//! it never parses fonts/events, rasterizes, or waits for the native renderer.
use std::ffi::CString;
use std::os::raw::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_SCRIPT_BYTES: usize = 8 * 1024 * 1024;
const MAX_EVENT_BYTES: usize = 256 * 1024;
const MAX_EVENTS: usize = 20_000;
const MAX_FONT_BYTES: usize = 32 * 1024 * 1024;
const MAX_FONTS: usize = 128;
const MAX_PIXELS: usize = 3840 * 2160;
const MAX_REGIONS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Event {
    pub start_ms: i64,
    pub duration_ms: i64,
    /// The complete Matroska ASS packet, including ReadOrder and Layer.
    pub payload: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Font {
    pub name: String,
    pub data: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub(crate) enum Content {
    Embedded {
        header: Arc<[u8]>,
        events: Arc<[Event]>,
        fonts: Arc<[Font]>,
    },
    Script {
        bytes: Arc<[u8]>,
        fonts: Arc<[Font]>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Source {
    /// Identity of one timeline, independent of packet revision. Embedded seeks
    /// replace it; cached sidecar scripts also use clear()'s cancellation epoch.
    /// Zero is reserved for Off.
    pub id: u64,
    /// Packet append changes this revision without hiding the current frame.
    pub revision: u64,
    pub content: Content,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// Straight (not premultiplied) RGBA, composited in libass image-list order.
    pub rgba: Arc<[u8]>,
}

/// **Why a styled subtitle cannot be shown**, as a closed set. The player draws [`Fault::message`]
/// in the UI language; the log names the variant, so it reads the same on every television.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    StartFailed,
    InvalidFile,
    InvalidTrack,
    InvalidEvents,
    TrackTooLarge,
    TooManyFonts,
    InvalidFonts,
    RenderFailed,
    Unavailable,
    FontsUnavailable,
    InitFailed,
    FontTooLarge,
    Unreadable,
    FontName,
    TrackFonts,
    TooManyEvents,
    InvalidRegions,
    InvalidPixels,
    OverlappingRegions,
}

impl Fault {
    pub(crate) fn message(self) -> &'static str {
        use crate::i18n::msg;
        match self {
            Fault::StartFailed => msg::widgets_ass_start_failed(),
            Fault::InvalidFile => msg::widgets_ass_invalid_file(),
            Fault::InvalidTrack => msg::widgets_ass_invalid_track(),
            Fault::InvalidEvents => msg::widgets_ass_invalid_events(),
            Fault::TrackTooLarge => msg::widgets_ass_track_too_large(),
            Fault::TooManyFonts => msg::widgets_ass_too_many_fonts(),
            Fault::InvalidFonts => msg::widgets_ass_invalid_fonts(),
            Fault::RenderFailed => msg::widgets_ass_render_failed(),
            Fault::Unavailable => msg::widgets_ass_unavailable(),
            Fault::FontsUnavailable => msg::widgets_ass_fonts_unavailable(),
            Fault::InitFailed => msg::widgets_ass_init_failed(),
            Fault::FontTooLarge => msg::widgets_ass_font_too_large(),
            Fault::Unreadable => msg::widgets_ass_unreadable(),
            Fault::FontName => msg::widgets_ass_font_name(),
            Fault::TrackFonts => msg::widgets_ass_track_fonts(),
            Fault::TooManyEvents => msg::widgets_ass_too_many_events(),
            Fault::InvalidRegions => msg::widgets_ass_invalid_regions(),
            Fault::InvalidPixels => msg::widgets_ass_invalid_pixels(),
            Fault::OverlappingRegions => msg::widgets_ass_overlapping_regions(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Frame {
    pub source_id: u64,
    /// Changes only when pixels/placement, canvas or the error state changes.
    pub serial: u64,
    pub width: i32,
    pub height: i32,
    /// Disjoint regions; an empty list clears output between dialogue events.
    pub rects: Vec<Rect>,
    pub error: Option<Fault>,
}

pub(crate) fn next_source_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    epoch: u64,
    source_id: u64,
    revision: u64,
    now_ms: i64,
    width: i32,
    height: i32,
    storage_width: i32,
    storage_height: i32,
}

struct Request {
    key: Key,
    source: Arc<Source>,
}

#[derive(Default)]
struct Mailbox {
    pending: Option<Request>,
    requested: Option<Key>,
    published: Option<(u64, Arc<Frame>)>,
}

pub(crate) struct Runtime {
    source_id: AtomicU64,
    epoch: AtomicU64,
    started: OnceLock<bool>,
    worker: OnceLock<std::thread::Thread>,
    mailbox: Mutex<Mailbox>,
}

impl Runtime {
    pub(crate) const fn new() -> Self {
        Self {
            source_id: AtomicU64::new(0),
            epoch: AtomicU64::new(1),
            started: OnceLock::new(),
            worker: OnceLock::new(),
            mailbox: Mutex::new(Mailbox {
                pending: None,
                requested: None,
                published: None,
            }),
        }
    }

    fn wake(&self) {
        // Unlike a condition-variable notification, this permit survives the
        // gap between checking the mailbox and parking. Before registration,
        // the worker has not checked the startup mailbox yet.
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }
}

#[inline]
fn runtime() -> &'static Runtime {
    &super::SHARED.ass_renderer
}

/// MAIN THREAD: replace the latest request and return only this selection's last
/// completed frame. Contention drops this tick's request rather than waiting.
pub(crate) fn request(
    source: Arc<Source>,
    now_ms: i64,
    width: i32,
    height: i32,
    storage_width: i32,
    storage_height: i32,
) -> Option<Arc<Frame>> {
    if source.id == 0 {
        clear();
        return None;
    }
    if runtime().source_id.load(Ordering::Acquire) != source.id {
        runtime().epoch.fetch_add(1, Ordering::AcqRel);
        runtime().source_id.store(source.id, Ordering::Release);
    }
    let key = Key {
        epoch: runtime().epoch.load(Ordering::Acquire),
        source_id: source.id,
        revision: source.revision,
        now_ms,
        width,
        height,
        storage_width: if storage_width > 0 {
            storage_width
        } else {
            width
        },
        storage_height: if storage_height > 0 {
            storage_height
        } else {
            height
        },
    };
    let started = *runtime()
        .started
        .get_or_init(|| crate::task::spawn("styled subtitles", worker).is_some());
    if !started {
        let mut mailbox = runtime().mailbox.try_lock().ok()?;
        if let Some((epoch, frame)) = &mailbox.published {
            if *epoch == key.epoch && frame.width == width && frame.height == height {
                return Some(frame.clone());
            }
        }
        let frame = error_frame(key, Fault::StartFailed);
        mailbox.published = Some((key.epoch, frame.clone()));
        return Some(frame);
    }
    let mut mailbox = runtime().mailbox.try_lock().ok()?;
    if mailbox.requested != Some(key) {
        mailbox.pending = Some(Request { key, source });
        mailbox.requested = Some(key);
        runtime().wake();
    }
    mailbox.published.as_ref().and_then(|(epoch, frame)| {
        (*epoch == key.epoch
            && frame.source_id == key.source_id
            && frame.width == width
            && frame.height == height)
            .then(|| frame.clone())
    })
}

/// MAIN THREAD: cancellation is immediate even while libass is rendering.
pub(crate) fn clear() {
    clear_runtime(runtime());
}

fn clear_runtime(runtime: &Runtime) {
    if runtime.source_id.swap(0, Ordering::AcqRel) == 0 {
        return;
    }
    runtime.epoch.fetch_add(1, Ordering::AcqRel);
    // Cleanup belongs to the worker. In particular, cancellation must neither
    // wait for its mailbox lock nor free a large frame/source on the SDL thread.
    runtime.wake();
}

/// Move retired resources out so native destruction takes place after the
/// caller releases the mailbox lock.
fn retire_off(
    runtime: &Runtime,
    mailbox: &mut Mailbox,
    engine: &mut Engine,
) -> Option<(Mailbox, Engine)> {
    if runtime.source_id.load(Ordering::Acquire) != 0
        || (engine.is_empty()
            && mailbox.pending.is_none()
            && mailbox.requested.is_none()
            && mailbox.published.is_none())
    {
        return None;
    }
    Some((std::mem::take(mailbox), std::mem::take(engine)))
}

fn next_serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn error_frame(key: Key, message: Fault) -> Arc<Frame> {
    Arc::new(Frame {
        source_id: key.source_id,
        serial: next_serial(),
        width: key.width,
        height: key.height,
        rects: Vec::new(),
        error: Some(message),
    })
}

fn worker() {
    runtime()
        .worker
        .set(std::thread::current())
        .expect("one styled subtitle worker");
    let mut engine = Engine::default();
    loop {
        let request = {
            let mut mailbox = runtime().mailbox.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(retired) = retire_off(runtime(), &mut mailbox, &mut engine) {
                    // Native destruction can be slow too: release the mailbox first.
                    drop(mailbox);
                    drop(retired);
                    mailbox = runtime().mailbox.lock().unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                if let Some(request) = mailbox.pending.take() {
                    break request;
                }
                drop(mailbox);
                // A queue/cancel between the check above and this park leaves a
                // permit, so it cannot strand native resources until another key.
                // A truly idle worker needs no periodic wakeup.
                std::thread::park();
                mailbox = runtime().mailbox.lock().unwrap_or_else(|e| e.into_inner());
            }
        };
        if runtime().epoch.load(Ordering::Acquire) != request.key.epoch {
            continue;
        }
        let frame = engine.render(&request);
        if runtime().epoch.load(Ordering::Acquire) != request.key.epoch {
            continue;
        }
        let changed = {
            let mut mailbox = runtime().mailbox.lock().unwrap_or_else(|e| e.into_inner());
            if runtime().epoch.load(Ordering::Acquire) != request.key.epoch {
                continue;
            }
            let changed = mailbox.published.as_ref().is_none_or(|(epoch, old)| {
                *epoch != request.key.epoch || old.serial != frame.serial
            });
            mailbox.published = Some((request.key.epoch, frame));
            changed
        };
        if changed {
            crate::ui::present::wake_from_worker();
        }
    }
}

fn validate(source: &Source) -> Result<(), Fault> {
    match &source.content {
        Content::Script { bytes, .. } => {
            if bytes.is_empty() || bytes.len() > MAX_SCRIPT_BYTES || bytes.contains(&0) {
                return Err(Fault::InvalidFile);
            }
        }
        Content::Embedded {
            header,
            events,
            fonts,
        } => {
            if header.is_empty()
                || header.len() > MAX_SCRIPT_BYTES
                || header.contains(&0)
                || events.len() > MAX_EVENTS
                || fonts.len() > MAX_FONTS
            {
                return Err(Fault::InvalidTrack);
            }
            let mut bytes = header.len();
            for event in events.iter() {
                if event.payload.is_empty()
                    || event.payload.len() > MAX_EVENT_BYTES
                    || event.payload.contains(&0)
                    || event.duration_ms <= 0
                    || event.start_ms.checked_add(event.duration_ms).is_none()
                {
                    return Err(Fault::InvalidEvents);
                }
                bytes += event.payload.len();
                if bytes > MAX_SCRIPT_BYTES {
                    return Err(Fault::TrackTooLarge);
                }
            }
        }
    }
    let (Content::Embedded { fonts, .. } | Content::Script { fonts, .. }) = &source.content;
    if fonts.len() > MAX_FONTS {
        return Err(Fault::TooManyFonts);
    }
    let mut bytes = 0;
    for font in fonts.iter() {
        if font.name.is_empty()
            || font.name.len() > 1024
            || font.name.contains('\0')
            || font.data.is_empty()
            || font.data.len() > MAX_FONT_BYTES
        {
            return Err(Fault::InvalidFonts);
        }
        bytes += font.data.len();
        if bytes > MAX_FONT_BYTES {
            return Err(Fault::TooManyFonts);
        }
    }
    Ok(())
}

/// Pruning expired events and appending preserves libass's parsed events, font
/// caches and ReadOrder set, including a long event spanning many short ones.
fn append_from(old: &Source, new: &Source) -> Option<usize> {
    if old.id != new.id {
        return None;
    }
    match (&old.content, &new.content) {
        (
            Content::Embedded {
                header: oh,
                events: oe,
                fonts: of,
            },
            Content::Embedded {
                header: nh,
                events: ne,
                fonts: nf,
            },
        ) if oh == nh && of == nf => {
            if ne.starts_with(oe) {
                return Some(oe.len());
            }
            let deadline = prune_deadline(ne);
            let retained: Vec<_> = oe
                .iter()
                .filter(|e| e.start_ms.saturating_add(e.duration_ms) >= deadline)
                .collect();
            (retained.len() <= ne.len()
                && retained.iter().zip(ne.iter()).all(|(old, new)| *old == new))
            .then_some(retained.len())
        }
        _ => None,
    }
}

fn prune_deadline(events: &[Event]) -> i64 {
    events
        .iter()
        .map(|e| e.start_ms.saturating_add(e.duration_ms))
        .min()
        .unwrap_or(i64::MAX)
}

fn same_embedded_resources(old: &Source, new: &Source) -> bool {
    matches!((&old.content, &new.content), (
        Content::Embedded { header: oh, fonts: of, .. },
        Content::Embedded { header: nh, fonts: nf, .. }
    ) if old.id == new.id && oh == nh && of == nf)
}

#[derive(Default)]
struct Engine {
    source: Option<Arc<Source>>,
    native: Option<Native>,
    frame: Option<Arc<Frame>>,
    error: Option<Fault>,
    /// The fallback face the live `native` context was opened with. `None` is the
    /// CJK default. Sticky per track: once a script appears it is kept, so pruning
    /// an old cue of that script cannot flip the face back and reopen every window.
    face: Option<ScriptFace>,
}

impl Engine {
    fn is_empty(&self) -> bool {
        self.source.is_none()
            && self.native.is_none()
            && self.frame.is_none()
            && self.error.is_none()
    }

    fn render(&mut self, request: &Request) -> Arc<Frame> {
        let key = request.key;
        let source_changed = self.source.as_ref().is_none_or(|old| {
            old.id != request.source.id || old.revision != request.source.revision
        });
        if source_changed {
            self.error = validate(&request.source).err();
            if self.error.is_none() {
                // The fallback face is sticky per track. It is chosen from the events
                // seen so far: an embedded track whose first window carries only Latin
                // (a translator credit, an "Episode 1" card) opens on the CJK default,
                // and the first window that introduces a script upgrades the face. It
                // never downgrades, so pruning an old Arabic cue cannot reopen on CJK.
                let want = fallback_face(&request.source);
                let upgrade = self.native.is_some() && self.face.is_none() && want.is_some();
                let append = if upgrade {
                    None
                } else {
                    self.source
                        .as_ref()
                        .and_then(|old| append_from(old, &request.source))
                };
                let result = if let (Some(from), Some(native)) = (append, self.native.as_mut()) {
                    let Content::Embedded { events, .. } = &request.source.content else {
                        unreachable!()
                    };
                    unsafe { butaca_ass_prune_before(native.0, prune_deadline(events)) };
                    native.append(&request.source, from)
                } else if !upgrade
                    && self
                        .source
                        .as_ref()
                        .is_some_and(|old| same_embedded_resources(old, &request.source))
                    && self.native.is_some()
                {
                    // An out-of-order or size-capped window may not be expressible
                    // as expiry + append. Reset events only, retaining parsed fonts.
                    let native = self.native.as_mut().unwrap();
                    unsafe { butaca_ass_flush_events(native.0) };
                    native.append(&request.source, 0)
                } else {
                    self.native = None;
                    self.face = want;
                    Native::open(&request.source, want).map(|native| self.native = Some(native))
                };
                self.error = result.err();
            }
            self.source = Some(request.source.clone());
            if let Some(error) = self.error {
                self.native = None;
                self.face = None;
                crate::log(&format!("subtitle: ASS refused: {error:?}"));
            }
        }
        if let Some(error) = self.error {
            if let Some(old) = &self.frame {
                if old.source_id == key.source_id
                    && old.width == key.width
                    && old.height == key.height
                    && old.error == Some(error)
                {
                    return old.clone();
                }
            }
            let frame = error_frame(key, error);
            self.frame = Some(frame.clone());
            return frame;
        }
        let previous = self
            .frame
            .as_ref()
            .filter(|frame| {
                frame.source_id == key.source_id
                    && frame.width == key.width
                    && frame.height == key.height
            })
            .map_or(&[][..], |frame| frame.rects.as_slice());
        let result = self
            .native
            .as_mut()
            .expect("loaded ASS source")
            .render(key, previous);
        let frame = match result {
            Ok(None) => {
                if let Some(frame) = &self.frame {
                    return frame.clone();
                }
                error_frame(key, Fault::RenderFailed)
            }
            Ok(Some(rects)) => {
                if let Some(old) = &self.frame {
                    if old.source_id == key.source_id
                        && old.width == key.width
                        && old.height == key.height
                        && old.error.is_none()
                        && old.rects == rects
                    {
                        return old.clone();
                    }
                }
                Arc::new(Frame {
                    source_id: key.source_id,
                    serial: next_serial(),
                    width: key.width,
                    height: key.height,
                    rects,
                    error: None,
                })
            }
            Err(error) => {
                self.error = Some(error);
                crate::log(&format!("subtitle: ASS render failed: {error:?}"));
                error_frame(key, error)
            }
        };
        self.frame = Some(frame.clone());
        frame
    }
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Bitmap {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    bytes: usize,
    rgba: *const u8,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct NativeFrame {
    count: usize,
    regions: *const Bitmap,
}

crate::dynlib! {
    native_ass: ["libass-butaca-host.so.0", "libass-butaca.so.0"] {
        fn butaca_ass_abi_version() -> u32;
        fn butaca_ass_create(default_font: *const c_char) -> *mut c_void;
        fn butaca_ass_destroy(ctx: *mut c_void);
        fn butaca_ass_set_style(ctx: *mut c_void, overrides: *const c_char, len: usize) -> i32;
        fn butaca_ass_add_font(ctx: *mut c_void, name: *const c_char, data: *const u8, len: usize) -> i32;
        fn butaca_ass_load(ctx: *mut c_void, data: *const u8, len: usize, script: i32) -> i32;
        fn butaca_ass_chunk(ctx: *mut c_void, data: *const u8, len: usize, start_ms: i64, duration_ms: i64) -> i32;
        fn butaca_ass_prune_before(ctx: *mut c_void, deadline_ms: i64);
        fn butaca_ass_flush_events(ctx: *mut c_void);
        fn butaca_ass_render(ctx: *mut c_void, now_ms: i64, width: i32, height: i32, storage_width: i32, storage_height: i32, frame: *mut NativeFrame) -> i32;
    }
}

struct Native(*mut c_void);

fn asset_dir() -> &'static std::path::Path {
    // Host unit tests execute in target/debug/deps; their bundled native fixture
    // and fonts live in pkg. This override cannot enter the television binary.
    #[cfg(test)]
    {
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../pkg"))
    }
    #[cfg(not(test))]
    {
        crate::paths::app_dir()
    }
}

/// The four non-Latin, non-CJK scripts the app ships a subtitle fallback face for.
/// `path_default` in libass is a single path, so a track is rendered with ONE
/// fallback face, chosen here from the scripts actually present in its text. A
/// track that mixes Arabic and CJK can only resolve to one of them, and the other
/// renders as missing-glyph boxes: that is an accepted limitation of the
/// one-fallback-face design, not something this enum can lift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptFace {
    Arabic,
    Hebrew,
    Thai,
    Devanagari,
}

impl ScriptFace {
    const ALL: [ScriptFace; 4] = [
        ScriptFace::Arabic,
        ScriptFace::Hebrew,
        ScriptFace::Thai,
        ScriptFace::Devanagari,
    ];

    fn file(self) -> &'static str {
        match self {
            ScriptFace::Arabic => "appfont-arabic.ttf",
            ScriptFace::Hebrew => "appfont-hebrew.ttf",
            ScriptFace::Thai => "appfont-thai.ttf",
            ScriptFace::Devanagari => "appfont-devanagari.ttf",
        }
    }

    /// The script a codepoint belongs to, if it is one of the four. The blocks
    /// mirror the coverage the cut faces ship (`tools/cut-noto-script.py`), plus
    /// Arabic Supplement/Extended-A and Devanagari Extended so a rare codepoint
    /// still routes to the face that can draw it.
    fn of_cp(cp: u32) -> Option<ScriptFace> {
        if (0x0600..=0x06FF).contains(&cp)
            || (0x0750..=0x077F).contains(&cp)
            || (0x08A0..=0x08FF).contains(&cp)
        {
            Some(ScriptFace::Arabic)
        } else if (0x0590..=0x05FF).contains(&cp) {
            Some(ScriptFace::Hebrew)
        } else if (0x0E00..=0x0E7F).contains(&cp) {
            Some(ScriptFace::Thai)
        } else if (0x0900..=0x097F).contains(&cp) || (0xA8E0..=0xA8FF).contains(&cp) {
            Some(ScriptFace::Devanagari)
        } else {
            None
        }
    }
}

fn count_scripts(text: &[u8], counts: &mut [u32; 4]) {
    // `from_utf8_lossy` borrows for the valid-UTF-8 subtitle text this always is,
    // so the common path does not allocate. A legacy-encoded track decodes to
    // replacement characters and simply contributes no script signal.
    for ch in String::from_utf8_lossy(text).chars() {
        match ScriptFace::of_cp(ch as u32) {
            Some(ScriptFace::Arabic) => counts[0] += 1,
            Some(ScriptFace::Hebrew) => counts[1] += 1,
            Some(ScriptFace::Thai) => counts[2] += 1,
            Some(ScriptFace::Devanagari) => counts[3] += 1,
            None => {}
        }
    }
}

/// The dominant script among the four, or `None` when none is present. Ties keep
/// the `ScriptFace::ALL` order (Arabic first), which is a stable, documented
/// tie-break rather than a coin flip.
fn pick_face(counts: &[u32; 4]) -> Option<ScriptFace> {
    let mut best = None;
    let mut best_count = 0;
    for (face, &n) in ScriptFace::ALL.iter().zip(counts) {
        if n > best_count {
            best_count = n;
            best = Some(*face);
        }
    }
    best
}

/// Which fallback face the events of THIS window need. Called on every source
/// change: the embedded producer hands a sliding window, not the whole track, so a
/// single call can miss a script whose first cue has not arrived yet. `render`
/// upgrades the face when this returns a script the live context does not yet have.
/// The Matroska ASS packet's leading ReadOrder/Layer/... fields are ASCII and never
/// move a script count; the script itself has its text in the `Dialogue:` lines,
/// which are scanned whole.
fn fallback_face(source: &Source) -> Option<ScriptFace> {
    let mut counts = [0u32; 4];
    match &source.content {
        Content::Embedded { events, .. } => {
            for event in events.iter() {
                count_scripts(&event.payload, &mut counts);
            }
        }
        Content::Script { bytes, .. } => count_scripts(bytes, &mut counts),
    }
    pick_face(&counts)
}

impl Drop for Native {
    fn drop(&mut self) {
        unsafe { butaca_ass_destroy(self.0) };
    }
}

impl Native {
    fn open(source: &Source, face: Option<ScriptFace>) -> Result<Self, Fault> {
        static LOADED: OnceLock<bool> = OnceLock::new();
        let loaded = *LOADED.get_or_init(|| {
            native_ass::load(Some(asset_dir())).ok() && unsafe { butaca_ass_abi_version() } == 3
        });
        if !loaded {
            return Err(Fault::Unavailable);
        }
        // `face` is chosen per track by `render` and passed in. No script signal
        // keeps the CJK face exactly as today (the CJK fallback regression is guarded
        // by its own test); a detected script swaps in the face that can draw it.
        let fallback_name = face.map(ScriptFace::file).unwrap_or("appfont-cjk.ttf");
        let fallback = asset_dir().join(fallback_name);
        let fallback = CString::new(fallback.to_string_lossy().as_bytes())
            .map_err(|_| Fault::FontsUnavailable)?;
        let ptr = unsafe { butaca_ass_create(fallback.as_ptr()) };
        if ptr.is_null() {
            return Err(Fault::InitFailed);
        }
        let mut native = Self(ptr);
        for name in [
            "appfont.ttf",
            "appfont-bold.ttf",
            "appfont-cjk.ttf",
            "appfont-arabic.ttf",
            "appfont-hebrew.ttf",
            "appfont-thai.ttf",
            "appfont-devanagari.ttf",
        ] {
            // The fallback face is libass's own to open, by path, the first time a glyph needs it.
            // Handing it over here as well kept a second 21 MB copy of the CJK face in memory for
            // every styled track, and read it again on every seek.
            if name == fallback_name {
                continue;
            }
            let bytes = std::fs::read(asset_dir().join(name))
                .map_err(|_| Fault::FontsUnavailable)?;
            if bytes.len() > MAX_FONT_BYTES {
                return Err(Fault::FontTooLarge);
            }
            native.font(name, &bytes)?;
        }
        let (Content::Embedded { fonts, .. } | Content::Script { fonts, .. }) = &source.content;
        for font in fonts.iter() {
            native.font(&font.name, &font.data)?;
        }
        let (data, script) = match &source.content {
            Content::Embedded { header, .. } => {
                // An ASS track inside the container. libass reads overrides while loading, which is
                // why this runs before `load`; with the settings untouched the list is empty and
                // the author's style stands. Plain text never gets here: `player_hud` draws it.
                let overrides = crate::route::subtitle_style_overrides();
                if unsafe { butaca_ass_set_style(native.0, overrides.as_ptr().cast(), overrides.len()) } < 0 {
                    return Err(Fault::Unreadable);
                }
                (header.as_ref(), 0)
            }
            Content::Script { bytes, .. } => (bytes.as_ref(), 1),
        };
        if unsafe { butaca_ass_load(native.0, data.as_ptr(), data.len(), script) } < 0 {
            return Err(Fault::Unreadable);
        }
        native.append(source, 0)?;
        Ok(native)
    }

    fn font(&mut self, name: &str, bytes: &[u8]) -> Result<(), Fault> {
        let name = CString::new(name).map_err(|_| Fault::FontName)?;
        if unsafe { butaca_ass_add_font(self.0, name.as_ptr(), bytes.as_ptr(), bytes.len()) } < 0 {
            return Err(Fault::TrackFonts);
        }
        Ok(())
    }

    fn append(&mut self, source: &Source, from: usize) -> Result<(), Fault> {
        if let Content::Embedded { events, .. } = &source.content {
            for event in &events[from..] {
                if unsafe {
                    butaca_ass_chunk(
                        self.0,
                        event.payload.as_ptr(),
                        event.payload.len(),
                        event.start_ms,
                        event.duration_ms,
                    )
                } < 0
                {
                    return Err(Fault::TooManyEvents);
                }
            }
        }
        Ok(())
    }

    fn render(&mut self, key: Key, previous: &[Rect]) -> Result<Option<Vec<Rect>>, Fault> {
        let mut frame = NativeFrame::default();
        let result = unsafe {
            butaca_ass_render(
                self.0,
                key.now_ms,
                key.width,
                key.height,
                key.storage_width,
                key.storage_height,
                &mut frame,
            )
        };
        if result < 0 {
            return Err(Fault::RenderFailed);
        }
        if result == 0 {
            return Ok(None);
        }
        if frame.count == 0 {
            return Ok(Some(Vec::new()));
        }
        if frame.count > MAX_REGIONS || frame.regions.is_null() {
            return Err(Fault::InvalidRegions);
        }
        let bitmaps = unsafe { std::slice::from_raw_parts(frame.regions, frame.count) };
        let mut rects: Vec<Rect> = Vec::with_capacity(frame.count);
        let mut total_pixels = 0usize;
        for bitmap in bitmaps {
            let pixels = (bitmap.width as usize).checked_mul(bitmap.height as usize);
            if bitmap.width <= 0
                || bitmap.height <= 0
                || bitmap.x < 0
                || bitmap.y < 0
                || bitmap
                    .x
                    .checked_add(bitmap.width)
                    .is_none_or(|x| x > key.width)
                || bitmap
                    .y
                    .checked_add(bitmap.height)
                    .is_none_or(|y| y > key.height)
                || pixels.is_none_or(|n| n > MAX_PIXELS || n * 4 != bitmap.bytes)
                || bitmap.rgba.is_null()
            {
                return Err(Fault::InvalidPixels);
            }
            total_pixels += pixels.unwrap();
            if total_pixels > MAX_PIXELS
                || rects.iter().any(|r| {
                    r.x < bitmap.x + bitmap.width
                        && bitmap.x < r.x + r.width
                        && r.y < bitmap.y + bitmap.height
                        && bitmap.y < r.y + r.height
                })
            {
                return Err(Fault::OverlappingRegions);
            }
            let pixels = unsafe { std::slice::from_raw_parts(bitmap.rgba, bitmap.bytes) };
            let same_pixels = |old: &&Rect| {
                old.width == bitmap.width
                    && old.height == bitmap.height
                    && old.rgba.as_ref() == pixels
            };
            // Compare before copying. Static signs retain their immutable pixel allocation
            // while another region animates; translations can reuse it at a new position too.
            let old = previous
                .iter()
                .filter(|r| r.x == bitmap.x && r.y == bitmap.y)
                .find(same_pixels)
                .or_else(|| previous.iter().find(same_pixels));
            let rgba = old.map_or_else(|| Arc::from(pixels), |r| r.rgba.clone());
            rects.push(Rect {
                x: bitmap.x,
                y: bitmap.y,
                width: bitmap.width,
                height: bitmap.height,
                rgba,
            });
        }
        Ok(Some(rects))
    }
}

#[cfg(test)]
mod tests;
