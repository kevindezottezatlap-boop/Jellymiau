//! Immutable per-launch localization. Catalog source is JSON; generated accessors are typed.
use icu_decimal::{input::Decimal, DecimalFormatter};
use icu_locale::Locale;
use icu_plurals::{PluralCategory, PluralRules};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::OnceLock;

macro_rules! languages {
    ($($variant:ident = $tag:literal, $region:literal;)+) => {
        #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
        pub(crate) enum Preference {
            #[default]
            System,
            $($variant,)+
        }
        impl Preference {
            /// Every shipped language, for tests that measure or read each catalog.
            #[cfg(test)]
            pub(crate) const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub(crate) fn from_tag(s: &str) -> Self {
                match s {
                    $($tag => Self::$variant,)+
                    _ => Self::System,
                }
            }
            pub(crate) fn tag(self) -> &'static str {
                match self {
                    Self::System => "system",
                    $(Self::$variant => $tag,)+
                }
            }
        }
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        pub(crate) enum Language {
            $($variant,)+
            /// Generated expanded labels; selectable only by the host simulator.
            #[cfg_attr(not(any(test, feature = "hostsim")), allow(dead_code))]
            Pseudo,
        }
        impl Language {
            /// The catalog's BCP-47 tag, which is also what a server request carries.
            pub(crate) fn tag(self) -> &'static str {
                match self {
                    $(Self::$variant => $tag,)+
                    Self::Pseudo => "en",
                }
            }
            /// The formatting locale when the television names none.
            fn regional(self) -> &'static str {
                match self {
                    $(Self::$variant => $region,)+
                    Self::Pseudo => "en-US",
                }
            }
        }
    };
}
// The same languages, in the same order, as `build_support/catalog.rs`'s `LANGUAGES`; a test
// holds the two together.
languages! {
    En = "en", "en-US";
    Es = "es", "es-ES";
    Be = "be", "be-BY";
    Fr = "fr", "fr-FR";
    De = "de", "de-DE";
    It = "it", "it-IT";
    PtBr = "pt-BR", "pt-BR";
    Nl = "nl", "nl-NL";
    Pl = "pl", "pl-PL";
    Ru = "ru", "ru-RU";
    Tr = "tr", "tr-TR";
    Id = "id", "id-ID";
    Vi = "vi", "vi-VN";
    ZhHans = "zh-Hans", "zh-CN";
    Ja = "ja", "ja-JP";
    Ko = "ko", "ko-KR";
}
impl Serialize for Preference {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.tag())
    }
}
impl<'de> Deserialize<'de> for Preference {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Ok(Self::from_tag(v.as_str().unwrap_or("system")))
    }
}
impl Language {
    /// The catalog a television UI locale reads. A script the catalog is not written in is an
    /// unfamiliar language, so it falls back to English: Traditional Chinese (`zh-Hant`, or a
    /// region that writes it) is not answered in Simplified. Every Portuguese reads the Brazilian
    /// catalog, the only one shipped.
    fn parse(s: &str) -> Self {
        let Ok(l) = s.parse::<Locale>() else {
            return Self::En;
        };
        let script = l.id.script;
        let written_in = |want: &str| script.is_none_or(|s| s.as_str() == want);
        let region = l.id.region;
        let traditional = script.is_none()
            && region.is_some_and(|r| matches!(r.as_str(), "TW" | "HK" | "MO"));
        match l.id.language.as_str() {
            "es" if written_in("Latn") => Self::Es,
            "be" if written_in("Cyrl") => Self::Be,
            "fr" if written_in("Latn") => Self::Fr,
            "de" if written_in("Latn") => Self::De,
            "it" if written_in("Latn") => Self::It,
            "pt" if written_in("Latn") => Self::PtBr,
            "nl" if written_in("Latn") => Self::Nl,
            "pl" if written_in("Latn") => Self::Pl,
            "ru" if written_in("Cyrl") => Self::Ru,
            "tr" if written_in("Latn") => Self::Tr,
            "id" if written_in("Latn") => Self::Id,
            "vi" if written_in("Latn") => Self::Vi,
            "zh" if written_in("Hans") && !traditional => Self::ZhHans,
            "ja" if written_in("Jpan") => Self::Ja,
            "ko" if written_in("Kore") => Self::Ko,
            _ => Self::En,
        }
    }
    /// The language subtag alone: `pt` of `pt-BR`, `zh` of `zh-Hans`.
    fn subtag(self) -> &'static str {
        self.tag().split('-').next().unwrap_or("en")
    }
}
/// `s` in capitals, by the interface language's own rule: Turkish pairs `i` with `İ` and `ı` with
/// `I`, which Unicode's default mapping merges into one letter.
pub(crate) fn uppercase(s: &str) -> String {
    uppercase_for(current().language(), s)
}
fn uppercase_for(language: Language, s: &str) -> String {
    if language == Language::Tr {
        return s.replace('i', "İ").to_uppercase();
    }
    s.to_uppercase()
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Clock {
    Locale,
    H12,
    H24,
}

pub(crate) struct LocaleContext {
    preference: Preference,
    language: Language,
    format_locale: String,
    clock: Clock,
    plural: PluralRules,
    decimal: DecimalFormatter,
    date: icu_datetime::FixedCalendarDateTimeFormatter<
        icu_calendar::Gregorian,
        icu_datetime::fieldsets::YMD,
    >,
}
impl LocaleContext {
    /// Exercise expanded catalogs without changing the process-wide locale or environment.
    #[cfg(test)]
    pub(crate) fn pseudo_for_test() -> Self {
        let mut context = Self::resolve(Preference::En, None, None, None, None);
        context.language = Language::Pseudo;
        context
    }

    pub(crate) fn resolve(
        preference: Preference,
        ui: Option<&str>,
        fmt: Option<&str>,
        clock: Option<&str>,
        env: Option<&str>,
    ) -> Self {
        let selected = if preference == Preference::System {
            ui.and_then(normalize)
                .or_else(|| env.and_then(normalize))
                .unwrap_or_else(|| "en".into())
        } else {
            preference.tag().into()
        };
        let language = Language::parse(&selected);
        let format_locale = fmt
            .and_then(normalize)
            .or_else(|| {
                let selected = selected.parse::<Locale>().ok()?;
                (selected.id.language.as_str() == language.subtag() && selected.id.region.is_some())
                    .then(|| selected.to_string())
            })
            .unwrap_or_else(|| language.regional().into());
        let locale = format_locale.parse::<Locale>().expect("validated locale");
        let decimal = DecimalFormatter::try_new(locale.clone().into(), Default::default())
            .unwrap_or_else(|_| {
                DecimalFormatter::try_new(Default::default(), Default::default())
                    .expect("compiled English number data")
            });
        let date = icu_datetime::FixedCalendarDateTimeFormatter::try_new(
            locale.into(),
            icu_datetime::fieldsets::YMD::short()
                .with_year_style(icu_datetime::options::YearStyle::Full),
        )
        .unwrap_or_else(|_| {
            icu_datetime::FixedCalendarDateTimeFormatter::try_new(
                Default::default(),
                icu_datetime::fieldsets::YMD::short()
                    .with_year_style(icu_datetime::options::YearStyle::Full),
            )
            .expect("compiled English date data")
        });
        let plural =
            PluralRules::try_new_cardinal(language.tag().parse::<Locale>().unwrap().into())
                .expect("compiled catalog plural data");
        Self {
            preference,
            language,
            format_locale,
            clock: match clock {
                Some("12") => Clock::H12,
                Some("24") => Clock::H24,
                _ => Clock::Locale,
            },
            plural,
            decimal,
            date,
        }
    }
    pub(crate) fn preference(&self) -> Preference {
        self.preference
    }
    pub(crate) fn language(&self) -> Language {
        self.language
    }
    pub(crate) fn format_locale(&self) -> &str {
        &self.format_locale
    }
    pub(crate) fn clock(&self) -> Clock {
        self.clock
    }
    pub(crate) fn plural(&self, n: i64) -> PluralCategory {
        self.plural.category_for(n.unsigned_abs())
    }
    pub(crate) fn number(&self, n: i64) -> String {
        self.decimal.format(&Decimal::from(n)).to_string()
    }
    pub(crate) fn decimal(&self, n: i64, scale: i16) -> String {
        let mut d = Decimal::from(n);
        d.multiply_pow10(-scale);
        d.pad_end(-scale);
        self.decimal.format(&d).to_string()
    }
    pub(crate) fn date(&self, year: i32, month: u8, day: u8) -> Option<String> {
        let d = icu_calendar::Date::try_new_gregorian(year, month, day).ok()?;
        Some(self.date.format(&d).to_string())
    }
}
/// Reject control bytes and invalid tags before they can become HTTP headers. POSIX suffixes
/// are only used at this input boundary; callers retain canonical BCP-47 tags.
pub(crate) fn normalize(s: &str) -> Option<String> {
    if !s.is_ascii() || s.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    let base = s.trim().split(['.', '@']).next()?.replace('_', "-");
    if base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let l = base.parse::<Locale>().ok()?;
    (l.id.language.as_str() != "und").then(|| l.to_string())
}
static CURRENT: OnceLock<LocaleContext> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static THREAD_LOCALE: std::cell::Cell<Option<&'static LocaleContext>> = const { std::cell::Cell::new(None) };
}

