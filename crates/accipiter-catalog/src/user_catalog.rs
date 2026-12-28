//! The catalog of one user in one model, as it is kept: its elements in the original language,
//! where each reference is, and its version in each language.

use std::sync::{Arc, OnceLock};

use accipiter_contracts::discover::{
    CombinableAnswer, CombinableBody, Element, ElementAnswer, ElementBody, ElementKind,
    SearchAnswer,
};
use accipiter_contracts::documents::catalog::{Dataset, DatasetField, Described, Metric};
use accipiter_contracts::{CatalogVersion, NonEmptyText};
use accipiter_ports::{
    CatalogPage, CatalogPageRequest, CatalogRefusal, CatalogSearch, FieldValueList,
    ModelDescription, ModelVersion, PersonalMarks, UserCatalog,
};

use crate::combinable::PathTable;
use crate::comparison::SearchedCatalog;
use crate::description::Description;
use crate::language::{LanguagePreference, ORIGINAL, is_original};
use crate::presentation::{Presentation, translations};
use crate::search::{SearchSettings, searched_catalog};
use crate::version::catalog_version;

/// The catalog of one user in one model.
pub(crate) struct MadeCatalog {
    pub(crate) model: NonEmptyText,
    pub(crate) datasets: Vec<Dataset>,
    pub(crate) metrics: Vec<Metric>,
    pub(crate) paths: PathTable,
    /// The original text first, and then every tag of a translation, each with the version of
    /// the catalog in that language (DIS-2.2a).
    original: Spoken,
    translated: Vec<Spoken>,
    /// The places of the elements, by their references.
    dataset_places: Vec<usize>,
    field_places: Vec<(usize, usize)>,
    metric_places: Vec<usize>,
    /// The texts of the elements, made by the first search: most catalogs are never searched.
    searched: OnceLock<SearchedCatalog>,
    search: Arc<SearchSettings>,
    /// The fingerprint of the permissions it was described for.
    permissions: String,
}

/// One language of a catalog, with the version of the catalog in it.
pub(crate) struct Spoken {
    pub(crate) language: NonEmptyText,
    pub(crate) version: CatalogVersion,
}

impl MadeCatalog {
    /// The catalog that `description` of `model` says, marked as `marks` says; `None` when it does
    /// not have its form.
    pub(crate) fn new(
        model: &ModelVersion,
        description: &ModelDescription,
        marks: &dyn PersonalMarks,
        search: &Arc<SearchSettings>,
    ) -> Option<Self> {
        let mut read = Description::read(description.document.bytes())?;
        read.mark(marks);
        let personal = read.personal();
        let spoken = |language: &str| {
            let version = catalog_version(
                &description.model_hash,
                &description.security_fingerprint,
                language,
                &read.compiler_version,
                &personal,
            )?;
            let language = NonEmptyText::try_from(language.to_owned()).ok()?;
            Some(Spoken { language, version })
        };
        let tags = tags(&read.datasets, &read.metrics);
        Some(Self {
            model: NonEmptyText::try_from(model.as_str().to_owned()).ok()?,
            original: spoken(ORIGINAL)?,
            translated: tags.into_iter().map(spoken).collect::<Option<_>>()?,
            dataset_places: places(&read.datasets, |dataset| &dataset.described),
            field_places: field_places(&read.datasets),
            metric_places: places(&read.metrics, |metric| &metric.described),
            paths: PathTable::new(&read.ambiguous_paths)?,
            datasets: read.datasets,
            metrics: read.metrics,
            searched: OnceLock::new(),
            search: Arc::clone(search),
            permissions: description.security_fingerprint.clone(),
        })
    }

    /// Its version in the original language, which tells it from any other catalog of its loaded
    /// model.
    pub(crate) const fn version(&self) -> &CatalogVersion {
        &self.original.version
    }

    /// The language that the header value `languages` chooses (DIS-10.2a).
    pub(crate) fn spoken(&self, languages: Option<&str>) -> &Spoken {
        let preference = languages.map_or_default(LanguagePreference::parse);
        let translated = self.translated.iter();
        let tags: Vec<&str> = translated.map(|spoken| spoken.language.as_str()).collect();
        preference
            .choose(&tags)
            .and_then(|tag| {
                let mut translated = self.translated.iter();
                translated.find(|spoken| spoken.language.as_str() == tag)
            })
            .unwrap_or(&self.original)
    }

    /// How the elements are presented in `spoken`.
    pub(crate) const fn presentation<'a>(&'a self, spoken: &'a Spoken) -> Presentation<'a> {
        Presentation {
            language: &spoken.language,
            original: &self.original.language,
        }
    }

    /// The place of the dataset `reference` in the catalog.
    pub(crate) fn dataset_place(&self, reference: &str) -> Option<usize> {
        place(&self.dataset_places, reference, |place| {
            Some(&self.datasets.get(*place)?.described)
        })
    }

    /// The metric `reference`.
    pub(crate) fn metric(&self, reference: &str) -> Option<&Metric> {
        let place = place(&self.metric_places, reference, |place| {
            Some(&self.metrics.get(*place)?.described)
        })?;
        self.metrics.get(place)
    }

    /// The texts of the elements, as a search reads them.
    pub(crate) fn searched(&self) -> &SearchedCatalog {
        let make = || searched_catalog(&self.datasets, &self.metrics);
        self.searched.get_or_init(make)
    }

    /// The field `reference`.
    pub(crate) fn field(&self, reference: &str) -> Option<&DatasetField> {
        self.field_of_dataset(reference).map(|(_, field)| field)
    }

