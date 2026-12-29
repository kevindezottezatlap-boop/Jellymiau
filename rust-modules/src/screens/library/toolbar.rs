//! The library toolbar's controls: icon-only pills in the head band.
use std::ffi::CString;
use super::*;

/// Air between the count and the row's first control.
pub(super) const COUNT_GAP: f32 = 24.0;
/// Every toolbar control is an icon-only pill, square as the control row is tall.
pub(super) const TOOLBAR_BUTTON_W: f32 = super::layout::CHIP_H;

#[cfg(test)]
pub(super) struct Chip {
    pub value: CString,
}

impl LibraryScreen {
    /// **The library's toolbar, Jellyfin's own controls in the mockup's language**: Sort,
    /// Favoritos (when the listing takes filters) and View mode, all icon-only. Géneros went
    /// because it has its own section, Sugerencias is gone, and the paging chevrons went with
    /// the vertical scroll that already pages the grid (owner, 2026-12-16).
    pub(super) fn toolbar_elems(&self) -> &'static [u32] {
        if self.listed.filters() {
            &[SORT, FAVORITES, VIEW_MODE]
        } else {
            &[SORT, VIEW_MODE]
        }
    }

    /// The listing's real total: the library does not page, so the server's total is the count.
    pub(super) fn listed_total<H: LibraryLike>(&self, cx: &Cx<'_, H>) -> i64 {
        H::listing(cx).total().max(0)
    }

    /// The total, in the small print ahead of the row.
    pub(super) fn count_label<H: LibraryLike>(&self, cx: &Cx<'_, H>) -> CString {
        CString::new(format!("{}", self.listed_total(cx))).unwrap_or_default()
    }

    /// The mark each toolbar control wears.
    pub(super) fn control_icon<H: LibraryLike>(&self, elem: u32, cx: &Cx<'_, H>) -> crate::ui::icons::Icon {
        use crate::ui::icons::Icon;
        match elem {
            SORT => Icon::ArrowUpDown,
            FAVORITES => if self.favorites_on(cx) { Icon::HeartFill } else { Icon::Heart },
            VIEW_MODE => match self.view_mode {
                ViewMode::List => Icon::List,
                ViewMode::Illustration => Icon::Image,
                ViewMode::Card => Icon::Square,
                ViewMode::Thumbnail => Icon::LayoutGrid,
            },
            _ => Icon::More,
        }
    }

    /// **Is the Favoritos control on?** The listing's own filter, so it cannot disagree with
    /// what is on screen.
    pub(super) fn favorites_on<H: LibraryLike>(&self, cx: &Cx<'_, H>) -> bool {
        H::listing(cx).favorites()
    }

    /// One control's width: every toolbar control is the same square icon pill.
    pub(super) fn control_width<H: LibraryLike>(&self, _elem: u32, _cx: &Cx<'_, H>) -> f32 {
        TOOLBAR_BUTTON_W
    }

    pub(super) fn view_section<H: LibraryLike>(&self, cx: &Cx<'_, H>) -> Option<usize> {
        let directory = H::directory(cx);
        self.pending.section().filter(|target| Some(target.epoch) == directory.epoch())
            .map(|target| target.index).or_else(|| match self.wanted_kind {
                Some(kind) => directory.preferred(kind), None => directory.current(),
            })
            .filter(|index| *index < directory.sections().len())
    }

    pub(super) fn library_label<H: LibraryLike>(&self, section: usize, cx: &Cx<'_, H>) -> CString {
        let directory = H::directory(cx);
        let value = if let Some(section) = directory.sections().get(section) {
            let owner = section.sid.and_then(|sid| directory.sources().iter().find(|(id, _)| *id == sid))
                .map(|(_, source)| source.handle.as_str()).unwrap_or("");
            if owner.is_empty() { section.row.title.clone() } else { format!("{} {owner}", section.row.title) }
        } else {
            let total = self.view_section(cx).map(|section| directory.favorite_sections_for(section).count()).unwrap_or(0);
            format!("+{}", total.saturating_sub(self.libraries.len().saturating_sub(1)))
        };
        CString::new(value).unwrap_or_default()
    }

    pub(super) fn library_lays<H: LibraryLike>(&self, cx: &Cx<'_, H>) -> Vec<crate::ui::widgets::StripLay> {
        crate::ui::widgets::strip_layout_measured(
            self.libraries.iter().map(|(_, section)| self.library_label(*section, cx).to_string_lossy().into_owned()),
            MARGIN_X + crate::ui::widgets::STRIP_PAD, crate::ui::theme::size::BODY,
            crate::ui::widgets::STRIP_GAP_WIDE, cx.measure)
    }

    /// The Géneros chip's read-out. The chip is no longer drawn (Géneros is a section of its
    /// own); the tests keep reading the pending/committed genre state through the same words.
    #[cfg(test)]
    pub(super) fn toolbar_chip<H: LibraryLike>(&self, elem: u32, cx: &Cx<'_, H>) -> Chip {
        let listing = H::listing(cx);
        let queued = self.pending.grid().filter(|(target, _)| target.matches(listing)).map(|(_, action)| action);
        let value = if elem == SORT {
            let sort = match queued {
                Some(GridAction::Sort { key, .. }) => listing.sorts().iter().find(|sort| &sort.key == key),
                _ => listing.sorts().get(listing.sort_index()),
            };
            sort.map_or(crate::i18n::msg::browse_library_title(), |sort| sort.title.as_str()).to_owned()
        } else {
            let genres: Vec<String> = match queued {
                Some(GridAction::Genre { id }) => id.iter().cloned().collect(),
                _ => listing.genres_on().iter().map(|genre| genre.title.clone()).collect(),
            };
            if genres.is_empty() {
                crate::i18n::msg::browse_library_all().to_owned()
            } else {
                genres.join(", ")
            }
        };
        Chip { value: CString::new(format!(" · {value}")).unwrap_or_default() }
    }

    pub(super) fn toolbar_chip_rect<H: LibraryLike>(&self, elem: u32, cx: &Cx<'_, H>, at: At) -> Rect {
        // The count leads the row, so the controls start after it.
        let count = self.count_label(cx);
        let lead = MARGIN_X + cx.measure.width(&count, crate::ui::theme::size::MICRO, false)
            + COUNT_GAP;
        let x = lead + self.toolbar_elems().iter().take_while(|&&key| key != elem)
            .map(|&key| self.control_width(key, cx) + 16.0).sum::<f32>();
        let (layout, scroll) = match at {
            At::Drawn => (&self.layout, self.scroll.pos),
            At::SpringTarget => (&self.target_layout, self.scroll_target),
        };
        Rect::new(x, CONTENT_TOP + layout.grid_block_top() + super::layout::CHIP_BAND_Y - scroll,
            self.control_width(elem, cx), super::layout::CHIP_H)
    }
}
