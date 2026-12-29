//! **Where a server is, as one value: scheme + host + port.** The type every layer below the
//! transport passes around instead of a bare `(host, port)` pair.
//!
//! ## Why this type exists at all
//!
//! This app could once reach exactly one shape of server: **plaintext HTTP at a numeric IPv4
//! address**. `stream.rs` built a `sockaddr_in` out of four decimal octets and spoke cleartext, so
//! `(host, port)` was a complete description of a server, and every layer — the registry, the
//! session file, the login flow, the stream URLs — carried those two values and nothing else.
//!
//! Every half of that limit is gone, through separate transports:
//! `stream.rs` resolves through `getaddrinfo` and dials either address family, and the CONTROL
//! plane routes a TLS origin through libcurl (`crate::http` dispatches on the scheme), while the
//! MEDIA plane uses `crate::curlio` as a libcurl-multi pull source. What
//! `(host, port)` still could not say is the SCHEME, which is this type's reason for existing.
//!
//! It is not a complete description of a server, and the gap is not cosmetic. The account service
//! this app used to sign in through advertised each server twice, as a URL and as a dotted quad,
//! and only the URL was dialable: the certificate was issued for the NAME, so a TLS connection
//! made to the bare quad failed hostname validation however well the packets flowed. An origin
//! rebuilt from an address therefore *looks* like it speaks TLS and cannot: it is exactly the bug
//! this type is here to make unwriteable. That discovery engine is retired (#166), and its lesson
//! outlives it: what an origin is gets decided by a URL, never by an address.
//!
//! **So an `Origin` is PARSED from a URL, never assembled from an address.** [`Origin::parse`] is
//! the front door, [`split`] is what the media plane uses on a stored URL, and
//! [`Origin::http`] is the deliberately-named plaintext constructor — every remaining caller of
//! *that* is a place that still assumes cleartext, and `Origin::http(` is the grep that finds them.
//!
//! ## The bracket rule, which is an invariant and not a detail
//!
//! A v6 address appears in two different spellings and they are not interchangeable:
//!
//! * **`getaddrinfo` takes the BARE literal** — `::1`. Hand it `[::1]` and resolution fails.
//! * **A URL takes the BRACKETED form** — `[::1]:32400`. Without the brackets the port colon is
//!   indistinguishable from an address group, and `http://::1:32400` names nothing.
//!
//! [`Origin::host`] is therefore **always unbracketed** (it is the resolver's node argument) and
//! [`Origin::authority`] is **always bracket-correct** (it is URL serialization). Anything that
//! dials calls `host()`; anything that builds a URL calls `authority()` or [`Origin::base`]. The
//! round trip `http://[::1]:32400` → `host() == "::1"` → `authority() == "[::1]:32400"` →
//! `base() == "http://[::1]:32400"` is pinned by a test, because the failure mode without it is
//! silent: URL construction keeps looking right while name resolution quietly stops working.
//!
//! ## This is a media-server origin parser, not a general URL parser
//!
//! Two deliberate narrowings, both because every origin in this app names a media server:
//!
//! * **The default port is 32400**, not 80/443. It is what `StreamUrl::parse` has always defaulted
//!   to, so a stored URL with no port keeps resolving where it always did.
//! * **Only `http` and `https` are recognised.** [`Origin::parse`] refuses anything else rather
//!   than inventing a meaning for it.
#![allow(dead_code)]

/// Which transport an origin names. Lives here rather than in [`crate::server::probe`] because it is a
/// property of an ORIGIN; probe merely *ranks* it, and re-exports this type for that.
///
/// **Ordered best-first, and the derived `Ord` IS that preference** — [`crate::server::probe::candidates`]
/// sorts on it directly.
///
/// **The two declarations were the other way round until the TLS control plane landed**, and this
/// note is kept rather than replaced because the reversal is the whole of what changed. The old
/// order was not a claim about which transport is better; it was a claim about which one this app
/// could *dial*: the app spoke plain HTTP and nothing else, so an https origin ranked first would
/// have spent the first probe slot on something that could not connect. `crate::http`
/// now routes an https origin through libcurl, and https is the better connection on every axis
/// that matters here — it is the only one a certificate can authenticate, the only one that
/// survives an owner's *Require secure connections*, and the only one that reaches a server from
/// outside its LAN at all.
///
/// `Default` is still [`Scheme::Http`] — the scheme this app has always spoken, and what a session
/// file or a dev trigger written before schemes existed meant. `Default` and `Ord` are independent
/// here on purpose: the default is about reading an old file, the order is about picking an
/// address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Https,
    #[default]
    Http,
}

impl Scheme {
    /// The wire spelling, and the one used to serialize an origin.
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }
    /// Does this scheme require a TLS handshake — and therefore a certificate whose name must
    /// match [`Origin::host`]?
    pub fn is_tls(self) -> bool {
        self == Scheme::Https
    }
}

/// The port an origin means when its URL names none. See the module doc: 32400, not 80/443.
pub const DEFAULT_PORT: i32 = 32400;

/// A port this client could actually dial, narrowed to the `i32` the transport takes — `None` for
/// anything outside `1..=65535`.
///
/// **The narrowing is the point.** `port` arrives from a server's JSON (and from the session
/// file, and from the `butaca-servers` trigger) as an `i64`, because the wire string-encodes
/// numbers and every numeric field here goes through the lenient `de_i64`, so what arrives is
/// whatever the JSON said, not whatever a port can be. `port as i32` on that WRAPS: an answer of
/// `4_294_999_696` becomes `32400` and the app dials a port nobody advertised, quietly and with a
/// plausible-looking result. Every site that turns an advertised port into a connection goes
/// through here.
///
/// Out of range drops the candidate, never the server: another of its addresses may still be
/// dialable, and the same rule already applies to an address this transport cannot speak to.
pub fn dial_port(p: i64) -> Option<i32> {
    (1..=65535).contains(&p).then_some(p as i32)
}