    /// The field `reference`, after its dataset.
    fn field_of_dataset(&self, reference: &str) -> Option<(&Dataset, &DatasetField)> {
        let field = |&(dataset, field): &(usize, usize)| {
            let dataset = self.datasets.get(dataset)?;
            Some((dataset, dataset.fields.as_ref()?.get(field)?))
        };
        let place = place(&self.field_places, reference, |place| {
            Some(&field(place)?.1.described)
        })?;
        field(&place)
    }

    /// What every element has, of the element `reference` of `kind`.
    pub(crate) fn described(&self, kind: ElementKind, reference: &str) -> Option<&Described> {
        match kind {
            ElementKind::Dataset => {
                let place = self.dataset_place(reference)?;
                Some(&self.datasets.get(place)?.described)
            }
            ElementKind::Field => Some(&self.field(reference)?.described),
            ElementKind::Metric => Some(&self.metric(reference)?.described),
        }
    }

    /// The element `reference` of `kind`, as `presentation` writes it.
    fn find(
        &self,
        kind: ElementKind,
        reference: &str,
        presentation: Presentation<'_>,
    ) -> Option<Element> {
        match kind {
            ElementKind::Dataset => {
                let dataset = self.datasets.get(self.dataset_place(reference)?)?;
                Some(Element::Dataset(presentation.dataset(dataset)))
            }
            ElementKind::Field => {
                let field = self.field(reference)?;
                Some(Element::Field(presentation.field(field)))
            }
            ElementKind::Metric => {
                let metric = self.metric(reference)?;
                Some(Element::Metric(presentation.metric(metric)))
            }
        }
    }
}

impl UserCatalog for MadeCatalog {
    fn page(
        &self,
        languages: Option<&str>,
        request: &CatalogPageRequest,
    ) -> Result<CatalogPage, CatalogRefusal> {
        crate::page::page(self, self.spoken(languages), request)
    }

    fn element(
        &self,
        languages: Option<&str>,
        body: &ElementBody,
    ) -> Result<ElementAnswer, CatalogRefusal> {
        let spoken = self.spoken(languages);
        let presentation = self.presentation(spoken);
        let element = self.find(body.kind, body.reference.as_str(), presentation);
        Ok(ElementAnswer {
            catalog_version: spoken.version.clone(),
            model: self.model.clone(),
            language: spoken.language.clone(),
            kind: body.kind,
            element: element.ok_or(CatalogRefusal::NotFound { location: None })?,
        })
    }

    fn combinable(
        &self,
        languages: Option<&str>,
        body: &CombinableBody,
    ) -> Result<CombinableAnswer, CatalogRefusal> {
        crate::combinable::combinable(self, self.spoken(languages), body)
    }

    fn search(
        &self,
        languages: Option<&str>,
        search: &CatalogSearch,
    ) -> Result<SearchAnswer, CatalogRefusal> {
        let spoken = self.spoken(languages);
        crate::search::page(self, spoken, &*self.search.usage, search)
    }

    fn value_list(&self, reference: &str, limit: u32) -> Option<FieldValueList> {
        let (dataset, field) = self.field_of_dataset(reference)?;
        crate::values::value_list(&dataset.described, field, limit)
    }

    fn permissions(&self) -> &str {
        &self.permissions
    }
}

/// Every tag of a translation, each once, in the order of their bytes.
fn tags<'a>(datasets: &'a [Dataset], metrics: &'a [Metric]) -> std::collections::BTreeSet<&'a str> {
    let of_dataset = |dataset: &'a Dataset| {
        let fields = dataset.fields.iter().flatten();
        std::iter::once(&dataset.described).chain(fields.map(|field| &field.described))
    };
    datasets
        .iter()
        .flat_map(of_dataset)
        .chain(metrics.iter().map(|metric| &metric.described))
        .filter_map(translations)
        .flat_map(serde_json::Map::keys)
        .map(String::as_str)
        .filter(|tag| !is_original(tag))
        .collect()
}

/// The places of `elements`, sorted by their references.
fn places<T>(elements: &[T], described: impl Fn(&T) -> &Described) -> Vec<usize> {
    let mut named: Vec<(&str, usize)> = elements
        .iter()
        .enumerate()
        .map(|(place, element)| (described(element).reference.as_str(), place))
        .collect();
    named.sort_unstable();
    named.into_iter().map(|(_, place)| place).collect()
}

/// The places of the fields of `datasets`, the dataset and the field in it, sorted by their
/// references.
fn field_places(datasets: &[Dataset]) -> Vec<(usize, usize)> {
    let mut named: Vec<(&str, (usize, usize))> = Vec::new();
    for (dataset_place, dataset) in datasets.iter().enumerate() {
        let fields = dataset.fields.iter().flatten().enumerate();
        named
            .extend(fields.map(|(place, field)| {
                (field.described.reference.as_str(), (dataset_place, place))
            }));
    }
    named.sort_unstable();
    named.into_iter().map(|(_, place)| place).collect()
}

/// The place of `reference`, compared byte for byte, among `places`, which are sorted by the
/// references of the elements that `described` gives.
fn place<'a, P: Copy>(
    places: &[P],
    reference: &str,
    described: impl Fn(&P) -> Option<&'a Described>,
) -> Option<P> {
    let compared = places.binary_search_by(|place| {
        described(place)
            .map_or("", |described| described.reference.as_str())
            .cmp(reference)
    });
    places.get(compared.ok()?).copied()
}
