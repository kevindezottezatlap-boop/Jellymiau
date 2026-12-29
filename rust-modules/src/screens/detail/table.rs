//! **The detail page's linked facts**: who made the title, what it is and who produced it, as rows of
//! chips, plus the full-width row of tags.
//!
//! Two bands, one grammar (key, then chips) and one rule: **a chip is a link**. The FACTS band sits
//! in the copy column under the synopsis - director, writers, genres and studios, a row each with
//! the values in one column (issue #694) - and the TAGS row spans the page under the poster. A
//! director opens the person page, and a genre, a studio or a tag opens the grid of everything that
//! shares it, by the server's own id.
//!
//! A value the server sent without an id has nowhere to go, so it is drawn and takes no stop: a
//! control that does nothing is worse than a word.
use std::ffi::CString;
use super::*;
use crate::collection::CollectionRef;
use crate::screens::registry::ContentArg;

/// `padding: 14px 0` on the reference's row, plus the rule's own weight.
const ROW_PAD_Y: f32 = 16.0;
/// A chip's height: the couch floor's 24 (`CAPTION`) with `padding: 8px` above and below.
const CHIP_H: f32 = 42.0;
/// `padding: 0 18px` inside a chip.
const CHIP_PAD_X: f32 = 18.0;
/// `gap: 12px` between chips.
const CHIP_GAP: f32 = 12.0;
/// `border-radius: 12px` on a chip.
const CHIP_RAD: f32 = 12.0;
/// Between a key and its first chip: past the band's widest key in the facts, past its own in the tags.
const FACT_KEY_GAP: f32 = 20.0;
/// Between two lines of the facts band: the focused chip's ring and zoom have to fit in it.
const LINE_GAP: f32 = 18.0;

const DIRECTORS_MAX: usize = 2;
const WRITERS_MAX: usize = 4;
const GENRES_MAX: usize = 3;
const STUDIOS_MAX: usize = 3;
/// The tags' own element range, the free slot between `extras` and the facts.
const TAGS_MAX: usize = (GENRE_ELEM_BASE - TAG_ELEM_BASE) as usize;
pub(super) const TAG_ELEM_BASE: u32 = extras::EXTRAS_ELEM_RANGE_END;
/// Elements per kind of fact inside the band's sixteen.
const KIND_SLOTS: u32 = 4;
const DIRECTOR_ELEM_BASE: u32 = GENRE_ELEM_BASE + KIND_SLOTS;
const WRITER_ELEM_BASE: u32 = DIRECTOR_ELEM_BASE + KIND_SLOTS;
const STUDIO_ELEM_BASE: u32 = WRITER_ELEM_BASE + KIND_SLOTS;
const LINK_ELEM_END: u32 = STUDIO_ELEM_BASE + KIND_SLOTS;
const _: () = assert!(GENRES_MAX as u32 <= KIND_SLOTS && DIRECTORS_MAX as u32 <= KIND_SLOTS
    && WRITERS_MAX as u32 <= KIND_SLOTS && STUDIOS_MAX as u32 <= KIND_SLOTS);
const _: () = assert!(LINK_ELEM_END <= guest_stars::GUEST_STARS_ELEM_RANGE_START);

/// The facts band's focus group, and the tags row's.
pub(super) const FACTS_GROUP: GroupId = GroupId(8);
pub(super) const TAGS_GROUP: GroupId = GroupId(12);

/// Whether an element is one of this module's chips.
pub(super) fn is_link(elem: u32) -> bool {
    (TAG_ELEM_BASE..LINK_ELEM_END).contains(&elem)
}

pub(super) fn group_of(elem: u32) -> GroupId {
    if elem < GENRE_ELEM_BASE { TAGS_GROUP } else { FACTS_GROUP }
}

pub(super) struct Chip {
    /// The focus/hit element, for a chip that GOES somewhere. `None` is a value without an id.
    pub(super) elem: Option<u32>,
    pub(super) label: CString,
    pub(super) rect: Rect,
}

/// One visual line of chips, placed in PAGE coordinates (the caller adds the scroll).
#[derive(Default)]
pub(super) struct Line {
    pub(super) keys: Vec<(CString, Rect)>,
    pub(super) chips: Vec<Chip>,
}

