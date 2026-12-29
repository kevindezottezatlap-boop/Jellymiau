use super::*;
#[test]
fn locale_resolution_separates_language_from_formatting() {
    let regional = LocaleContext::resolve(Preference::System, Some("en-GB"), None, None, None);
    assert_eq!(regional.format_locale(), "en-GB");
    assert_eq!(regional.date(2026, 9, 27).as_deref(), Some("27/09/2026"));
    let cx = LocaleContext::resolve(
        Preference::Be,
        Some("es-ES"),
        Some("de-DE"),
        Some("24"),
        None,
    );
    assert_eq!(cx.format_locale(), "de-DE");
    assert_eq!(cx.language(), Language::Be);
    assert_eq!(cx.preference(), Preference::Be);
    assert_eq!(cx.number(12345), "12.345");
    assert_eq!(cx.decimal(45, 1), "4,5");
    assert_eq!(cx.clock(), Clock::H24);
    assert_eq!(cx.date(2026, 9, 27).as_deref(), Some("27.09.2026"));
    assert_eq!(
        LocaleContext::resolve(Preference::System, Some("es_MX"), None, None, None).language(),
        Language::Es
    );
    assert_eq!(
        LocaleContext::resolve(Preference::System, None, None, None, Some("be_BY.UTF-8"))
            .language(),
        Language::Be
    );
    for tag in ["sv-SE", "be-Latn", "zh-TW", "zh-HK", "zh-Hant-TW", "garbage\r\nheader", "C"] {
        assert_eq!(
            LocaleContext::resolve(Preference::System, Some(tag), None, None, None).language(),
            Language::En
        );
    }
}
#[test]
fn plural_rules_follow_the_message_language() {
    let be = LocaleContext::resolve(Preference::Be, None, Some("en-US"), None, None);
    for n in [1, 21, 101] {
        assert_eq!(be.plural(n), PluralCategory::One);
    }
    for n in [2, 3, 4, 22, 103] {
        assert_eq!(be.plural(n), PluralCategory::Few);
    }
    for n in [0, 5, 11, 12, 14, 20, 111] {
        assert_eq!(be.plural(n), PluralCategory::Many);
    }
    let mut fraction = Decimal::from(15);
    fraction.multiply_pow10(-1);
    assert_eq!(be.plural.category_for(&fraction), PluralCategory::Other);
    let es = LocaleContext::resolve(Preference::Es, None, None, None, None);
    assert_eq!(es.plural(1), PluralCategory::One);
    assert_eq!(es.plural(2), PluralCategory::Other);
    assert_eq!(es.plural(1_000_000), PluralCategory::Many);
}

