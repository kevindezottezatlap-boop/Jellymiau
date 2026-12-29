//! Butaca - an unofficial native Jellyfin client for LG webOS.
//! Copyright © 2026 Gleb Linnik. Licensed under GPL-3.0-or-later; see LICENSE at the repository
//! root, and THIRD-PARTY-NOTICES.md for the components this links or redistributes.
//! Not affiliated with, endorsed by, or sponsored by the vendor it interoperates with, nor by
//! LG Electronics.
//!
//! butaca-modules — the Rust app core, built as a staticlib and linked into the C
//! boot shim. The crate's C surface is tiny: C calls `butaca_run` (app.rs), writes the fallback
//! image marker through `butaca_crash_write_image_marker`, re-enters the native-crash spool through
//! `butaca_sentry_spool_external`, and forwards the two Starfish callbacks (`sf_on_event`/
//! `acb_on_event`, player/mod.rs). Everything else is Rust-internal (the per-module `repr(C)`
//! shapes are migration legacy, not ABI).
mod abr; // client-managed fixed-session HLS controller: estimate, propose, prime, then commit
mod app; // butaca_run — the Rust app core / event loop (the entry inverted from main.c)
mod aq;
mod auth; // account sign-in/boot flow controller (PIN/QR → discovery → who's-watching → install)
mod browse; // Library browse: per-section paged catalog (sparse store + off-thread page fetches)
mod capture; // dev live UI capture stream: own-GLES-frame grab → MPEG1/TS or JPEG → TCP (UI plane only)
mod checkpoint; // the transport-neutral "may I keep waiting?" seam every blocking media wait consults
mod cbuf; // fixed NUL-terminated C-string buffer read/write (shared by catalog/route/posters)
mod coldstart; // retires old last-page bookmarks; authenticated cold boots now stay on Home
mod curlio; // the HTTPS media plane: a remote file pulled by byte range over libcurl-multi (stream.rs is the plaintext-socket twin)
mod dev; // the /tmp/butaca-* trigger surface, behind one `devtriggers` feature — read it before adding a trigger
mod devcaps; // what this SoC decodes — the TV's own codec table, read once at boot (the capability profile + direct-play gate derive from it)
#[macro_use]
mod diag; // typed usage schema plus log/lab scrub, ring and zlib; native crashes have a separate allowlist
mod dynlib; // dlopen-by-SONAME-candidate: the libraries whose major moves between webOS releases
mod egl; // boot-time EGL capability probe (extensions, swap behaviour, buffer age) — diagnostic only
mod ff; // THE demuxer — the FFmpeg 9.0 this app BUNDLES and pins (majors 63/63/61), dlopen'd by absolute path beside the binary, never the television's
mod focusprobe; // dev: one diffable line naming everything app.rs's key ladder can move, logged when it changes
mod fontcov; // which codepoints a font file can draw, read from its cmap — text.rs's fallback chain, and the host gate that stops tofu shipping
mod kern; // the pair kerning a face carries, applied to LAYOUT — See its module doc for why FreeType will not
mod gfx;
mod grant; // credential transport authority and consented plaintext grants
#[cfg(feature = "devtriggers")]
mod gpu_timer; // async EXT_disjoint_timer_query timing; no glFinish on the timing path
mod hls; // strict parser/auth/timeline for the measured one-variant server HLS shape
mod http; // the ONE door out of the control plane: dispatch a REST request on its origin's scheme (stream.rs for http, net.rs/libcurl for https)
#[cfg(feature = "devtriggers")]
mod hwcnt; // direct userspace Mali r12p0 vinstr reader for the phase profiler
mod img;
mod i18n;
mod jellyfin;
mod imgcache; // bounded persistent artwork cache shared by every image source
mod keymanager; // public LS2 key stores: keymanager3, legacy Palm service, or unavailable
mod lab; // Cloud Lab bridge: pinned diagnostic uploads + optional outbound command long-poll
mod log_history; // the event log's history across a reboot: copy, rotate, cap (#331)
mod librecord; // backend-neutral remembered-library records shared outside the session storage
mod metadata; // item detail data layer (detail page): full metadata + seasons/episodes + cast + related
mod net; // HTTPS client over the TV's libcurl (account and sign-in calls - stream.rs can't do TLS/DNS)
mod origin;
mod paths; // where the app's own files live — /proc/self/exe, not a hardcoded install prefix
mod media; // media vocabulary (metadata/media container/stream and friends) shared by the data layer
mod playback; // backend-neutral playback vocabulary: encode contract, delivery/offset, audio DSP flags, quality ceiling, timeline state, queue rows
mod person; // person/actor page data layer: the header handed in by the cast row + /library/people/{id}/media
mod collection; // collection page model: tag resolution, header metadata and paged members
mod playlists; // playlists page model: the account's playlists and one playlist's entries, read-only
mod player; // buffer-feed video engine (was playback.c) — step 5
mod server; // typed server API layer (rust-modules/src/server/): one method per server operation (the live READ layer; playback ops still in route.rs)
mod catalog;
mod registry; // the SERVER REGISTRY: which servers exist, which is current, and the per-slot facts, the sid vocabulary shared by every backend
// Pure RELEASE_LINE-parsing helpers, `include!`d verbatim by build.rs so `cargo test --lib`
// actually runs their unit tests (see the module for why). Nothing in the app itself calls
// them at runtime — the version rule they implement is applied once, at compile time, by
// build.rs — so they exist in THIS crate only for the test build; `#[cfg(test)]` here, not on
// the functions themselves, because build.rs's own separate compilation is never built with
// `--test` and needs them unconditionally.
#[cfg(test)]
mod release_line;
mod remote; // dev/testing remote-control channel: a FIFO the loop drains into synthetic SDL keys
mod screens; // the application's OWNED screens (restructure phase 5b): the Settings family on the dispatcher
mod route; // play_movie route selection (direct-play vs transcode) — step 3
mod search; // Search data layer: /hubs/search fanned out across every source, merged into typed shelves
mod sha256; // SHA-256 / HMAC / PBKDF2, hand-written: the offline PIN verifier's hash (no crypto dependency)
#[cfg(feature = "hostsim")]
mod shot; // simulator screenshots: read the frame back and write a PNG (see the module doc)
mod stores; // stores as machines (restructure phase 4): one command vocabulary + one step per data store
mod stream;
mod surface; // what we are actually drawing into — drawable vs the 1920x1080 logical canvas
mod svg; // runtime SVG rasterizer FFI (src/svg.c / nanosvg) — vector icon assets
mod system;
mod task; // the one spawn: a refused thread is a return value, not a panic that kills the app
mod viewstate; // watched / unwatched / remove-from-deck: the server view-state WRITES, off the SDL thread

