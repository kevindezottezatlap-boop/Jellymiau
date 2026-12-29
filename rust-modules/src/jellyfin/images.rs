//! **Edit images**, choosing one of the pictures the server's metadata providers already hold for
//! an item and telling the server to use it (issue #369).
//!
//! Two server calls and one model:
//!
//! * `GET /Items/{itemId}/RemoteImages?type=Primary&…` answers the pictures TheMovieDb (or whichever
//!   provider is enabled) has for the item. They are NOT on this server: each one is an absolute
//!   URL on the provider's own host, which is why the picker's thumbnails go through
//!   `JfClient::get_bytes`' absolute arm and why nothing here downloads anything itself.
//! * `POST /Items/{itemId}/RemoteImages/Download?type=Primary&imageUrl=…` tells the SERVER to fetch
//!   that URL and make it the item's picture. **The endpoint requires elevation**, so an ordinary
//!   viewer's account gets a refusal, which this module reports as a plain `false` rather than
//!   dressing up.
//!
//! **This is not an upload.** The viewer picks from what the server already knows about the item,
//! which is the only shape a television can offer: a webOS set has no file picker this app can
//! reach, so a local file would have no source for its bytes (the argument
//! the item menu makes for *Edit subtitles* still holding).
//!
//! **Four image types** ([`ImageKind`]): poster, logo, backdrop and thumbnail. The API takes a
//! `type` on both calls and the picker names the one its open tab shows, so a backdrop is never
//! stored where the poster goes.
//!
//! This module is the WORKER's half: it holds no state. The pictures, the phase and the item they
//! describe live in `crate::metadata`'s images store, which is what a screen reads.

use crate::registry::ServerId;

/// **The picker's type axis.** The owner's 2026-11-10 pass: "cada imagen debería tener las
/// pestañas miniatura / logo / principal / imágenes de fondo". These are Jellyfin's own `ImageType`
/// spellings, sent verbatim on both calls, and each one has its own tile shape because that is what
/// the picture IS: a poster is 2:3, a backdrop 16:9, a logo is whatever the provider cut, and a
/// thumb is the small still a card wears.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum ImageKind {
    /// The poster. The default, and the only type this picker used to offer.
    #[default]
    Primary,
    Logo,
    Backdrop,
    Thumb,
}

impl ImageKind {
    /// Every kind, in the order the tabs read.
    pub(crate) const ALL: [ImageKind; 4] =
        [Self::Primary, Self::Logo, Self::Backdrop, Self::Thumb];

    /// The server's own spelling, sent on the wire.
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Logo => "Logo",
            Self::Backdrop => "Backdrop",
            Self::Thumb => "Thumb",
        }
    }

    /// The tab's word, in the UI language.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Primary => crate::i18n::msg::images_kind_primary(),
            Self::Logo => crate::i18n::msg::images_kind_logo(),
            Self::Backdrop => crate::i18n::msg::images_kind_backdrop(),
            Self::Thumb => crate::i18n::msg::images_kind_thumb(),
        }
    }

    /// The tile's aspect, `(w, h)`: a poster is 2:3, a backdrop 16:9, and a logo or a thumb is drawn
    /// in a card-shaped box so the grid keeps one lattice whatever the type.
    pub(crate) fn tile_aspect(self) -> (f32, f32) {
        match self {
            Self::Primary => (2.0, 3.0),
            Self::Backdrop => (16.0, 9.0),
            Self::Logo | Self::Thumb => (16.0, 9.0),
        }
    }

    /// The index a tab press resolves to, from a tab's position.
    pub(crate) fn at(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    /// This kind's position in [`Self::ALL`], for the tab strip.
    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// How many pictures one page asks for. A bound, not a preference: the picker draws them all at
/// once in a fixed grid, and every tile is a decode of somebody else's JPEG. The server sorts the
/// page by its own community rating, so the twelve it answers are the twelve it thinks best.
pub(crate) const PAGE: i32 = 12;

/// One picture, as a tile of the grid reads it, plus the URL the Download call sends back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemoteImage {
    /// The provider's full-size picture. The server fetches exactly this URL, so it names the
    /// picture the tile showed: verbatim, except for an SVG (see [`drawable_url`]).
    pub(crate) url: String,
    /// The provider's own smaller copy of the same picture, for the tile (`RemoteImageInfo`'s
    /// `ThumbnailUrl`, which the server fills for TheMovieDb). Falls back to [`Self::url`] when the
    /// provider publishes none: a full-size decode is slower, not wrong.
    pub(crate) thumb: String,
    /// WHICH provider offered it ("TheMovieDb", "The Open Movie Database").
    pub(crate) provider: String,
    /// The picture's pixel size as the provider reports it, for the tile's caption. Zero when the
    /// provider sent none, and the caption then drops the size rather than inventing one.
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// The picture's language tag, empty when the provider sends none (the ordinary case for a
    /// poster, which is language-free artwork).
    pub(crate) language: String,
}