/// **The build's half of "may a credential ride this origin".** The question itself has ONE
/// answer, `crate::grant::credential_allowed` (or `grant::allowed_under` in a pure function that
/// receives this value): this policy, OR a live consented plaintext grant for that exact origin
/// (BUTACA-10). Every caller that used to carry its own `cfg!(feature = "devtriggers")` (the
/// http guard, the curlio media twin, the probe activation gate) now goes through it, and
/// [`CredentialPolicy::build`] is the ONLY place the cfg still lives.
///
/// A store build is [`CredentialPolicy::HttpsOnly`]: by policy a token may only ride a TLS origin
/// (a grant is the one exception, and it lives in `grant`, not here). A
/// developer build (`devtriggers`) is [`CredentialPolicy::AllowPlaintext`]: the rule exists so a
/// lane with no TLS server of its own can still exercise the credentialed path against a plain
/// `dev::DevServer` — unless `/tmp/butaca-storepolicy` was armed at boot, which
/// gives a developer build the store's `HttpsOnly` so the consent flow (reachable only under it)
/// can be exercised in the sim and on the TV. The trigger only ever tightens, and a store build
/// has no trigger to read. Nothing about WHICH origin is eligible ever depends on where the policy came
/// from — a pure function receives it as a parameter. [`build`](CredentialPolicy::build) itself is
/// no longer just the two discovery live edges (`auth::resolve_roster_live_while`,
/// `auth::probe_profile_resource_live`): the registry asks it too, at every write that admits an
/// origin — `servers::register_origin`, `servers::register_captured_origin_with_connection` and
/// `servers::register_pinned_with_client_id` — so a stored origin is graded by the same rule a
/// discovered one is, and the transport boundary (`http::credential_transport_allowed`) still asks
/// it a third time, per request, as the backstop if either ever admitted one wrongly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialPolicy {
    /// A store build: only a TLS origin may carry a credential by policy — the one exception, a
    /// live consented plaintext grant, is `crate::grant`'s, never this type's.
    HttpsOnly,
    /// A developer build: any origin may, matching every build's behaviour before this type
    /// existed.
    AllowPlaintext,
}

#[cfg(all(feature = "devtriggers", not(test)))]
crate::dev::latched_flag!(
    /// `/tmp/butaca-storepolicy` — a developer build takes the store's
    /// [`CredentialPolicy::HttpsOnly`], read once at boot, so the BUTACA-10 consent flow (which
    /// `AllowPlaintext` never needs) is reachable in the sim and on the TV. Absent from a store
    /// build, and never read by a host test: a stray file on a developer's machine must not change
    /// what the suite grades.
    fn store_policy_forced = "storepolicy";
);
#[cfg(not(all(feature = "devtriggers", not(test))))]
fn store_policy_forced() -> bool {
    false
}

impl CredentialPolicy {
    /// The build's own policy — **the only `cfg!` for this rule in the whole crate.** Every other
    /// caller either receives this value as a parameter (a pure function) or calls this directly
    /// at a live edge; nothing else re-derives it.
    pub fn build() -> Self {
        Self::of_build(cfg!(feature = "devtriggers"), store_policy_forced())
    }

    /// [`build`](Self::build)'s rule, pure: a developer build allows plaintext unless the store
    /// policy was forced; anything else is `HttpsOnly`. Forcing can only tighten.
    pub(crate) const fn of_build(devtriggers: bool, store_forced: bool) -> Self {
        if devtriggers && !store_forced {
            CredentialPolicy::AllowPlaintext
        } else {
            CredentialPolicy::HttpsOnly
        }
    }

    /// May a credential ride `origin` under this policy? TLS always; plaintext only under
    /// [`CredentialPolicy::AllowPlaintext`].
    pub fn may_carry_credential(self, origin: &Origin) -> bool {
        origin.is_tls() || self == CredentialPolicy::AllowPlaintext
    }
}

/// **One server's address, completely.** Scheme, host, port and an optional path prefix (a server
/// behind a reverse proxy at `https://host/jellyfin`) — no query, no trailing slash. See the module
/// doc for the bracket invariant on [`Origin::host`] vs [`Origin::authority`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    scheme: Scheme,
    /// **Always UNBRACKETED**, even for a v6 literal — this is the `getaddrinfo` node argument.
    host: String,
    /// The path prefix the server answers under, normalised: `""` for a server at the root, else
    /// one leading `/` and no trailing one (`/jellyfin`, `/media/jf`). It is part of [`base`], so
    /// every URL this app builds from an origin carries it, and it is what makes a Jellyfin server
    /// behind a reverse-proxy subpath reachable at all.
    ///
    /// It is NOT percent-decoded or validated beyond shape: the server's own routing decides what
    /// the segments mean, and re-encoding somebody else's path is how a `/` inside a segment breaks.
    path: String,
    /// The port to dial.
    ///
    /// **Read this as "the transport's argument", not as "a validated port".** [`Origin::parse`]
    /// narrows through [`dial_port`], so anything read out of a URL is in `1..=65535` — but
    /// [`Origin::new`] and [`Origin::http`] take the caller's `i32` as given, and one caller has an
    /// `i64` from a file to cast first: `session::ServerRef::origin`'s legacy fallback, which is
    /// total by design and gated by `Session::can_go_local` instead (its doc says why). The
    /// narrowing lives in [`dial_port`] and at the gates, not in this field.
    port: i32,
}

impl Origin {
    /// Build an origin from parts. `host` may arrive **either** spelling — bare or bracketed —
    /// because a caller holding a v6 address has usually just read it out of a URL authority; it
    /// is stored bare regardless, which is the invariant [`Origin::host`] promises. Unbalanced
    /// brackets are left alone rather than half-stripped.
    pub fn new(scheme: Scheme, host: &str, port: i32) -> Origin {
        Origin {
            scheme,
            host: unbracket(host).to_owned(),
            port,
            path: String::new(),
        }
    }

    /// The **plaintext** constructor, named so that it is greppable.
    ///
    /// Every call is a place that still assumes cleartext — the legacy `(host, port)` registry
    /// entry points, the compiled-in server host, a session file with no stored origin. Each of those
    /// really does mean plaintext (they have only an address to go on, and an address cannot carry
    /// the name a certificate is issued for), which is why they are spelled `Origin::http(` rather
    /// than `Origin::new(Scheme::Http, …)`: the grep is what finds them the day one of them learns
    /// a URL. A caller that already has a URL must parse it instead; rebuilding that URL through
    /// this constructor silently downgrades both its control requests and its media stream.
    pub fn http(host: &str, port: i32) -> Origin {
        Origin::new(Scheme::Http, host, port)
    }

