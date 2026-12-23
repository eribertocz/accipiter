//! One page of the catalog (DIS-2.4a): its elements are the datasets, each with all its fields,
//! and then the metrics.

use std::ops::Range;

use accipiter_contracts::documents::catalog::{Catalog, CatalogContract, Dataset, Metric};
use accipiter_ports::{CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogView};
use serde_json::Map;

use crate::cursor::CursorScope;
use crate::user_catalog::{MadeCatalog, Spoken};

/// The page of `catalog` that `request` asks for, in the language of `spoken`. The versions the
/// client knows are compared after the cursor (DIS-3.1c).
pub(crate) fn page(
    catalog: &MadeCatalog,
    spoken: &Spoken,
    request: &CatalogPageRequest,
) -> Result<CatalogPage, CatalogRefusal> {
    let scope = CursorScope {
        version: &spoken.version,
        view: request.view,
        limit: request.limit.get(),
    };
    let total = catalog.datasets.len() + catalog.metrics.len();
    let start = match &request.cursor {
        None => 0,
        Some(cursor) => scope
            .position(cursor)
            .filter(|position| (1..total).contains(position))
            .ok_or(CatalogRefusal::CursorInvalid)?,
    };
    if request.known.hold(&spoken.version) {
        return Ok(CatalogPage::NotModified {
            catalog_version: spoken.version.clone(),
            language: spoken.language.clone(),
        });
    }
    let end = total.min(start + scope.limit);
    let next_cursor = if end < total {
        Some(scope.cursor(end).ok_or(CatalogRefusal::CursorInvalid)?)
    } else {
        None
    };
    let (datasets, metrics) = elements(catalog, spoken, request.view, start..end);
    Ok(CatalogPage::Page(Box::new(Catalog {
        contract: CatalogContract,
        contract_version: Catalog::written_version(),
        catalog_version: spoken.version.clone(),
        model: catalog.model.clone(),
        language: spoken.language.clone(),
        datasets,
        metrics,
        next_cursor,
        additional: Map::new(),
    })))
}

/// The elements of `catalog` at the places `places`, in the language of `spoken`.
fn elements(
    catalog: &MadeCatalog,
    spoken: &Spoken,
    view: CatalogView,
    places: Range<usize>,
) -> (Vec<Dataset>, Vec<Metric>) {
    let Range { start, end } = places;
    let presentation = catalog.presentation(spoken);
    let elements = catalog.datasets.len();
    let datasets = catalog.datasets.iter().take(end).skip(start);
    let metrics = catalog.metrics.iter();
    let metrics = metrics
        .take(end.saturating_sub(elements))
        .skip(start.saturating_sub(elements));
    match view {
        CatalogView::Full => (
            datasets.map(|one| presentation.dataset(one)).collect(),
            metrics.map(|one| presentation.metric(one)).collect(),
        ),
        CatalogView::List => (
            datasets
                .map(|one| presentation.listed_dataset(one))
                .collect(),
            metrics.map(|one| presentation.listed_metric(one)).collect(),
        ),
    }
}
