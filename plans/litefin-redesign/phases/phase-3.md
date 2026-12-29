# Phase 3 - Library, Genre and Search

Reference: `../reference/pages/02-library.png`, `03-genre.png`, `07-search.png`.

## What it delivers

- **Library**: title 40 px at the left, a tab row (Peliculas, Sugerencias, Favoritos, Colecciones,
  Generos) with the active tab filled in the accent, a control row with the count, Aleatorio,
  Ordenar, Filtrar (with the active filter count) and "Solo no vistas", a genre filter panel with a
  24 px label and 64 px chips, an A to Z index with Ñ and `#`, and a six-column grid of posters with
  a watched check mark in the accent.
- **Genre**: a new screen. Back disc, the genre name at 40 px and the count at 24 px, the genre
  chips row with the active one filled, and the same six-column grid.
- **Search**: a full-height keyboard of six columns with A-Z, Ñ, digits, Espacio/Borrar/Limpiar,
  recent searches as chips, and results grouped in Peliculas / Series / Personas with their counts.

## Notes

- Favoritos and Buscar are already destinations with routes of their own; this phase adds nothing
  to the bar.
- The genre filter is combinable in the mockup: several genres at once. Confirm the intended
  semantics before implementing the query.
- The mockup draws a six-column keyboard. Today search uses the system text input
  (`textinput.rs`), so this is new input code, not a skin. Decide whether the drawn keyboard
  replaces the system one or only appears where the system one is unavailable.

## Acceptance

- Captures of the three screens at 1920x1080.
- The grid scrolls with the A to Z index staying reachable with the remote.
- The keyboard is fully operable with the arrows and OK, with no pointer required.

## Inventory (2026-12-07, before touching anything)

`evidence/phase-3-library-before.png` is the screen as it stands; `reference/pages/02-library.png`
is the target. Read against `screens/library/{mod,layout,menu}.rs`:

| reference | today |
|---|---|
| `Películas` at 40 px, top-left | `Todos` at 40 - a different word, and it is the TYPE not the library's name |
| five TABS (Películas, Sugerencias, Favoritos, Colecciones, Géneros), active filled | three chips (Tipo, Ordenar, Filtrar) - the tab row does not exist |
| a CONTROL row: `13 de 16`, Aleatorio, Ordenar: Nombre, Filtrar (1), Solo no vistas | Ordenar and Filtrar are the two chips; there is no count, no random, no `unwatched` control |
| a GÉNEROS panel: 24 px label and 64 px chips | genres live inside the Filter menu's rows |
| an A–Z index with `#` and `Ñ` | the rail exists (letters) - needs `#`, `Ñ` and the reference's band |
| a SIX-column grid, posters with a watched check in the accent | five columns of 300x450 (`poster_grid`), watched state is the amber mark |

Two of those are not skins: the tab row (Sugerencias / Colecciones / Géneros as Library VIEWS, not
filters - what does each one query?) and the count + `Solo no vistas` controls, which are query
state the Library already sends but has no control for. Both are decisions before they are code.

## The five tabs: what each one QUERIES (decided 2026-12-07)

Read against `client.rs`, `browse::LibraryType` and `library/menu.rs` before writing any of it:

| tab | destination | exists today? |
|---|---|---|
| Películas | the section's own grid - `LibraryType::Primary`, LISTING_FIELDS, sort/filter/type chips | yes |
| Favoritos | the Favorites DESTINATION (`LibraryReq::Tab(HomeTab::Favorites)`, the bar's own pill) - `client.favorites_page` spans every library, so it is not a Library view | yes |
| Colecciones | `LibraryType::Collections` → `client.boxsets`, movie/video sections only (issue #59) | yes |
| Géneros | the genre PANEL (`LibraryMenuKind::Genre`) promoted from the Filter menu to its own band, as the comp draws it | yes, as a menu |
| Sugerencias | Jellyfin's `GET /Users/{userId}/Suggestions?parentId=…` - **no client method, no DTO field, no mock endpoint** | NO |

**Sugerencias is not a skin, it is a fetch**, and it is the one thing in this phase that cannot be
faked with what is on the wire: the reference's tab promises the server's recommendations for THIS
library, and today neither `jellyfin/client.rs` nor `tests/mock_jf.py` has that endpoint, so a tab
drawn now would be a dead control (the owner's "sin bugs aparentes" is the same rule). The order is:
client method + DTO + a `Sugerencias` listing in the browse store + the mock's endpoint, and only
then the fifth tab.

The row itself is designed for five from the start (one constant, one label, one width) so the fifth
lands without re-laying it out.

## The tab row's geometry

`GRID_HEAD_H` grows by the tab band - 58px tabs, 12px between them, 20px above the control row -
which is the comp's own `height: 58; gap: 12; border-radius: 16; padding: 0 26` at 24/500, active
filled with the accent and dark ink (the same `TabPill::selected` face the shared bar uses). The
band is a focus ROW of its own between the shared strip and the control chips:
`STRIP.Down → TABS`, `TABS.Down → toolbar`, `toolbar.Up → TABS`.