/// Both bands of one item, laid out: built with the page's cached layout and read by the paint, the
/// focus groups, the walk and the pointer's stops, so none of them can disagree about a chip.
#[derive(Default)]
pub(super) struct Links {
    pub(super) facts: Vec<Line>,
    pub(super) tags: Option<Line>,
}

impl Links {
    pub(super) fn of(d: &Detail, facts_y: f32, tags_y: f32, measure: &dyn crate::ui::machine::Measure) -> Self {
        Self { facts: facts(d, facts_y, measure), tags: tags(d, tags_y, measure) }
    }

    fn lines(&self) -> impl DoubleEndedIterator<Item = &Line> {
        self.facts.iter().chain(self.tags.as_ref())
    }

    pub(super) fn chip(&self, elem: u32) -> Option<&Chip> {
        self.lines().flat_map(|l| &l.chips).find(|c| c.elem == Some(elem))
    }

    /// Every chip that takes a stop, in reading order.
    pub(super) fn stops(&self) -> impl Iterator<Item = u32> + '_ {
        self.lines().flat_map(|l| &l.chips).filter_map(|c| c.elem)
    }

    /// The first link of the first line: what DOWN lands on from the action row of a page with no shelf.
    pub(super) fn first(&self) -> Option<u32> {
        self.stops().next()
    }

    /// The first link of the last line: what UP lands on from the shelf below.
    pub(super) fn last_line_head(&self) -> Option<u32> {
        self.lines().rev().find_map(Line::head)
    }

    /// One arrow inside the bands: along a line, or to the nearest chip of the next line. `None`
    /// off either end, where the group's own edge rule answers.
    pub(super) fn step(&self, elem: u32, dir: Dir) -> Option<u32> {
        let lines: Vec<&Line> = self.lines().filter(|l| l.head().is_some()).collect();
        let row = lines.iter().position(|l| l.chips.iter().any(|c| c.elem == Some(elem)))?;
        let stops: Vec<&Chip> = lines[row].chips.iter().filter(|c| c.elem.is_some()).collect();
        let col = stops.iter().position(|c| c.elem == Some(elem))?;
        match dir {
            Dir::Left => stops.get(col.checked_sub(1)?)?.elem,
            Dir::Right => stops.get(col + 1)?.elem,
            Dir::Up => lines.get(row.checked_sub(1)?)?.nearest(stops[col].rect.x),
            Dir::Down => lines.get(row + 1)?.nearest(stops[col].rect.x),
        }
    }

    /// A group's rectangle and how many links it holds.
    pub(super) fn extent(&self, group: GroupId) -> Option<(Rect, usize)> {
        let mut out: Option<(Rect, usize)> = None;
        for chip in self.lines().flat_map(|l| &l.chips) {
            if !chip.elem.is_some_and(|e| group_of(e) == group) { continue; }
            let r = chip.rect;
            out = Some(match out {
                None => (r, 1),
                Some((a, n)) => {
                    let (x, y) = (a.x.min(r.x), a.y.min(r.y));
                    (Rect::new(x, y, (a.x + a.w).max(r.x + r.w) - x, (a.y + a.h).max(r.y + r.h) - y), n + 1)
                }
            });
        }
        out
    }
}

impl Line {
    fn head(&self) -> Option<u32> {
        self.chips.iter().find_map(|c| c.elem)
    }

    /// By the LEADING edge, which the rows share: by its centre, a long first value would lead to the
    /// second one of the next row.
    fn nearest(&self, x: f32) -> Option<u32> {
        self.chips
            .iter()
            .filter(|c| c.elem.is_some())
            .min_by(|a, b| (a.rect.x - x).abs().total_cmp(&(b.rect.x - x).abs()))
            .and_then(|c| c.elem)
    }
}

/// The credits holding one job, in billing order. A person with two jobs carries both words in
/// `role`, so this is a containment test and the same name can stand in both fields.
fn credits<'a>(d: &'a Detail, job: &'a str) -> impl Iterator<Item = &'a crate::metadata::Cast> {
    d.crew.iter().filter(move |c| !c.tag.is_empty() && c.role.split(", ").any(|r| r == job))
}

/// Whether the facts band has anything to say.
pub(super) fn has_facts(d: &Detail) -> bool {
    !d.genres.is_empty() || !d.studios.is_empty()
        || credits(d, "Director").chain(credits(d, "Writer")).next().is_some()
}

