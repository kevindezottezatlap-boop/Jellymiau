# Help translate Butaca

Butaca's interface ships in English, Spanish, French, German, Italian, Portuguese (Brazil), Dutch,
Polish, Russian, Belarusian, Turkish, Indonesian, Vietnamese, Chinese (Simplified), Japanese and
Korean. Belarusian uses the official Cyrillic orthography. Help improve a translation or contribute another language through a pull request
at the upstream project page.

## Translate a message

Each language has a directory under `locales/`, named by its BCP-47 tag and split by UI area. English is the
source: each scoped, stable key has a `value`, translator `description`, and optional typed
`args`. The other languages contain the same keys with translated string or plural values.
The compiler combines each language's files; file names organize ownership, not message identity.

```json
{
  "library.results": {
    "value": {"one": "{count} result", "other": "{count} results"},
    "args": {"count": "i64"},
    "description": "Number of results above the library grid"
  }
}
```

Spanish would provide:

```json
{
  "library.results": {
    "one": "{count} resultado",
    "many": "{count} resultados",
    "other": "{count} resultados"
  }
}
```

Keep placeholder names unchanged, but reorder them to suit the language. Translate the complete
phrase. Never translate protocol identifiers, URLs, brand names or server-returned media titles.
Double braces (`{{` and `}}`) render literal braces. A placeholder accepts `str` or `i64`;
integers are formatted with the TV's regional settings. A plural message's `count` selects a
CLDR cardinal category for the UI language. Other arguments must appear in every form; count
may be omitted when the form spells it out. Belarusian needs `one`, `few`, `many`, and `other`;
Spanish needs `one`, `many`, and `other`; English needs `one` and `other`.

Use readable, natural wording. Belarusian switch labels use `Укл.` and `Выкл.`. Preserve the meaning of consent and privacy disclosures exactly.
Third-party license texts stay verbatim. Screenshots of the affected screen help reviewers assess
context and wrapping; do not include tokens, private server addresses or personal media data.

## Check and submit

Run `make check` to validate catalogs and run the host checks. Let it finish before starting
another build in the same checkout: its structure-gate tests temporarily modify source files. Every build rejects duplicate,
missing or unknown keys, invalid placeholders, and incomplete plural forms. The generated
accessors also make unknown message keys and wrong argument types compilation errors. Source
wording can change without renaming its key; change a key only when its meaning changes.

Some slots have a fixed width and line count, and a translation that overflows one ends in `…`.
Host tests measure each shipped language with the TV's own glyph widths and fail when such a line
would not fit. The covered slots are Settings row titles and subtitles, the sign-in failure
read-out, alert answer buttons, the player's More menu, Subtitles panel and subtitle-timing control,
the Library's TYPE menu, and the
collection page's meta line and season marks. When one of these tests fails, shorten
the wording; do not abbreviate it past readability.

Review the affected screens with the desktop simulator. `BUTACA_LOCALE=<tag>`
selects a language for a simulator launch; `BUTACA_FORMAT_LOCALE=de-DE` exercises separate
regional formatting. `BUTACA_LOCALE=qps-ploc` expands and accents text to reveal cramped
layouts. These environment overrides do not operate in the shipping TV build.

Open a pull request describing which language and screens changed, and how you checked the
wording and layout. Translations ship with app releases; the app does not download language packs.
New translations and changes remain subject to language review.

## When an English text changes

The build refuses a missing or unknown key, but a changed English text leaves its translations
saying the old thing. `locales/source-lock.json` records the English value each message was last
translated from, and `ci/check-translations.py` fails while any of them differs. It runs in
`make check` and before a release is tagged.

1. Change the text in `locales/en` and update that key in every other language.
2. Run `python3 ci/check-translations.py --accept`. It refuses while some language still carries its
   old text for a changed message, and names it.
3. If the old translation is still right (a typo fixed in English, say), add
   `--still-right <key>`.

A new or removed message needs step 2 as well.

## Adding a language

Add a catalog directory named by its BCP-47 tag with every source key translated, then add the
language in three places: `LANGUAGES` in `rust-modules/build_support/catalog.rs` (with its CLDR
plural categories), the `languages!` list in `rust-modules/src/i18n/mod.rs` in the same order, and
`Language::parse` beside it. Add launcher metadata under `pkg/resources`. Tests hold the two lists
together, check every character against the bundled fonts, and measure the fixed slots in every
language.

Latin and Cyrillic text is drawn by the interface faces; Chinese, Japanese and Korean fall back to
`appfont-cjk.ttf`, whose Han glyphs are the Korean cut's. Traditional Chinese television locales
read English, not the Simplified catalog. Arabic, Hebrew, Hindi, Bengali, Thai and other scripts
that need shaping or right-to-left layout need renderer work before being offered.

## Runtime behavior

The interface follows the television's own UI language. There is no in-app language setting and no
stored preference: a shipped language uses its catalog, and every other UI language resolves to
English. Because nothing is persisted, signing out, deleting local data or
reinstalling cannot change the language, and changing the set's language needs no app-side step.

At boot, the native Settings Service supplies `localeInfo.locales.UI`, `locales.FMT` and `clock`.
UI resolution is TV UI language, process locale, then English. Unsupported UI languages use
English. Missing formatting settings use the resolved UI language's regional
default. Numeric Gregorian dates and numbers use the formatting locale; playback clocks remain
durations. Locale data and catalogs are bundled, so translating the UI requires no network.

Server requests carry the resolved UI language in the language header. Servers may still return their
own stored language. This preference does not change media audio/subtitle selection or library
sorting. Launcher metadata follows webOS's system language independently of the app override.

Controlled record/replay runs resolve to English, and regional formatting is pinned to
en-US/24-hour in both modes. They do not read live
TV settings or simulator language environment variables. Use ordinary simulator launches for
language screenshots.

## Verification of the initial implementation

On 2026-09-27, the host suite, shipping-feature type check, ARM build, ELF audit and supported
firmware loader matrix passed. Simulator captures covered English, Spanish, Belarusian and the
expanded pseudo-locale across browsing, detail, search, sign-in, language settings, privacy,
contribution and consent screens. In that initial version, long consent actions reflowed and
disclosures remained scrollable at the standard body size. The later design correction uses
concise answer verbs in one measured row and allocates more space to the disclosure.

The installed native debug app on the webOS 4.5 television successfully queried the Settings
Service. Remote-driven language selection remained unchanged during the running session and
persisted across relaunches into Belarusian and Spanish, independently of the TV formatting
locale. Native captures verified Cyrillic text, abbreviated switch values, complete consent
questions, disclosure scrolling and the contribution page. The QR code decoded to the guide URL.
The device preference was restored to System default afterward.

These checks cover localization and UI behavior. They do not replace decoder/playback tests,
and a media server may still return metadata in its own stored language.