#[cfg(test)]
pub(crate) mod testnet {
    //! The one accept for a loopback test server whose listener is nonblocking.
    //!
    //! A fixture makes its listener nonblocking so the acceptor can poll a stop flag or a
    //! deadline. The host hands the accepted socket the listener's O_NONBLOCK; Linux does not. A
    //! reader that assumed blocking I/O then sees `WouldBlock` whenever a parallel suite accepts
    //! before the request line is buffered, and a writer can drop a body on a full send buffer —
    //! flakes that exist on the Mac only. Every such acceptor accepts through here, so the
    //! connection behaves as on Linux and read/write timeouts mean what they say.

    /// `listener.accept()`, with the accepted socket put back in blocking mode.
    pub(crate) fn accept(
        listener: &std::net::TcpListener,
    ) -> std::io::Result<(std::net::TcpStream, std::net::SocketAddr)> {
        let (socket, peer) = listener.accept()?;
        socket.set_nonblocking(false)?;
        Ok((socket, peer))
    }
}

#[cfg(test)]
pub(crate) mod testlock {
    //! One lock for every test that touches a process-global.
    //!
    //! Some remaining async seams are process-wide by construction — metadata's `static mut CURRENT`, route's play
    //! mailbox, the player's SHARED block — so tests in DIFFERENT modules contend on the same
    //! state and `cargo test` threads them. A per-module mutex cannot see that: the season and
    //! detail mailboxes are two test functions in one file, but the season generation also moves
    //! under `pump_detail` (which calls `supersede_season`).
    //!
    //! Hold the guard for the whole test. Poison is stepped over so a failing test reports ITS
    //! assertion instead of dragging every later one down with a poison panic.
    //!
    //! **The lock also RECORDS who holds it, and that half is what makes the rule enforceable.**
    //! A mutex nobody is obliged to take is a convention, and a convention that is broken in one
    //! test out of two thousand does not fail — it hands some *other* module's test a wiped store
    //! at a rate low enough to read as flakiness. That is exactly how
    //! `app::chrome`'s `four_libraries_on_two_servers_publish_two_type_destinations` failed: its
    //! own `browse::reset()` + `seed_two_source_table_for_test()` are adjacent statements, so the
    //! table could only have been emptied by another thread, and the only thread that can run
    //! beside a lock holder is one that never took the lock.
    //!
    //! So [`serial`] publishes the holding thread in [`OWNER`], and [`assert_held`] — called from
    //! every crate-global mutator a test can reach — turns "somebody wrote this without the lock"
    //! from an intermittent failure in a bystander into a deterministic panic in the culprit,
    //! naming the culprit. Add the call to any new global store; do not add a retry anywhere.
    //!
    //! **This SUPERSEDES the static allowlist approach spec §14/§15.2 used earlier in the
    //! restructure (`ci/allow/statics-migration.txt` and friends) for the stores specifically.**
    //! That DoD criterion scopes a bare `static mut` OUT of `screens`/`ui` engine code — it asks
    //! "does a SCREEN still own process-wide state a second instance would corrupt", and an
    //! allowlisted exception there is a debt with a name and a phase number. A store's data module
    //! (`catalog`, `metadata`, `search`) is a different question entirely: those remaining
    //! compatibility stores keep process-wide statics **by design** — `docs/stores-as-machines.md`
    //! §1 is explicit about that temporary shape. Browse, Person and ViewState have since moved to
    //! per-`Bridge` physical owners, and their owner gates reject a restored process global. For
    //! each remaining compatibility store, an allowlist entry would therefore be a permanent
    //! fixture wearing a temporary label. What such a store genuinely owes is not "stop being
    //! global" but "a test that mutates you holds the one lock every other
    //! test mutating you also holds", which is exactly what [`assert_held`] enforces at every
    //! mutator a test can reach, rather than at the `static` declaration site. Put differently: the
    //! allowlist answers "is this global allowed to exist", the assertion answers "was this write to
    //! it safe" — a store answers yes to the first question unconditionally, so only the second one
    //! applies to it.
    //!
    //! **Phase 12 / D5 closed the coverage this claim depends on** (2026-09-10): each remaining
    //! process-global store's `apply`/`run` funnel asserts (`stores::hubs::run`,
    //! `stores::metadata::run` and `stores::search::run`), as does every
    //! `_for_test` installer that touches shared state. Browse, Person and ViewState fixtures instead own
    //! explicit stores; Browse's helpers cover source, pin,
    //! table, item, letter and query seeds without selecting process Browse state. Helpers that
    //! also touch the shared session or server registry assert the same lock. The remaining global
    //! installers include `metadata.rs`
    //! (`install_for_test`, `set_current_for_test`, `begin_detail_for_test`,
    //! `land_detail_for_test`), `search.rs` (`publish_shelves_for_test`,
    //! `debounce_elapsed_for_test`) and `catalog.rs`'s own eleven sites — and so does every entry point of
    //! the server registry a test can reach: `registry::register_with_client_id` (and the
    //! `register_lazy` seam it and its sibling test constructors share), `revoke_all`,
    //! `set_current` and `reset_for_test`. A three-run `make check` plus a ten-run
    //! `--test-threads 16` stress at this coverage level turned up no test that had been writing a
    //! store without the lock — which says the existing call sites were already disciplined, not
    //! that the assertion was unnecessary: it is what keeps that true as the suite grows, instead of
    //! relying on every future PR remembering the convention on its own.
    use std::sync::atomic::{AtomicU64, Ordering};

