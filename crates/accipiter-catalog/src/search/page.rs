//! One page of the matches of a search (DIS-4.4b, DIS-4.5a).

use accipiter_contracts::NonEmptyText;
use accipiter_contracts::discover::{SearchAnswer, SearchMatch};
use accipiter_ports::{CatalogRefusal, CatalogSearch};

use crate::comparison::{Match, SearchedCatalog, search};
use crate::cursor::SearchScope;
use crate::user_catalog::{MadeCatalog, Spoken};
use crate::{UsageTable, UsageTables};

/// The page of the matches of `asked` in `catalog`, in the language of `spoken`. The usage that
/// orders them is that of the first page, which the cursor names, or that of now.
pub(crate) fn page(
    catalog: &MadeCatalog,
    spoken: &Spoken,
    usage: &dyn UsageTables,
    asked: &CatalogSearch,
) -> Result<SearchAnswer, CatalogRefusal> {
    let scope = SearchScope {
        version: &spoken.version,
        text: &asked.text,
        limit: asked.limit,
    };
    let (start, usage) = match &asked.cursor {
        None => (0, usage.table()),
        Some(cursor) => {
            let place = scope
                .position(cursor)
                .ok_or(CatalogRefusal::CursorInvalid)?;
            let table = usage.table_of(&place.1);
            (place.0, table.ok_or(CatalogRefusal::CursorInvalid)?)
        }
    };
    let searched = catalog.searched();
    let matches = search(searched, &asked.words, &usage).matches;
    if start > 0 && start >= matches.len() {
        return Err(CatalogRefusal::CursorInvalid);
    }
    let end = matches.len().min(start + asked.limit);
    let next_cursor = next_cursor(&scope, end, matches.len(), &usage)?;
    let page = matches.iter().take(end).skip(start);
    Ok(SearchAnswer {
        catalog_version: spoken.version.clone(),
        model: catalog.model.clone(),
        language: spoken.language.clone(),
        matches: page
            .filter_map(|found| delivered(catalog, searched, spoken, *found))
            .collect(),
        next_cursor,
    })
}

/// The cursor of the page that starts at `end` of `total` matches; `None` after the last one.
fn next_cursor(
    scope: &SearchScope<'_>,
    end: usize,
    total: usize,
    usage: &UsageTable,
) -> Result<Option<NonEmptyText>, CatalogRefusal> {
    if end == total {
        return Ok(None);
    }
    let cursor = scope.cursor(end, usage.digest());
    cursor.map(Some).ok_or(CatalogRefusal::CursorInvalid)
}

/// `found` as the answer writes it.
fn delivered(
    catalog: &MadeCatalog,
    searched: &SearchedCatalog,
    spoken: &Spoken,
    found: Match,
) -> Option<SearchMatch> {
    let (kind, reference) = searched.element(found.element)?;
    let element = catalog.described(kind, reference)?;
    let element = catalog.presentation(spoken).named(element);
    Some(SearchMatch {
        kind,
        reference: element.reference,
        id: element.id,
        label: element.label,
        description: element.description,
        matched_in: found.matched_in,
    })
}