    /// Parse an origin out of a URL — **the front door**, and the only way an https origin can
    /// ever come into existence, because the hostname TLS validates against exists nowhere but the
    /// URL (module doc).
    ///
    /// `None` when there is no host, when the scheme is one this app does not speak, or when a
    /// port is written and is not dialable ([`dial_port`]). A path is KEPT as the server's prefix:
    /// a Jellyfin server behind a reverse proxy is addressed at `https://host/jellyfin`, and an
    /// origin that dropped the path reached the proxy's root instead (404 on every request).
    ///
    /// A MISSING scheme is read as `http`. That is not laxity for its own sake — it is what
    /// `StreamUrl::parse` has always done with the `/tmp/butaca-url` override, and this
    /// function replaced that parser.
    pub fn parse(url: &str) -> Option<Origin> {
        let p = Parts::of(url);
        let mut origin =
            (p.scheme_known && !p.host.is_empty() && !p.port_bad)
                .then(|| Origin::new(p.scheme, p.host, p.port.unwrap_or(DEFAULT_PORT)))?;
        origin.path = origin_path(p.path);
        Some(origin)
    }

    /// The path prefix this server answers under: `""` at the root, else one leading `/` and no
    /// trailing one. See the field's own note for what it is and is not.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Is `other` the same transport target, whatever path either one carries? A media resource's
    /// own URL names no prefix (its path, prefix included, is the resource's), so comparing whole
    /// origins there would reject every segment of a subpath install as cross-origin.
    pub fn same_server(&self, other: &Origin) -> bool {
        self.scheme == other.scheme && self.host == other.host && self.port == other.port
    }