/// Resolve every catalog accessor on THIS test thread in the expanded pseudo-locale until the
/// guard drops. Tests run in parallel, so the process-wide [`current`] must stay English for every
/// other test; a thread-local override is what lets one test draw a whole screen in `[!! … !!]`.
#[cfg(test)]
pub(crate) fn pseudo_on_this_thread_for_test() -> ThreadLocaleGuard {
    static PSEUDO: OnceLock<LocaleContext> = OnceLock::new();
    let pseudo = PSEUDO.get_or_init(LocaleContext::pseudo_for_test);
    ThreadLocaleGuard(THREAD_LOCALE.with(|slot| slot.replace(Some(pseudo))))
}

/// Resolve every catalog accessor on THIS test thread in one shipped UI language until the guard
/// drops — the pseudo-locale's thread-local door, for tests that measure real translations.
#[cfg(test)]
pub(crate) fn language_on_this_thread_for_test(preference: Preference) -> ThreadLocaleGuard {
    static CONTEXTS: [OnceLock<LocaleContext>; Preference::ALL.len()] =
        [const { OnceLock::new() }; Preference::ALL.len()];
    let at = Preference::ALL.iter().position(|p| *p == preference).unwrap_or(0);
    let cx = CONTEXTS[at]
        .get_or_init(|| LocaleContext::resolve(Preference::ALL[at], None, None, None, None));
    ThreadLocaleGuard(THREAD_LOCALE.with(|slot| slot.replace(Some(cx))))
}