/// TheMovieDb lists some logos as SVG, which the image decoder cannot read, and publishes every one
/// of them as a PNG too, at any size, under the same name
/// (<https://developer.themoviedb.org/docs/image-basics>). Applied to the download as well: an SVG
/// stored on the server would leave the film page without a logo. Other hosts are left alone,
/// because the PNG twin is TheMovieDb's promise and nobody else's.
fn drawable_url(url: String) -> String {
    match url.strip_suffix(".svg") {
        Some(stem) if stem.starts_with("https://image.tmdb.org/t/p/") => format!("{stem}.png"),
        _ => url,
    }
}

impl RemoteImage {
    fn from_dto(raw: super::dto::RemoteImageInfoDto) -> Option<Self> {
        // A row with no URL is neither drawable nor applicable, so it is not a candidate: the
        // server would be asked to download nothing.
        if raw.url.is_empty() {
            return None;
        }
        let thumb = raw
            .thumbnail_url
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| raw.url.clone());
        Some(Self {
            url: drawable_url(raw.url),
            thumb: drawable_url(thumb),
            provider: raw.provider_name,
            width: raw.width.max(0),
            height: raw.height.max(0),
            language: raw.language.unwrap_or_default(),
        })
    }

    /// The caption under the tile: the provider, and the size when the provider reported one.
    /// A separate line rather than one string, so the caller can draw them in two weights.
    pub(crate) fn size_label(&self) -> String {
        match (self.width, self.height) {
            (0, _) | (_, 0) => String::new(),
            (w, h) => format!("{w}x{h}"),
        }
    }
}

/// One page of pictures, and how many the server holds in total (which the picker says when it is
/// more than the page).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RemoteImages {
    pub(crate) images: Vec<RemoteImage>,
    pub(crate) total: i32,
}

/// The pictures of ONE type, from `start`, one page deep. Pagination is what lets the picker reach
/// past the first twelve, which is the whole point of the "más de 12" half of the owner's pass.
/// `None` is a transport/auth/parse failure: an empty list and "the server did not answer" are
/// different answers and the store keeps them apart.
pub(crate) fn list_kind(
    sid: ServerId,
    item_id: &str,
    kind: ImageKind,
    start: i32,
) -> Option<RemoteImages> {
    let client = super::client()?;
    let page = client.remote_images(item_id, kind.wire(), start.max(0), PAGE)?;
    let images: Vec<RemoteImage> = page
        .images
        .into_iter()
        .filter_map(RemoteImage::from_dto)
        .collect();
    crate::log(&format!(
        "images: rk={item_id} sid={sid:?} kind={} start={start} - {} picture(s) of {}",
        kind.wire(),
        images.len(),
        page.total_record_count
    ));
    Some(RemoteImages {
        total: page.total_record_count.max(images.len() as i32),
        images,
    })
}

/// Make one picture the item's image of that KIND. The type is a parameter because the picker now
/// offers four: telling the server to fetch a backdrop "as Primary" would put a 16:9 still where
/// the poster goes. `false` covers every refusal the endpoint can give: transport, a non-admin
/// account (403), an item the server no longer has (404), and a URL the server will not fetch.
pub(crate) fn apply_kind(sid: ServerId, item_id: &str, kind: ImageKind, img: &RemoteImage) -> bool {
    let Some(client) = super::client() else {
        return false;
    };
    let ok = client.download_remote_image(item_id, kind.wire(), &img.url);
    crate::log(&format!(
        "images: rk={item_id} sid={sid:?} kind={} provider={} download ok={ok}",
        kind.wire(),
        img.provider
    ));
    ok
}

/// TEST ONLY: one picture with the fields a tile reads, so a store test can post the answer a
/// worker would have produced without a server. Compiled out of the shipped binary.
#[cfg(test)]
pub(crate) fn image_for_test(url: &str, provider: &str, w: i32, h: i32) -> RemoteImage {
    RemoteImage {
        url: url.to_string(),
        thumb: url.to_string(),
        provider: provider.to_string(),
        width: w,
        height: h,
        language: String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(url: &str, thumb: Option<&str>) -> RemoteImage {
        RemoteImage::from_dto(crate::jellyfin::dto::RemoteImageInfoDto {
            url: url.into(),
            thumbnail_url: thumb.map(Into::into),
            ..Default::default()
        })
        .expect("a row with a URL is a picture")
    }

    #[test]
    fn a_tmdb_svg_logo_is_drawn_and_applied_as_its_png() {
        let img = row("https://image.tmdb.org/t/p/original/a.svg", Some("https://image.tmdb.org/t/p/w300/a.svg"));
        assert_eq!(img.url, "https://image.tmdb.org/t/p/original/a.png");
        assert_eq!(img.thumb, "https://image.tmdb.org/t/p/w300/a.png");
        assert_eq!(row("https://image.tmdb.org/t/p/original/a.svg", None).thumb, img.url);
    }

    #[test]
    fn every_other_picture_keeps_its_url() {
        for url in ["https://image.tmdb.org/t/p/original/a.jpg", "https://img.example/a.svg"] {
            assert_eq!(row(url, None).url, url);
        }
    }
}