    static GLOBALS: std::sync::Mutex<()> = std::sync::Mutex::new(());
    /// The [`ticket`] of the thread currently inside a [`serial`] guard, or [`NOBODY`].
    static OWNER: AtomicU64 = AtomicU64::new(NOBODY);
    const NOBODY: u64 = 0;

    /// This thread's identity as a plain integer. `ThreadId` has no stable numeric projection on
    /// the pinned toolchain, and the value only has to be unique and comparable, so it is minted
    /// from a counter on first use and kept for the thread's life.
    fn ticket() -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        thread_local! {
            static MINE: u64 = NEXT.fetch_add(1, Ordering::Relaxed);
        }
        MINE.with(|mine| *mine)
    }

    /// The guard [`serial`] hands back. Its own `Drop` runs BEFORE its field's, so the owner is
    /// cleared while the mutex is still held — no window in which a second thread has the lock and
    /// this one still claims it.
    pub(crate) struct Serial(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl Drop for Serial {
        fn drop(&mut self) {
            crate::storage_worker::drain_for_test();
            OWNER.store(NOBODY, Ordering::SeqCst);
        }
    }

    /// Install, exactly once, a panic hook that reports a test panic as raw text instead of
    /// letting the default hook Debug-format the payload.
    ///
    /// The default hook formats a non-`&str`/`&String` payload with `{:?}`. When that payload's
    /// `Debug` impl itself panics, the hook panics while handling the first panic, and the runtime
    /// aborts the whole suite with "thread panicked while processing panic" (SIGABRT) instead of
    /// reporting one named, failed test. This hook prints the thread name, the `Location` and the
    /// payload as raw text (`&str`/`String` via their `Display` semantics, never `{:?}`) and then
    /// returns, so the panic unwinds normally and libtest names the failing test.
    ///
    /// Installed from [`serial`], the one door every test that touches a process global passes
    /// through, so it is in place before any such test can panic, and the `Once` makes the
    /// installation idempotent no matter how many tests reach it.
    pub(crate) fn install_panic_hook() {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                let name = std::thread::current()
                    .name()
                    .unwrap_or("<unnamed>")
                    .to_string();
                let location = match info.location() {
                    Some(l) => format!("{}:{}:{}", l.file(), l.line(), l.column()),
                    None => "unknown location".to_string(),
                };
                let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = info.payload().downcast_ref::<String>() {
                    s.clone()
                } else {
                    "non-string panic payload (withheld to avoid a formatting cascade)".to_string()
                };
                eprintln!("panic in test thread {name} at {location}: {payload}");
            }));
        });
    }

    /// Take the lock, or PANIC if this thread already holds it.
    ///
    /// The re-entrancy check is not a nicety. [`GLOBALS`] is a plain mutex, so a test that takes
    /// the guard and then calls a helper which takes it again — `screens::detail`'s `install()` is
    /// exactly such a helper, and two trailer-scrub tests did this on 2026-09-18 — does not fail.
    /// It *hangs*, holding the one lock the whole suite queues on, so every other serial test in
    /// the run wedges behind it at 0% CPU with no output and no failure to read. That cost an hour
    /// of wall clock and was indistinguishable from a slow build from the outside. A deadlock and
    /// a panic are the same bug; only one of them names itself.
    pub(crate) fn serial() -> Serial {
        install_panic_hook();
        assert!(
            !held(),
            "testlock::serial() taken twice on one thread — the second take would deadlock the \
             whole suite. Hold the guard a helper (e.g. detail's `install`) already returned \
             instead of taking a second one."
        );
        let guard = GLOBALS.lock().unwrap_or_else(|e| e.into_inner());
        OWNER.store(ticket(), Ordering::SeqCst);
        Serial(guard)
    }

    /// Does THIS thread hold the lock? Not "is it held" — an unrecognised foreign holder is the
    /// failure.
    pub(crate) fn held() -> bool {
        OWNER.load(Ordering::SeqCst) == ticket()
    }

    /// Refuse a write to a crate global from a thread that does not hold the lock.
    ///
    /// `what` names the store, because the panic is read by whoever wrote the offending test and
    /// the useful half is "which global" — the thread name libtest prints already says which test.
    #[track_caller]
    pub(crate) fn assert_held(what: &str) {
        assert!(
            held(),
            "{what} was written without crate::testlock::serial(). It is a process global: \
             without the lock this write lands in the middle of some other module's test and \
             fails THAT one, intermittently. Take the guard for the whole test body (see \
             lib.rs::testlock)."
        );
    }

    #[cfg(test)]
    mod tests {
        /// **Ownership is per THREAD, which is the whole discriminating property.**
        ///
        /// "Is the mutex locked" cannot answer this question: while a test holds the guard the
        /// mutex is locked for everybody, so a bystander thread asking that would be told yes and
        /// would go on to write the global it had no right to. The lock records WHO, and a second
        /// thread — the shape every one of these bugs has taken — is told no.
        #[test]
        fn a_second_thread_is_never_mistaken_for_the_holder() {
            assert!(!super::held(), "a thread that never took the guard holds nothing");
            let guard = super::serial();
            assert!(super::held());
            // …and while THIS thread holds it, another one still does not.
            assert!(
                !std::thread::spawn(super::held).join().expect("probe thread"),
                "a foreign thread must not inherit this one's claim"
            );
            drop(guard);
            assert!(!super::held(), "the claim ends with the guard, not after it");
        }

        /// A second take on one thread must PANIC, not block.
        ///
        /// Graded on a spawned thread so the failure mode under test cannot take the suite's own
        /// lock down with it, and because that is the shape the bug has: a test takes the guard,
        /// then calls a helper that takes it again. Without this assertion the inner take blocks
        /// forever holding the lock every other serial test queues on — a silent, output-free
        /// hang. `join` returning an `Err` is the panic; a `join` that never returns would itself
        /// be the regression, which is why nothing here has a timeout to get wrong.
        #[test]
        fn taking_the_guard_twice_on_one_thread_panics_instead_of_hanging() {
            let attempt = std::thread::spawn(|| {
                let _guard = super::serial();
                let _second = super::serial(); // the deadlock this assertion replaces
            })
            .join();
            assert!(attempt.is_err(), "the re-entrant take must panic");
        }

        /// A payload whose `Debug` impl itself panics. The default panic hook formats a non-string
        /// payload with `{:?}`, so this payload makes the hook panic while handling the first
        /// panic, and the runtime aborts the suite (SIGABRT) instead of naming one failed test.
        struct DebugBomb;
        impl std::fmt::Debug for DebugBomb {
            fn fmt(&self, _f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                panic!("debug formatting cascades into a double panic")
            }
        }

        /// A test panic with a bomb payload must be caught and named, not abort the process. The
        /// hook `install_panic_hook` prints raw text (never `{:?}`), so this bomb does not
        /// cascade: the probe thread panics, `join` returns `Err`, and the suite carries on.
        #[test]
        fn a_debug_bomb_payload_panics_and_is_named_instead_of_aborting() {
            super::install_panic_hook();
            let attempt = std::thread::Builder::new()
                .name("debug-bomb-probe".into())
                .spawn(|| std::panic::panic_any(DebugBomb))
                .expect("spawn")
                .join();
            assert!(attempt.is_err(), "the bomb payload must panic on its own thread");
        }
    }
}
mod text;
mod textinput; // the TV's own on-screen keyboard, via plain SDL_StartTextInput (see the module doc)
mod ui;
mod webos; // which webOS this set is — nyx's os_info.json, read once at boot (release + codename)