    /// Parse an advertised `Connection.uri`, but fall back to the connection's own advertised
    /// `port` — not [`DEFAULT_PORT`] — when the URI wrote none.
    ///
    /// The account service's connection URIs always spelled their port, `name:32400`-style. A
    /// **custom server-access URL** did not: `https://<custom>` carried no port, and its owner was
    /// serving it on 443 (a reverse proxy), which is exactly what the connection's `port` field
    /// reported. Parsing such a URI through [`parse`] would apply the 32400 default and dial a
    /// closed port, the whole server then reads as unreachable, with no relay to fall back on
    /// (observed live: a share whose only remote was `https://<custom>` at `port:443`, timing out
    /// at every probe deadline while the official client reached it fine). A URI that DID write a
    /// port keeps it, `advertised` is the fallback, and only a `port_bad` URI (a written-but-
    /// garbage port) is still refused. Nothing fills this from product code any more (#166).
    pub fn parse_connection(uri: &str, advertised: i64) -> Option<Origin> {
        let p = Parts::of(uri);
        if !p.scheme_known || p.host.is_empty() || p.port_bad {
            return None;
        }
        let port = p
            .port
            .or_else(|| dial_port(advertised))
            .unwrap_or(DEFAULT_PORT);
        Some(Origin::new(p.scheme, p.host, port))
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }
    /// Does reaching this origin need a TLS handshake? The one question a transport asks.
    pub fn is_tls(&self) -> bool {
        self.scheme.is_tls()
    }
    /// **The resolver's node argument — never bracketed**, even for a v6 literal. Also the name a
    /// TLS certificate must match. See the module doc.
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> i32 {
        self.port
    }
    /// **URL serialization — `host:port`, bracketing a v6 literal.** The other half of the
    /// bracket invariant: this is what goes in a URL, `host()` is what goes to the resolver.
    pub fn authority(&self) -> String {
        if is_v6_literal(&self.host) {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
    /// `"{scheme}://{authority}{path}"` — no trailing slash. Round-trips through
    /// [`Origin::parse`] (the path prefix included), and is the form persisted in the session
    /// file and concatenated with every request path this app builds.
    pub fn base(&self) -> String {
        format!("{}://{}{}", self.scheme.as_str(), self.authority(), self.path)
    }

    /// **How an origin is written in the EVENT LOG** — the authority alone for a plaintext origin,
    /// the whole base URL for anything else.
    ///
    /// The asymmetry is not cosmetic and it is not indecision. The log has said `host:port` since
    /// before origins existed, and it is the file users paste into issues and the surface every
    /// headless lane grades a run by — so a plaintext registration must keep reading exactly as it
    /// always has, or every archived log becomes incomparable with a current one.
    ///
    /// The other half is the `[[silent-instrument-trap]]` this project has already paid for once:
    /// `dev::DevServer`'s `scheme` field exists *specifically* so a lane with no TLS server of its
    /// own can put an https origin through the registry, and an instrument that cannot see the one
    /// thing it was armed to test is worse than no instrument. Printing the authority for both
    /// would make an https run byte-identical to an http one.
    ///
    /// It carries no path, no query and no token — the same redaction the address-only lines it
    /// replaces already observed. **The origin's own path prefix is left out too**, on purpose:
    /// a subpath install is not a secret, but the log is the surface every archived run is
    /// compared on, and a prefix would make the same host read as two different servers.
    pub fn log_form(&self) -> String {
        if self.scheme == Scheme::Http {
            self.authority()
        } else {
            format!("{}://{}", self.scheme.as_str(), self.authority())
        }
    }
}

/// Split a URL into its origin and the rest of it (path + query, `""` when there is none).
///
/// **Total**, unlike [`Origin::parse`], because its caller is `StreamUrl::parse` — which turns the
/// `/tmp/butaca-url` override into something to dial and has no failure path to take. Every
/// degenerate input therefore yields *something*: a missing scheme reads as `http`, an unknown one
/// is discarded rather than mistaken for a host, and a port that is absent or undialable becomes
/// [`DEFAULT_PORT`] rather than wrapping into a port nobody wrote down (which is
/// [`dial_port`]'s reason for existing, one step downstream).
pub fn split(url: &str) -> (Origin, &str) {
    let p = Parts::of(url);
    (
        Origin::new(p.scheme, p.host, p.port.unwrap_or(DEFAULT_PORT)),
        p.path,
    )
}

/// [`split`] for **somebody else's URL** - a metadata provider's picture, not a server this
/// client signed in against. One difference, and it is the whole function: a URL that names no
/// port means the SCHEME's own (443/80), never [`DEFAULT_PORT`].
///
/// [`DEFAULT_PORT`] is 32400 because that is what this client's legacy server URLs meant when they
/// spelled no port, and it is nobody else's web port. Reading an external URL through [`split`]
/// dialled the provider's CDN on 32400: measured on the development television (2026-11-09), the
/// *Edit images* picker logged `net: curl rc=28` and `rc=7` on every tile, and the set's own shell
/// then answered the same URL on 443 in 0.24 s (404) while `:32400` never connected at all (18.7 s,
/// curl exit 7). The port was the defect; the resolver work in `net::resolve::system_entry` is the
/// second half of the same path and does not change this reading.
pub fn split_external(url: &str) -> (Origin, &str) {
    let p = Parts::of(url);
    let port = p
        .port
        .unwrap_or(if p.scheme.is_tls() { 443 } else { 80 });
    (Origin::new(p.scheme, p.host, port), p.path)
}

// ---- StreamUrl — the streaming return type ----

/// A built playback target for the raw demux/cue sockets. NOT a fetched response — the player
/// passes its origin and path straight to `crate::stream::http_open`. Range headers for seeks
/// are added by the player as `http_open`'s `extra`, never here. `path` includes the `?query`.
///
/// Originally the typed wire layer's return type, it moved here with that layer's retirement
/// because its one surviving reader is the media plane itself, which splits ANY stored playback
/// URL — a Jellyfin transcode target included — back into origin + path (`player::engine`, `ff.rs`).
pub struct StreamUrl {
    /// Where the bytes come from ([`Origin`]) — copied from whichever client built the URL, so a
    /// stream target can never disagree with the control plane about which scheme, host and port
    /// it means.
    pub origin: Origin,
    pub path: String,
}

impl StreamUrl {
    /// The full `{scheme}://{authority}{path}` form — what a caller STORES as the playback URL
    /// (the engine later splits it back with [`StreamUrl::parse`]).
    ///
    /// Byte-identical to the `format!("http://{host}:{port}{path}")` spelling for a plaintext
    /// origin, and correct for the two shapes that spelling could not express: an https origin,
    /// and a v6 literal (which must be BRACKETED in a URL and BARE at the resolver — see
    /// [`Origin`]).
    #[allow(dead_code)] // the stored-URL spelling; the engine only reads today
    pub fn to_url(&self) -> String {
        format!("{}{}", self.origin.base(), self.path)
    }

    /// Parse an EXTERNAL full URL (the `/tmp/butaca-url` override) back into parts —
    /// replaces `player::engine::parse_stream_url`.
    ///
    /// **Total**, because its caller has no failure path: a garbage override has to come back as
    /// *something* to fail on at `http_open`. That is why it goes through [`split`] rather than
    /// [`Origin::parse`] — the defaults are the ones this function has always had (no scheme means
    /// `http`, no port means 32400), and an undialable port becomes the default instead of wrapping
    /// into one nobody wrote down.
    pub fn parse(url: &str) -> StreamUrl {
        let (origin, path) = split(url);
        StreamUrl {
            origin,
            path: if path.is_empty() {
                "/".into()
            } else {
                path.into()
            },
        }
    }

    /// The host to DIAL — bare, never bracketed. `crate::stream` takes this; a URL takes
    /// [`StreamUrl::to_url`].
    #[cfg(test)]
    pub fn host(&self) -> &str {
        self.origin.host()
    }
    #[cfg(test)]
    pub fn port(&self) -> i32 {
        self.origin.port()
    }
}

/// The HOST of a URL, **bare** — a borrowed view for a caller that only wants to look at the host
/// and has no use for an owned [`Origin`].
///
/// Its one caller is [`crate::net`]'s name policy, which asks whether a URL's host is a numeric
/// literal or a name that needs resolving, and it must ask that of the URL's host and **not** of a
/// stored address, which can be the dotted quad hiding behind a name only public DNS resolves.
/// This lives here so that there is exactly one reading of a URL in the codebase, and the second
/// copy probe carried is gone with its ranking.
pub fn url_host(url: &str) -> &str {
    Parts::of(url).host
}

/// The PORT a URL names, or the SCHEME's own when it names none - the twin [`url_host`] needs,
/// because a `CURLOPT_RESOLVE` entry is keyed on both and on nothing else.
///
/// `None` only for a written-but-undialable port, the case [`dial_port`] refuses: a request that
/// would have to guess is not a request this function should give an address to.
///
/// It is deliberately NOT [`DEFAULT_PORT`]: see [`split_external`], where the same reading is
/// applied to somebody else's URL.
pub fn url_port(url: &str) -> Option<i32> {
    let p = Parts::of(url);
    if p.port_bad {
        return None;
    }
    p.port.or(Some(if p.scheme.is_tls() { 443 } else { 80 }))
}

/// The path prefix an [`Origin`] keeps from a URL, normalised: `""` at the root, else one leading
/// `/` and no trailing one. A query or fragment is cut off — neither is part of a server's address,
/// and carrying one into every request would append it to the request path.
///
/// `..` is left alone rather than resolved: this is the address its owner typed, and the server's
/// own router is the only authority on what a segment means. Re-serialising somebody else's path is
/// how a percent-encoded segment gets rewritten and stops matching.
fn origin_path(path: &str) -> String {
    let cut = path
        .find(['?', '#'])
        .map_or(path, |i| &path[..i]);
    let trimmed = cut.trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

/// The raw reading of a URL, before any policy is applied to it. Two callers with two different
/// tolerances ([`Origin::parse`] refuses what [`split`] papers over), so the reading and the
/// judgement are separate.
struct Parts<'a> {
    scheme: Scheme,
    /// `false` when the URL named a scheme that is neither `http` nor `https`.
    scheme_known: bool,
    /// Unbracketed already.
    host: &'a str,
    /// `None` when the URL wrote no port at all.
    port: Option<i32>,
    /// `true` when a `:` was written and what follows it is not a dialable port — the case that
    /// must not silently become [`DEFAULT_PORT`] for a caller that can refuse.
    ///
    /// **An EMPTY port counts.** `http://192.0.2.10:` is a truncated write or a half-finished hand
    /// edit, not a request for the default, and reading it as one is exactly the "dial a port
    /// nobody wrote down" outcome [`dial_port`] exists to prevent. RFC 3986 would let an empty port
    /// mean the default; this is a server origin parser reading a file that can be corrupt, and the
    /// two want opposite answers.
    port_bad: bool,
    path: &'a str,
}

impl<'a> Parts<'a> {
    fn of(url: &'a str) -> Parts<'a> {
        let (scheme, scheme_known, rest) = match url.split_once("://") {
            Some(("http", r)) => (Scheme::Http, true, r),
            Some(("https", r)) => (Scheme::Https, true, r),
            // A scheme we do not speak. The authority is still readable, so `split` can go on;
            // `parse` refuses on `scheme_known`.
            Some((_, r)) => (Scheme::Http, false, r),
            None => (Scheme::Http, true, url),
        };
        // The authority ends at the first `/` — everything from there is the path. A `?` with no
        // `/` before it is not a shape any URL this app builds takes, and treating it as part of
        // the host would be no worse than treating it as a path.
        let (auth, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        // A bracketed v6 literal carries its own colons, so the port separator is the one AFTER
        // the closing bracket. `probe` used to carry its own copy of this reading, which returned
        // the BRACKETED spelling — right for an authority, wrong for the resolver node this
        // produces, and precisely the confusion the module doc's bracket rule exists to end.
        let (host, port_txt) = match auth.strip_prefix('[').and_then(|r| r.split_once(']')) {
            Some((h, after)) => (h, after.strip_prefix(':')),
            None => match auth.split_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (auth, None),
            },
        };
        // `dial_port`, not a bare `parse::<i32>()`: this is the same narrowing every advertised
        // port in this layer goes through, and it is what stops `4294999696` from wrapping to a
        // plausible-looking 32400.
        let port = port_txt
            .and_then(|t| t.parse::<i64>().ok())
            .and_then(dial_port);
        Parts {
            scheme,
            scheme_known,
            host,
            port,
            port_bad: port_txt.is_some() && port.is_none(),
            path,
        }
    }
}

/// **A DNS shortcut for one origin: dial this literal instead of resolving [`Origin::host`].**
/// It never validates anything — TLS still checks the certificate against the hostname, which
/// stays in the URL and in SNI. libcurl is merely told the answer DNS would have given
/// (`CURLOPT_RESOLVE`), so no lookup happens at all.
///
/// **No stored record builds one any more.** The pinned server-hostname path went with the wire
/// layer (#166). What builds one now is [`ResolvePin::new`], from the answer the SYSTEM resolver
/// gives for a name at the moment a TLS request needs it: the pin is the shape `CURLOPT_RESOLVE`
/// takes, and handing libcurl the address is what keeps a set whose c-ares cannot reach its
/// loopback resolver able to fetch from a public name at all. [`ResolvePin::for_test`] is the
/// transport tests' constructor, which proves a name reached the wire through the pin and not
/// through DNS. Everything below the constructors is the entry syntax libcurl parses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvePin {
    host: String,
    port: i32,
    addr: std::net::IpAddr,
}

/// `CURLOPT_RESOLVE` learned bracketed IPv6 addresses in 7.57.0 (`0x073900`). Below it, the entry
/// parser is `sscanf("%255[^:]:%d:%255s")` and takes the bare literal — verified in the 7.53.1
/// source the development television runs.
pub const CURL_RESOLVE_BRACKETS_SINCE: u32 = 0x07_39_00;

impl ResolvePin {
    /// A pin for a host no zone would ever answer for — the loopback tests' way of proving that a
    /// name reached the wire through the pin and not through DNS.
    #[cfg(test)]
    pub(crate) fn for_test(host: &str, port: i32, addr: std::net::IpAddr) -> ResolvePin {
        ResolvePin {
            host: host.to_owned(),
            port,
            addr,
        }
    }

    /// A pin from an answer somebody else's resolver gave: the host and port a URL named, and the
    /// address the SYSTEM resolver (`getaddrinfo`) returned for them. See
    /// [`crate::net::resolve::system_entry`], its one constructor.
    pub(crate) fn new(host: &str, port: i32, addr: std::net::IpAddr) -> ResolvePin {
        ResolvePin {
            host: host.to_owned(),
            port,
            addr,
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn port(&self) -> i32 {
        self.port
    }
    pub fn addr(&self) -> std::net::IpAddr {
        self.addr
    }

    /// The `CURLOPT_RESOLVE` list entry — `host:port:address`, the v6 address bracketed only on a
    /// libcurl that parses brackets (see [`CURL_RESOLVE_BRACKETS_SINCE`]).
    pub fn entry(&self, curl_version_num: u32) -> String {
        match self.addr {
            std::net::IpAddr::V4(a) => format!("{}:{}:{a}", self.host, self.port),
            std::net::IpAddr::V6(a) if curl_version_num >= CURL_RESOLVE_BRACKETS_SINCE => {
                format!("{}:{}:[{a}]", self.host, self.port)
            }
            std::net::IpAddr::V6(a) => format!("{}:{}:{a}", self.host, self.port),
        }
    }

    /// `"v4"` or `"v6"` — the only thing about a pin the event log says. The host is a dashed
    /// LAN address in disguise and the address is that address; neither belongs in the file
    /// users paste into issues (the scrubber catches the bare address, not the label).
    pub fn family(&self) -> &'static str {
        if self.addr.is_ipv6() {
            "v6"
        } else {
            "v4"
        }
    }

    /// Host and address, for a test's eyes. Never logged — see [`ResolvePin::family`].
    pub fn log_form(&self) -> String {
        format!("{} -> {}", self.host, self.addr)
    }
}

/// Strip the brackets a URL authority puts around a v6 literal, if they are there.
fn unbracket(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|r| r.strip_suffix(']'))
        .unwrap_or(host)
}

/// Is this bare host a v6 literal — i.e. does it need bracketing before it can carry a port?
/// A colon cannot appear in a hostname or in a dotted quad, so one colon is the whole test.
fn is_v6_literal(host: &str) -> bool {
    host.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T1: the store-policy trigger makes a developer build `HttpsOnly`, and nothing can loosen a
    /// store build.
    #[test]
    fn the_store_policy_trigger_only_tightens() {
        assert_eq!(CredentialPolicy::of_build(true, false), CredentialPolicy::AllowPlaintext);
        assert_eq!(CredentialPolicy::of_build(true, true), CredentialPolicy::HttpsOnly);
        assert_eq!(CredentialPolicy::of_build(false, false), CredentialPolicy::HttpsOnly);
        assert_eq!(CredentialPolicy::of_build(false, true), CredentialPolicy::HttpsOnly);
    }

    /// `parse_connection` falls back to the connection's advertised port for a portless custom URL,
    /// keeps a port the URL DID write, and still refuses a written-but-garbage one. This is the
    /// contract that stops a custom `https://host` (served on 443) from being dialled on 32400.
    #[test]
    fn parse_connection_takes_the_advertised_port_only_when_the_uri_omits_one() {
        // portless custom URL → the advertised 443, not the 32400 server default
        let o = Origin::parse_connection("https://media.example.com", 443).unwrap();
        assert_eq!(
            (o.scheme(), o.host(), o.port()),
            (Scheme::Https, "media.example.com", 443)
        );
        assert_eq!(o.base(), "https://media.example.com:443");

        // a URL that spells its port keeps it, ignoring the advertised fallback
        let o = Origin::parse_connection("https://1-2-3-4.h4sh.example.com:32400", 443).unwrap();
        assert_eq!(o.port(), 32400);

        // an empty advertised port is not a port, fall through to the default rather than 0
        let o = Origin::parse_connection("https://media.example.com", 0).unwrap();
        assert_eq!(o.port(), DEFAULT_PORT);

        // a written-but-garbage port is still refused (the `port_bad` guard `parse` also honours)
        assert!(Origin::parse_connection("https://media.example.com:", 443).is_none());
        assert!(Origin::parse_connection("ftp://media.example.com", 443).is_none());
    }

    /// A server behind a reverse-proxy subpath (`https://host/jellyfin`, what AIOStreams and a
    /// `location /jellyfin` proxy produce) keeps the prefix in the origin, so every URL this app
    /// builds carries it. The prefix is normalised once here and then never re-read, and a path it
    /// cannot mean (a query, a fragment, a trailing slash) is cut rather than concatenated.
    #[test]
    fn a_subpath_origin_keeps_its_prefix_and_every_url_built_on_it_carries_it() {
        let o = Origin::parse("https://media.example.com/jellyfin").unwrap();
        assert_eq!((o.host(), o.port(), o.path()), ("media.example.com", DEFAULT_PORT, "/jellyfin"));
        assert_eq!(o.base(), "https://media.example.com:32400/jellyfin");
        assert_eq!(format!("{}/System/Info/Public", o.base()), "https://media.example.com:32400/jellyfin/System/Info/Public");

        // A trailing slash is one slash too many, a query is not part of an address, and the
        // root path is no prefix at all.
        assert_eq!(Origin::parse("https://h.example/jellyfin/").unwrap().path(), "/jellyfin");
        assert_eq!(Origin::parse("https://h.example/jellyfin?x=1").unwrap().path(), "/jellyfin");
        assert_eq!(Origin::parse("https://h.example/jellyfin#frag").unwrap().path(), "/jellyfin");
        assert_eq!(Origin::parse("https://h.example/").unwrap().path(), "");
        assert_eq!(Origin::parse("https://h.example").unwrap().path(), "");
        assert_eq!(Origin::parse("https://h.example//").unwrap().path(), "");

        // The round trip the session file relies on: `base()` parses back to the same origin.
        let stored = o.base();
        let back = Origin::parse(&stored).unwrap();
        assert_eq!(back, o);
        assert_eq!(back.base(), stored);

        // An origin built from parts (the pre-origin fallbacks) carries no prefix.
        assert_eq!(Origin::new(Scheme::Http, "192.0.2.10", 32400).base(), "http://192.0.2.10:32400");

        // The event log stays pathless, so the same host does not read as two servers in it.
        assert_eq!(o.log_form(), "https://media.example.com:32400");
    }

    /// **The bracket invariant, as a round trip.** `host()` is the resolver's node and is bare;
    /// `authority()` is URL serialization and is bracketed; `base()` reproduces the input exactly.
    ///
    /// Without this the failure is silent in the worst direction: every URL the app *builds* keeps
    /// looking correct while `getaddrinfo` is handed `[::1]` and quietly resolves nothing.
    #[test]
    fn a_v6_origin_is_bare_for_the_resolver_and_bracketed_for_a_url() {
        let o = Origin::parse("http://[::1]:32400").expect("a bracketed v6 origin parses");
        assert_eq!(o.host(), "::1", "the getaddrinfo node is NEVER bracketed");
        assert_eq!(
            o.authority(),
            "[::1]:32400",
            "…and a URL authority always is"
        );
        assert_eq!(
            o.base(),
            "http://[::1]:32400",
            "so the round trip is byte-identical"
        );
        assert_eq!(o.port(), 32400);

        // and the same holds for an origin built from parts, whichever spelling the caller has
        assert_eq!(
            Origin::http("[2001:db8::1]", 32400),
            Origin::http("2001:db8::1", 32400)
        );
        assert_eq!(
            Origin::http("2001:db8::1", 32400).authority(),
            "[2001:db8::1]:32400"
        );
        assert_eq!(
            Origin::http("2001:db8::1", 32400).base(),
            "http://[2001:db8::1]:32400"
        );
    }

    /// A plaintext v4 origin is the legacy case, and it must serialize to exactly the bytes it
    /// always has — no brackets, no default port appearing from nowhere.
    #[test]
    fn a_v4_origin_round_trips_unchanged() {
        let o = Origin::parse("http://192.0.2.10:32400").expect("parses");
        assert_eq!(
            (o.scheme(), o.host(), o.port()),
            (Scheme::Http, "192.0.2.10", 32400)
        );
        assert_eq!(o.authority(), "192.0.2.10:32400");
        assert_eq!(o.base(), "http://192.0.2.10:32400");
        assert!(!o.is_tls());
    }

    /// **The whole reason this type is parsed and not assembled**: an https origin
    /// keeps the NAME, which is what the certificate is issued for. Rebuilding it from the dotted
    /// quad behind that name gives a URL that connects and fails validation.
    #[test]
    fn an_https_origin_keeps_the_name_tls_validates_against() {
        let o = Origin::parse("https://203-0-113-9.h4sh.example.com:31234").expect("parses");
        assert_eq!(o.scheme(), Scheme::Https);
        assert!(o.is_tls());
        assert_eq!(o.host(), "203-0-113-9.h4sh.example.com");
        assert_eq!(o.base(), "https://203-0-113-9.h4sh.example.com:31234");
    }

    /// The defaults, each one a behaviour `StreamUrl::parse` has always had and must keep.
    #[test]
    fn a_missing_scheme_is_http_and_a_missing_port_is_the_server_default() {
        let o = Origin::parse("192.0.2.10").expect("a bare host is an origin");
        assert_eq!(
            (o.scheme(), o.host(), o.port()),
            (Scheme::Http, "192.0.2.10", DEFAULT_PORT)
        );
        assert_eq!(
            Origin::parse("https://nas.example.com").unwrap().port(),
            DEFAULT_PORT
        );
    }

    /// A path is not part of an origin — `base()` never grows one, whatever came in.
    #[test]
    fn a_resource_url_is_split_into_a_pathless_origin_and_its_path() {
        // A RESOURCE URL (an endpoint, a segment) is read with `split`, and `split`'s origin is
        // pathless: the path comes back separately, so `base() + path` rebuilds the URL once.
        let (origin, path) = split("http://192.0.2.10:32400/library/sections?x=1");
        assert_eq!(origin.base(), "http://192.0.2.10:32400");
        assert_eq!(path, "/library/sections?x=1");
        assert_eq!(format!("{}{}", origin.base(), path), "http://192.0.2.10:32400/library/sections?x=1");

        // A SERVER ADDRESS (what the owner types, what the session file stores) is read with
        // `parse`, and it keeps the prefix. The two readings differ on purpose: one describes a
        // request, the other a server.
        let server = Origin::parse("http://192.0.2.10:32400/jellyfin").unwrap();
        assert_eq!(server.path(), "/jellyfin");
        assert_eq!(server.base(), "http://192.0.2.10:32400/jellyfin");
    }

    /// What [`Origin::parse`] refuses. Each of these has a caller that would otherwise dial
    /// something nobody named.
    #[test]
    fn parse_refuses_what_cannot_be_dialled() {
        assert_eq!(Origin::parse(""), None, "no host at all");
        assert_eq!(Origin::parse("http://"), None);
        assert_eq!(
            Origin::parse("ftp://h:21"),
            None,
            "a scheme this app does not speak"
        );
        // The port narrowing that `dial_port` exists for: the wire and the session file both
        // string-encode numbers, so an out-of-range one is a shape that really arrives — and
        // `4_294_999_696 as i32` is 32400, a port nobody advertised.
        assert_eq!(Origin::parse("http://192.0.2.10:4294999696"), None);
        assert_eq!(Origin::parse("http://192.0.2.10:0"), None);
        assert_eq!(Origin::parse("http://192.0.2.10:70000"), None);
        assert_eq!(Origin::parse("http://192.0.2.10:abc"), None);
        // an EMPTY port is a port that WAS written — a truncated write, not a request for the
        // default. Reading it as 32400 is the same "port nobody wrote down" this list exists for.
        assert_eq!(Origin::parse("http://192.0.2.10:"), None);
        // …while a URL that writes no `:` at all really does mean the default
        assert_eq!(
            Origin::parse("http://192.0.2.10").unwrap().port(),
            DEFAULT_PORT
        );
    }

    /// [`split`] is the TOTAL sibling — its caller has no failure path — so the same inputs that
    /// [`Origin::parse`] refuses still come back as something, with the port defaulted rather than
    /// wrapped.
    #[test]
    fn split_is_total_and_hands_back_the_path() {
        let (o, p) = split("http://192.0.2.10:32400/video/:/transcode/universal/start.mkv?a=1");
        assert_eq!(o.base(), "http://192.0.2.10:32400");
        assert_eq!(p, "/video/:/transcode/universal/start.mkv?a=1");

        assert_eq!(split("192.0.2.10").0.base(), "http://192.0.2.10:32400");
        assert_eq!(
            split("192.0.2.10").1,
            "",
            "no path is an empty path, not a slash"
        );
        assert_eq!(
            split("http://192.0.2.10:70000/x").0.port(),
            DEFAULT_PORT,
            "undialable → the default"
        );
        assert_eq!(
            split("http://192.0.2.10:/x").0.port(),
            DEFAULT_PORT,
            "…and so does an empty one, here"
        );
        assert_eq!(split("http://192.0.2.10:/x").1, "/x");
        assert_eq!(
            split("https://[2001:db8::1]:8443/y").0.base(),
            "https://[2001:db8::1]:8443"
        );
        assert_eq!(split("https://[2001:db8::1]:8443/y").1, "/y");
    }

    /// **The event log's spelling**: unchanged for the plaintext origins it has always carried,
    /// and legible the moment a scheme is worth saying. Both halves matter — see [`Origin::log_form`].
    #[test]
    fn the_log_form_is_the_bare_authority_for_http_and_the_whole_url_for_anything_else() {
        assert_eq!(
            Origin::http("192.0.2.10", 32400).log_form(),
            "192.0.2.10:32400",
            "byte-identical to the old line"
        );
        assert_eq!(
            Origin::parse("https://nas.h4sh.example.com:32400")
                .unwrap()
                .log_form(),
            "https://nas.h4sh.example.com:32400"
        );
        // a v6 literal is bracketed either way — it is a URL authority, not a resolver node
        assert_eq!(
            Origin::http("2001:db8::1", 32400).log_form(),
            "[2001:db8::1]:32400"
        );
    }

    /// [`url_host`] is the borrowed reading [`crate::net`]'s name policy uses, and it must give the
    /// URL's own host, the NAME a certificate validates, not the address behind it.
    #[test]
    fn url_host_reads_the_urls_own_host_without_scheme_or_port() {
        assert_eq!(url_host("http://203.0.113.9:31234"), "203.0.113.9");
        assert_eq!(
            url_host("https://media.example.internal:31234"),
            "media.example.internal"
        );
        assert_eq!(
            url_host("http://[2001:db8::1]:32400"),
            "2001:db8::1",
            "the port is not a v6 group"
        );
        assert_eq!(
            url_host("https://203-0-113-9.h4sh2.example.com:31234"),
            "203-0-113-9.h4sh2.example.com"
        );
    }

    /// **A provider's URL that names no port means 443/80, never the Jellyfin legacy default.**
    /// The measured defect: the *Edit images* picker read `https://image.tmdb.org/t/p/...` through
    /// [`split`], got [`DEFAULT_PORT`] (32400) and timed out on every tile while the set's own
    /// shell answered the same URL in a quarter of a second on 443.
    #[test]
    fn an_external_url_takes_the_schemes_port_and_a_jellyfin_origin_keeps_32400() {
        let (https, path) = split_external("https://img.example/t/p/w300/a.jpg");
        assert_eq!((https.port(), path), (443, "/t/p/w300/a.jpg"));
        assert_eq!(split_external("http://img.example/a.jpg").0.port(), 80);
        assert_eq!(
            split_external("https://img.example:8443/a.jpg").0.port(),
            8443,
            "a written port is kept"
        );
        assert_eq!(
            split("https://jellyfin.example/a.jpg").0.port(),
            DEFAULT_PORT,
            "the server default is untouched: this is the external reader's rule only"
        );
        // and the pin's key is the same reading: a name resolved for a URL with no port is pinned
        // at 443, because that is the authority the request will carry.
        assert_eq!(url_port("https://img.example/a.jpg"), Some(443));
        assert_eq!(url_port("http://img.example/a.jpg"), Some(80));
        assert_eq!(url_port("https://img.example:8443/a.jpg"), Some(8443));
        assert_eq!(url_port("https://img.example:/a.jpg"), None, "an empty port is not 443");
    }

    /// The scheme's wire spelling is what `base()` is built from and what a dev trigger writes,
    /// so it is pinned rather than left to a `Debug` derive.
    #[test]
    fn a_scheme_knows_its_wire_spelling_and_whether_it_needs_tls() {
        assert_eq!(
            (Scheme::Http.as_str(), Scheme::Https.as_str()),
            ("http", "https")
        );
        assert!(!Scheme::Http.is_tls() && Scheme::Https.is_tls());
        assert_eq!(
            Scheme::default(),
            Scheme::Http,
            "the scheme this app has always spoken"
        );
        // The ranking and the default are independent, and this is the pair that says so: an
        // origin read out of a file that names no scheme is plaintext, while an origin CHOSEN
        // between is TLS first. Reversing the declarations to make `Ord` agree with `Default`
        // would put the http twin of every candidate ahead of the one a certificate can
        // authenticate.
        assert!(
            Scheme::Https < Scheme::Http,
            "probe RANKS on this order — TLS is the better connection"
        );
    }

    /// `StreamUrl`'s two halves answer two different questions: [`StreamUrl::to_url`] is what a
    /// caller STORES (a URL string) and [`StreamUrl::host`] is what `crate::stream` DIALS. The
    /// engine really does round-trip the stored string through [`StreamUrl::parse`], so that trip
    /// is graded rather than assumed — and the `to_url` bytes are pinned, because a change there
    /// is a change to every playback URL in the app.
    #[test]
    fn a_stream_url_round_trips_through_the_string_route_stores() {
        let su = StreamUrl {
            origin: Origin::http("10.0.0.1", 32400),
            path: "/library/parts/9?api_key=t".into(),
        };
        assert_eq!(
            su.to_url(),
            "http://10.0.0.1:32400/library/parts/9?api_key=t"
        );

        let back = StreamUrl::parse(&su.to_url());
        assert_eq!((back.host(), back.port()), ("10.0.0.1", 32400));
        assert_eq!(back.path, su.path);
        assert_eq!(back.to_url(), su.to_url());
    }

    /// The two shapes `StreamUrl` could not previously express. Nothing calls it with either yet —
    /// they are here so the transport lane inherits a splitter that is already right, and so the
    /// v6 case cannot regress to the old reading, which took `[` as the entire host.
    #[test]
    fn a_stream_url_understands_https_and_a_bracketed_v6_literal() {
        let s = StreamUrl::parse("https://nas.h4sh.example.com:32400/video/x?a=1");
        assert!(s.origin.is_tls());
        assert_eq!(
            (s.host(), s.port(), s.path.as_str()),
            ("nas.h4sh.example.com", 32400, "/video/x?a=1")
        );
        assert_eq!(s.to_url(), "https://nas.h4sh.example.com:32400/video/x?a=1");

        let v6 = StreamUrl::parse("http://[2001:db8::1]:32400/p");
        assert_eq!(
            v6.host(),
            "2001:db8::1",
            "the resolver never sees the brackets"
        );
        assert_eq!(
            v6.to_url(),
            "http://[2001:db8::1]:32400/p",
            "…and the URL always carries them"
        );
    }

    /// The defaults `player::engine::parse_stream_url` had and this inherited: no scheme means
    /// http, no port means 32400, and no path at all means `/` — a bare host is a request for the
    /// server's root, not for the empty string. The `/tmp/butaca-url` override is written by
    /// hand, so all three are reachable.
    #[test]
    fn a_stream_url_keeps_the_defaults_the_override_trigger_relies_on() {
        let bare = StreamUrl::parse("192.0.2.10");
        assert_eq!(
            (bare.host(), bare.port(), bare.path.as_str()),
            ("192.0.2.10", 32400, "/")
        );
        assert_eq!(StreamUrl::parse("192.0.2.10/x").port(), 32400);
        assert_eq!(
            StreamUrl::parse("http://192.0.2.10:8020/f.mkv").port(),
            8020
        );
    }

}