#[test]
fn belarusian_library_count_messages_render_the_reviewed_forms() {
    let locale = LocaleContext::resolve(Preference::Be, None, Some("en-GB"), None, None);
    for (count, expected) in [
        (1, "1 фільм"),
        (2, "2 фільмы"),
        (5, "5 фільмаў"),
        (11, "11 фільмаў"),
        (21, "21 фільм"),
    ] {
        assert_eq!(msg::browse_person_films_in(&locale, count), expected);
    }
}
#[test]
fn settings_replies_are_typed_and_refusals_do_not_look_like_success() {
    let s=parse_reply(r#"{"returnValue":true,"settings":{"localeInfo":{"locales":{"UI":"be_BY","FMT":"es-ES"},"clock":"12"}}}"#).unwrap();
    assert_eq!(s.ui.as_deref(), Some("be-BY"));
    assert_eq!(s.fmt.as_deref(), Some("es-ES"));
    assert_eq!(s.clock.as_deref(), Some("12"));
    for s in [
        "",
        "not json",
        r#"{"returnValue":false}"#,
        r#"{"returnValue":true,"settings":{}}"#,
    ] {
        assert!(parse_reply(s).is_none());
    }
    assert!(normalize("es-ES\r\nX-Test: injected").is_none());
    assert!(normalize("POSIX").is_none());
}
#[test]
fn all_catalog_glyphs_exist_in_both_shipped_text_faces() {
    // Chinese, Japanese and Korean are drawn by the shared fallback, which both weights reach.
    let cjk = crate::fontcov::shipped("appfont-cjk.ttf").as_ref().unwrap();
    for name in ["appfont.ttf", "appfont-bold.ttf"] {
        let cov = crate::fontcov::shipped(name).as_ref().unwrap();
        for s in msg::CORPUS.iter().copied().chain(["ІіЎўЁё’"]) {
            for ch in s.chars().filter(|c| !c.is_control()) {
                assert!(
                    cov.contains(ch as u32) || cjk.contains(ch as u32),
                    "{name}: missing {ch:?} U+{:04X}",
                    ch as u32
                );
            }
        }
    }
}

#[test]
fn pseudo_locale_exercises_expansion_without_changing_arguments() {
    let mut cx = LocaleContext::resolve(Preference::En, None, None, None, None);
    cx.language = Language::Pseudo;
    let text = msg::core_shared_by_in(&cx, "name {literal}");
    assert!(text.starts_with("[!! "));
    assert!(text.contains("name {literal}"));
    assert!(msg::core_system_default_in(&cx).len() > "System default".len());
}

#[test]
fn the_runtime_and_the_catalog_compiler_ship_the_same_languages() {
    let runtime: Vec<_> = Preference::ALL.iter().map(|p| (format!("{p:?}"), p.tag())).collect();
    let compiled: Vec<_> =
        catalog_tests::LANGUAGES.iter().map(|l| (l.0.to_string(), l.1)).collect();
    assert_eq!(runtime, compiled);
}

/// The tags a webOS television reports, each answered in its own language.
#[test]
fn every_shipped_language_is_reached_from_the_televisions_locale() {
    for (tag, want) in [
        ("en-US", Language::En), ("es-ES", Language::Es), ("be-BY", Language::Be),
        ("fr-CA", Language::Fr), ("de-AT", Language::De), ("it-IT", Language::It),
        ("pt-BR", Language::PtBr), ("pt-PT", Language::PtBr), ("nl-NL", Language::Nl),
        ("pl-PL", Language::Pl), ("ru-RU", Language::Ru), ("tr-TR", Language::Tr),
        ("id-ID", Language::Id), ("vi-VN", Language::Vi), ("zh-Hans-CN", Language::ZhHans),
        ("zh-CN", Language::ZhHans), ("ja-JP", Language::Ja), ("ko-KR", Language::Ko),
    ] {
        let cx = LocaleContext::resolve(Preference::System, Some(tag), None, None, None);
        assert_eq!(cx.language(), want, "{tag}");
        assert_eq!(cx.format_locale(), tag, "the region is kept for dates and numbers");
    }
    for &p in Preference::ALL {
        assert_eq!(Preference::from_tag(p.tag()), p);
        assert_eq!(LocaleContext::resolve(p, None, None, None, None).language().tag(), p.tag());
    }
}

/// CLDR's categories as ICU reports them are the ones each catalog is required to spell out.
#[test]
fn every_plural_category_a_language_can_produce_is_in_its_catalog() {
    for (&p, spec) in Preference::ALL.iter().zip(catalog_tests::LANGUAGES) {
        let cx = LocaleContext::resolve(p, None, None, None, None);
        for n in (0..=200).chain([1_000, 1_000_000, 2_000_000]) {
            let category = format!("{:?}", cx.plural(n)).to_lowercase();
            assert!(spec.2.contains(&category.as_str()), "{}: {n} is {category}", p.tag());
        }
    }
}

#[test]
fn turkish_capitals_keep_the_dotted_i() {
    assert_eq!(uppercase_for(Language::Tr, "bitiş ışık"), "BİTİŞ IŞIK");
    assert_eq!(uppercase_for(Language::Id, "bitis"), "BITIS");
}