/// Append one line to the on-device event log (`/tmp/butaca-events.log`) — the primary debugging
/// surface (`make run` fetches it). The ONE shared sink; modules bring it in as `use crate::log;`.
///
/// Every line goes through the local scrub pass first ([`diag::scrub::scrub_local`]): the whole
/// rewrite set, so the file cannot carry a credential, a header value or a household host even if
/// the call site that wrote it should not have.
/// The event log's path. One definition, because three things open this file: `log` below,
/// the simulator binary (which truncates it at startup), and `src/main.c` on the television — and
/// the last of those cannot see this module, which is what [`paths::ENV_STEERABLE`] guarantees.
fn events_log() -> std::path::PathBuf {
    paths::in_runtime_dir(paths::runtime_file::EVENTS)
}

fn open_private_log_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() || meta.uid() != unsafe { libc::geteuid() } {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "unsafe log sink",
        ));
    }
    if meta.permissions().mode() & 0o777 != 0o600 {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

/// Append one complete record with one [`std::io::Write::write`] call. The event log has several
/// independently opened `O_APPEND` descriptors; formatting the line and newline separately lets
/// another thread append between them, gluing two otherwise valid records together.
fn write_log_line(writer: &mut impl std::io::Write, line: &str) -> std::io::Result<()> {
    let mut record = Vec::with_capacity(line.len() + 1);
    record.extend_from_slice(line.as_bytes());
    record.push(b'\n');
    match writer.write(&record)? {
        written if written == record.len() => Ok(()),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::WriteZero,
            "partial event-log record",
        )),
    }
}