#[cfg(test)]
pub(crate) struct ThreadLocaleGuard(Option<&'static LocaleContext>);

#[cfg(test)]
impl Drop for ThreadLocaleGuard {
    fn drop(&mut self) {
        THREAD_LOCALE.with(|slot| slot.set(self.0));
    }
}

pub(crate) fn current() -> &'static LocaleContext {
    #[cfg(test)]
    {
        if let Some(cx) = THREAD_LOCALE.with(std::cell::Cell::get) {
            return cx;
        }
        CURRENT.get_or_init(|| LocaleContext::resolve(Preference::En, None, None, None, None))
    }
    #[cfg(not(test))]
    {
        CURRENT
            .get()
            .expect("locale initialized before any screen or server request")
    }
}
#[cfg(not(test))]
pub(crate) fn initialize(controlled: bool) {
    // The interface follows the television. There is no stored preference: the only door to a
    // language is the set's own UI locale, and English is what an unfamiliar one resolves to.
    let preference = Preference::System;
    // Record/replay must not depend on the TV or process environment. System resolves to English
    // and formatting is fixed in both modes.
    if controlled {
        let _ = CURRENT.set(LocaleContext::resolve(
            preference,
            Some("en-US"),
            Some("en-US"),
            Some("24"),
            None,
        ));
        return;
    }
    let info = platform_locale();
    let env = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|s| !s.is_empty()));
    let (ui, fmt, clock) = info
        .as_ref()
        .map(|v| (v.ui.as_deref(), v.fmt.as_deref(), v.clock.as_deref()))
        .unwrap_or_default();
    #[cfg(feature = "hostsim")]
    let simulated_format = std::env::var("BUTACA_FORMAT_LOCALE").ok();
    #[cfg(feature = "hostsim")]
    let fmt = simulated_format.as_deref().or(fmt);
    #[allow(unused_mut)]
    let mut cx = LocaleContext::resolve(preference, ui, fmt, clock, env.as_deref());
    #[cfg(feature = "hostsim")]
    if let Ok(forced) = std::env::var("BUTACA_LOCALE") {
        cx = LocaleContext::resolve(
            Preference::from_tag(&forced),
            Some(&forced),
            fmt,
            clock,
            None,
        );
        if forced == "qps-ploc" {
            cx.language = Language::Pseudo;
        }
    }
    crate::log(&format!(
        "locale: source={} preference={} ui={} format={} clock={:?}",
        if info.is_some() {
            "settings"
        } else if env.is_some() {
            "environment"
        } else {
            "fallback"
        },
        cx.preference().tag(),
        cx.language().tag(),
        cx.format_locale(),
        cx.clock()
    ));
    if CURRENT.set(cx).is_err() {
        crate::log("locale: initialization already completed");
    }
}
#[derive(Default)]
struct SystemLocale {
    ui: Option<String>,
    fmt: Option<String>,
    clock: Option<String>,
}
#[cfg(any(test, not(feature = "hostsim")))]
fn parse_reply(raw: &str) -> Option<SystemLocale> {
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    if v["returnValue"].as_bool() != Some(true) {
        return None;
    }
    let info = &v["settings"]["localeInfo"];
    if !info.is_object() {
        return None;
    }
    Some(SystemLocale {
        ui: info["locales"]["UI"].as_str().and_then(normalize),
        fmt: info["locales"]["FMT"].as_str().and_then(normalize),
        clock: info["clock"].as_str().map(str::to_string),
    })
}
#[cfg(all(not(test), not(feature = "hostsim")))]
fn platform_locale() -> Option<SystemLocale> {
    let result = crate::webos::ls2::register()
        .map_err(crate::webos::ls2::Fail::from)
        .and_then(|client| {
            client.call(
                "luna://com.webos.settingsservice/getSystemSettings",
                r#"{"keys":["localeInfo"]}"#,
                std::time::Duration::from_millis(600),
            )
        });
    match result {
        Ok(raw) => {
            let info = parse_reply(&raw);
            if info.is_none() {
                crate::log("locale: settings refused or returned malformed localeInfo");
            }
            info
        }
        Err(_) => {
            crate::log("locale: settings unavailable; using fallback");
            None
        }
    }
}
#[cfg(all(not(test), feature = "hostsim"))]
fn platform_locale() -> Option<SystemLocale> {
    None
}

// Every generated key has str/CStr and explicit-context variants; not every consumer needs all
// four. Keep the allowance on this generated API rather than suppressing handwritten warnings.
#[allow(dead_code)]
pub(crate) mod msg {
    include!(concat!(env!("OUT_DIR"), "/messages.rs"));
}
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../build_support/catalog.rs"]
mod catalog_tests;
#[cfg(test)]
mod tests;
