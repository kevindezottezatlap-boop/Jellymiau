//! The person screen's DTO vocabulary: `PersonProfile` and `CreditType`.
//!
//! These are the wire DTOs `person/discover.rs` used to carry, modelled on the metadata provider's
//! responses. That client is gone (Jellyfin-only) and the vocabulary is what survives:
//! `jf_profile_from` and `fetch_profile_jf` build it from `BaseItemDto` answers, and the mailbox
//! landings carry it. The wire facts in the field docs below describe the provider answers the
//! types were modelled from. They stay verbatim as the reference for why each field is optional
//! and what each id space meant, so re-reading a captured response remains possible.

/// One person as the metadata provider knew them. Every field is optional: a living person has no
/// [`died_at`](PersonProfile::died_at), a person the provider had no record for has nothing at all,
/// and the page is composed to read as finished in both cases.
///
/// Deliberately NOT modelled: `slug` / `ratingKey` / `metadataId` / `Image[]` / `External[]`.
/// `External[]` is the social handles (`facebook`/`instagram`/`twitter`) — see the person page's
/// module docs for why a TV does not show them. Serde ignores unknown fields, so adding one back is
/// a field, not a migration.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct PersonProfile {
    #[serde(default)]
    pub title: String,
    /// The biography — the whole reason this endpoint is called. Several paragraphs of prose,
    /// `\n\n`-separated, usually ending in a Wikipedia CC-BY-SA attribution sentence.
    #[serde(default)]
    pub summary: String,
    /// ISO `YYYY-MM-DD`. Absent → unknown, never "not born".
    #[serde(rename = "bornAt", default)]
    pub born_at: String,
    /// ISO `YYYY-MM-DD`, present only for someone who has died.
    #[serde(rename = "diedAt", default)]
    pub died_at: String,
    #[serde(rename = "birthPlace", default)]
    pub birth_place: String,
    /// The single department the provider led with ("Acting"). The roles LINE comes from
    /// [`credit_types`](PersonProfile::credit_types) instead: it is the full list.
    #[serde(rename = "knownFor", default)]
    pub known_for: String,
    /// Headshot on the provider's own image host. Usually the same URL the local `Role[]` row
    /// carries, so the page keeps drawing the one it was handed rather than swapping textures
    /// mid-fetch.
    #[serde(default)]
    pub thumb: String,
    /// The person's departments, wire order = most credits first: `[{type:"actor",title:"Actor"},
    /// {type:"producer",title:"Producer"}, …]`. This is the provider's "Actor, Producer" roles
    /// line.
    #[serde(rename = "CreditType", default)]
    pub credit_types: Vec<CreditType>,
}

/// One department a person is credited in. `title` is the display form — except when the provider
/// has no display name for a department, where it repeats the raw `type` verbatim
/// (`"costume-makeup"`, seen live on Peter Sallis). `crate::person::roles_line` is what cleans that
/// up; do not print `title` raw.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct CreditType {
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
}