pub(crate) fn log(m: &str) {
    // Through the instance root, not a literal: several host simulators run at once, and one
    // shared event log would interleave their lines into something no run can be graded from.
    // On the television the root is `/tmp`, so this is byte-for-byte the path it always was —
    // `make run`, `tests/run.py` and every skill recipe still read the same file.
    let p = events_log();
    // The FULL local pass, not just the token backstop: identities, hostnames and bare
    // addresses are rewritten before anything reaches the disk. `scrub_local` never DROPS a line —
    // see its doc for why the network exit may and this one may not.
    let line = diag::scrub::scrub_local(m);
    // The lab ring taps the log HERE, one call below the redaction, so it is by construction a
    // strict subset of the file every other tool reads and inherits the credential backstop above.
    // A compile-time no-op without the `lab-diagnostics` feature — see `crate::lab`.
    lab::record(&line);
    if let Ok(mut f) = open_private_log_append(&p) {
        let _ = write_log_line(&mut f, &line);
    }
}

/// The instance root, for the simulator binary.
///
/// `src/bin/sim.rs` is a separate crate and cannot see `pub(crate)` items, but it must create the
/// directory and truncate the event log inside it before the app starts. Exposing the resolver
/// keeps ONE definition of where that is — a second `env::var` read in the binary would be a
/// second answer waiting to drift from this one.
#[cfg(feature = "hostsim")]
pub fn sim_runtime_dir() -> std::path::PathBuf {
    paths::runtime_dir().to_path_buf()
}