fn facts(d: &Detail, top: f32, measure: &dyn crate::ui::machine::Measure) -> Vec<Line> {
    use crate::i18n::msg;
    let people = |job: &'static str, base: u32, max: usize| -> Vec<(Option<u32>, String)> {
        credits(d, job).take(max).enumerate()
            .map(|(i, c)| ((!c.person_key().is_empty()).then_some(base + i as u32), c.tag.clone()))
            .collect()
    };
    let linked = |ids: &[String], i: usize, base: u32| {
        ids.get(i).filter(|id| !id.is_empty()).map(|_| base + i as u32)
    };
    // A show's writers are the people who created it, which is the word the page has always used.
    let writers = if d.is_show { msg::browse_detail_created_by() } else { msg::browse_detail_written_by() };
    let genres = d.genres.iter().take(GENRES_MAX).enumerate()
        .map(|(i, g)| (linked(&d.genre_ids, i, GENRE_ELEM_BASE), crate::metadata::localized_genre(g)))
        .collect::<Vec<_>>();
    let studios = d.studios.iter().take(STUDIOS_MAX).enumerate()
        .map(|(i, s)| (linked(&d.studio_ids, i, STUDIO_ELEM_BASE), s.clone()))
        .collect::<Vec<_>>();
    let rows: Vec<(CString, Vec<(Option<u32>, String)>, bool)> = [
        (msg::browse_detail_directed_by(), people("Director", DIRECTOR_ELEM_BASE, DIRECTORS_MAX), true),
        (writers, people("Writer", WRITER_ELEM_BASE, WRITERS_MAX), true),
        (msg::browse_library_genres(), genres, true),
        (msg::browse_detail_studios(), studios, false),
    ].into_iter()
        .filter(|(_, values, _)| !values.is_empty())
        .filter_map(|(key, values, wraps)| Some((CString::new(key).ok()?, values, wraps)))
        .collect();
    let key_w = |key: &CString| measure.width(key, theme::size::CAPTION, false);
    let left = crate::ui::detail_layout::HERO_TEXT_X;
    let right = left + crate::ui::detail_layout::HERO_TEXT_W;
    let values_x = left + rows.iter().map(|(key, ..)| key_w(key)).fold(0.0, f32::max) + FACT_KEY_GAP;
    let mut out: Vec<Line> = Vec::new();
    let mut y = top;
    for (key, values, wraps) in rows {
        let key_rect = Rect::new(left, y, key_w(&key), CHIP_H);
        let mut line = Line { keys: vec![(key, key_rect)], chips: Vec::new() };
        let mut x = values_x;
        for (elem, label) in values {
            let Ok(label) = CString::new(label) else { continue };
            let w = measure.width(&label, theme::size::CAPTION, false) + 2.0 * CHIP_PAD_X;
            if x + w > right && !line.chips.is_empty() {
                // The studios are ONE line: a further one that does not fit is left out.
                if !wraps {
                    continue;
                }
                out.push(std::mem::take(&mut line));
                y += CHIP_H + LINE_GAP;
                x = values_x;
            }
            let w = w.min(right - x);
            line.chips.push(Chip { elem, label, rect: Rect::new(x, y, w, CHIP_H) });
            x += w + CHIP_GAP;
        }
        if !line.chips.is_empty() {
            out.push(line);
            y += CHIP_H + LINE_GAP;
        }
    }
    out
}

/// The facts band's height, for the hero's chain. `0` when the item states none of it.
pub(super) fn facts_h(d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
    facts(d, 0.0, measure).last().and_then(|l| l.chips.first()).map_or(0.0, |c| c.rect.y + c.rect.h)
}

/// The tags, on ONE line across the page: the ones that fit, in the server's order.
fn tags(d: &Detail, top: f32, measure: &dyn crate::ui::machine::Measure) -> Option<Line> {
    let key = CString::new(crate::i18n::msg::browse_detail_tags()).ok()?;
    let left = crate::ui::consts::MARGIN_X;
    let right = crate::ui::consts::SCR_W - crate::ui::consts::MARGIN_X;
    let y = top + ROW_PAD_Y;
    let key_w = measure.width(&key, theme::size::CAPTION, false);
    let mut line = Line { keys: vec![(key, Rect::new(left, y, key_w, CHIP_H))], chips: Vec::new() };
    let mut x = left + key_w + FACT_KEY_GAP;
    for (i, tag) in d.tags.iter().take(TAGS_MAX).enumerate() {
        let Ok(label) = CString::new(tag.as_str()) else { continue };
        let w = measure.width(&label, theme::size::CAPTION, false) + 2.0 * CHIP_PAD_X;
        if x + w > right {
            // A long one is skipped rather than ending the row: a shorter one after it may fit.
            continue;
        }
        line.chips.push(Chip { elem: Some(TAG_ELEM_BASE + i as u32), label, rect: Rect::new(x, y, w, CHIP_H) });
        x += w + CHIP_GAP;
    }
    (!line.chips.is_empty()).then_some(line)
}