/// The event log's path, built by the ONE expression [`log`] uses.
///
/// `src/bin/sim.rs` truncates this file at startup. Spelling the name a second time over there
/// would mean a rename could leave the binary truncating a file the app never appends to — the
/// simulator's log would silently start non-empty, which is exactly the state `tests/run.py` dates
/// its first line from.
#[cfg(feature = "hostsim")]
pub fn sim_events_log() -> std::path::PathBuf {
    events_log()
}

/// Re-exported so the simulator binary calls the SAME entry the C shim calls, by name, with the
/// compiler checking the signature. It previously re-declared `butaca_run` in its own `extern "C"`
/// block, which meant the one binary whose whole premise is "cannot drift from the shipped boot
/// path" was the one place a signature change would become a silent ABI mismatch instead of a
/// compile error.
#[cfg(feature = "hostsim")]
pub use app::butaca_run;
#[cfg(feature = "hostsim")]
pub use app::synthetic_home_initial;

#[cfg(test)]
mod private_log_tests {
    use super::{open_private_log_append, write_log_line};
    use std::io::Write;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn a_symlink_cannot_redirect_the_rust_log_sink() {
        let _g = crate::testlock::serial();
        let dir = std::env::temp_dir().join(format!("butaca-rust-log-{}", std::process::id()));
        let _ = std::fs::create_dir(&dir);
        let victim = dir.join("victim");
        let sink = dir.join("sink");
        let _ = std::fs::remove_file(&sink);
        std::fs::write(&victim, b"unchanged").unwrap();
        symlink(&victim, &sink).unwrap();
        assert!(open_private_log_append(&sink).is_err());
        assert_eq!(std::fs::read(&victim).unwrap(), b"unchanged");
        let _ = std::fs::remove_file(&sink);

        std::fs::write(&sink, b"").unwrap();
        std::fs::set_permissions(&sink, std::fs::Permissions::from_mode(0o644)).unwrap();
        let mut file = open_private_log_append(&sink).unwrap();
        file.write_all(b"safe").unwrap();
        assert_eq!(
            std::fs::metadata(&sink).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let _ = std::fs::remove_file(sink);
        let _ = std::fs::remove_file(victim);
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn each_log_line_is_one_newline_terminated_write() {
        #[derive(Default)]
        struct Sink {
            calls: usize,
            bytes: Vec<u8>,
        }
        impl std::io::Write for Sink {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.calls += 1;
                self.bytes.extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut sink = Sink::default();
        write_log_line(&mut sink, "install: id=com.butaca.debug").unwrap();
        assert_eq!(sink.calls, 1);
        assert_eq!(sink.bytes, b"install: id=com.butaca.debug\n");
    }
}

// Stage A foundation: owner adapters connect these APIs in the next integration stage.
#[allow(dead_code)]
mod storage;
#[allow(dead_code)]
mod storage_worker;