/// The tags row's height, air included. `0` when the item has none, and then nothing moves.
pub(super) fn tags_h(d: &Detail, measure: &dyn crate::ui::machine::Measure) -> f32 {
    tags(d, 0.0, measure).map_or(0.0, |_| ROW_PAD_Y * 2.0 + CHIP_H)
}

/// **Where a chip goes.** `None` for anything without an id, which took no stop to begin with.
pub(super) fn target(d: &Detail, elem: u32) -> Option<ContentArg> {
    use crate::browse::SecKind;
    let kind = if d.is_show || matches!(d.kind.as_str(), "episode" | "season") { SecKind::Show }
        else if d.kind == "video" { SecKind::Video } else { SecKind::Movie };
    let at = |base: u32| elem.checked_sub(base).map(|i| i as usize);
    let person = |job, base: u32| {
        let c = credits(d, job).nth(at(base)?)?;
        let key = c.person_key();
        (!key.is_empty()).then(|| ContentArg::Person {
            sid: d.sid, key, guid: c.tag_key.clone(), name: c.tag.clone(), thumb: c.thumb.clone(),
        })
    };
    let listing = |tag: &str, id: &str, name: &str| (!id.is_empty())
        .then(|| ContentArg::Collection(CollectionRef::tagged(d.sid, tag, id, kind, name)));
    match elem {
        e if e < TAG_ELEM_BASE || e >= LINK_ELEM_END => None,
        e if e < GENRE_ELEM_BASE => {
            let tag = d.tags.get(at(TAG_ELEM_BASE)?)?;
            listing("tag", &crate::catalog::urlenc_str(tag), tag)
        }
        e if e < DIRECTOR_ELEM_BASE => {
            let i = at(GENRE_ELEM_BASE)?;
            listing("genre", d.genre_ids.get(i)?, &crate::metadata::localized_genre(d.genres.get(i)?))
        }
        e if e < WRITER_ELEM_BASE => person("Director", DIRECTOR_ELEM_BASE),
        e if e < STUDIO_ELEM_BASE => person("Writer", WRITER_ELEM_BASE),
        _ => {
            let i = at(STUDIO_ELEM_BASE)?;
            listing("studio", d.studio_ids.get(i)?, d.studios.get(i)?)
        }
    }
}

/// Paint both bands: each key in the quiet ink, its chips after it.
pub(super) fn draw(p: Painter, links: &Links, focus: Option<u32>) {
    for line in links.lines() {
        for (key, rect) in &line.keys {
            crate::ui::label::Label::new(key.as_ptr(), theme::size::CAPTION, theme::TEXT_SECONDARY)
                .v(crate::ui::label::VAlign::Middle)
                .draw(p, *rect);
        }
        for chip in &line.chips {
            let focused = chip.elem.is_some() && focus == chip.elem;
            // A chip is a LINK, and the reference draws it as a `.cb`: `outline: 3px solid;
            // outline-offset: 3px; transform: scale(1.06)` - the small zoom is the hover effect.
            let r = if focused { chip.rect.scaled(theme::DISC_FOCUS_SCALE) } else { chip.rect };
            p.rrect(r, CHIP_RAD, CHIP_RAD, theme::CHIP_FILL);
            if focused {
                let out = theme::DISC_FOCUS_OFFSET + theme::DISC_FOCUS_W * 0.5;
                p.rring(r.inset(-out), CHIP_RAD + out, theme::DISC_FOCUS_W, theme::control_focus_ring());
            }
            crate::ui::label::Label::new(chip.label.as_ptr(), theme::size::CAPTION, theme::TEXT_PRIMARY)
                .h(crate::ui::label::HAlign::Center)
                .v(crate::ui::label::VAlign::Middle)
                .draw(p, r);
        }
    }
}
