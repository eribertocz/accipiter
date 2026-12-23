//! The time of a search over the catalog of the generated model (DIS-4), for a text a person
//! writes and for the most expensive one its limits admit (DIS-4.5).

use std::time::Duration;

use accipiter_catalog::{
    Place, SearchLimits, SearchText, SearchTextRefused, SearchedCatalog, UsageTable, search,
};
use accipiter_contracts::discover::ElementKind;
use accipiter_ports::Clock;

use crate::shape::Shape;

/// A text a person writes, with a typo.
pub const TYPICAL: &str = "consolidated revenu";

/// A synonym of every element, of 19 characters: the most a searched word can have when there are ten.
const REPEATED: &str = "aaaaaaaaaaaaaaaaaaa";
/// The words of the description of each element. No two elements share one, so that
/// nothing is saved by sharing it: real descriptions repeat their words.
const DESCRIPTION_WORDS: usize = 14;

/// The catalog searched, as a user who sees the whole model has it.
pub struct Searched {
    catalog: SearchedCatalog,
    elements: usize,
    usage: UsageTable,
}

impl Searched {
    /// The catalog of the model of `shape`: its datasets, fields and metrics, each with a label
    /// and a description.
    #[must_use]
    pub fn of(shape: &Shape) -> Self {
        let mut searched = Self {
            catalog: SearchedCatalog::default(),
            elements: 0,
            usage: UsageTable::default(),
        };
        for dataset in 0..shape.datasets() {
            let name = format!("DATASET_{dataset:03}");
            searched.add(ElementKind::Dataset, &name);
            for field in 0..shape.fields {
                searched.add(ElementKind::Field, &format!("{name}.FIELD_{field:02}"));
            }
        }
        for metric in 0..shape.total_metrics() {
            searched.add(ElementKind::Metric, &format!("METRIC_{metric:04}"));
        }
        searched
    }

    fn add(&mut self, kind: ElementKind, reference: &str) {
        let first = self.elements * DESCRIPTION_WORDS;
        let numbers = first..first + DESCRIPTION_WORDS;
        let words = numbers.map(|number| format!("aaaaaaaaaaaaaa{number:05}"));
        let description = words.collect::<Vec<_>>().join(" ");
        let texts = [
            (Place::Name, "Consolidated revenue of the period"),
            (Place::Synonym, REPEATED),
            (Place::Description, description.as_str()),
        ];
        self.catalog.add(kind, reference, texts);
        self.elements += 1;
    }

    /// How many elements it has.
    #[must_use]
    pub const fn elements(&self) -> usize {
        self.elements
    }

    /// The time of each of `count` searches of `text`, and the steps of the last one.
    ///
    /// # Errors
    ///
    /// [`SearchTextRefused`] when `text` is beyond the limits.
    pub fn times(
        &self,
        clock: &dyn Clock,
        text: &str,
        count: usize,
    ) -> Result<(Vec<Duration>, u64), SearchTextRefused> {
        let mut steps = 0;
        let times = (0..count).map(|_| {
            let started = clock.now_monotonic();
            let text = SearchText::new(text, SearchLimits::default())?;
            steps = search(&self.catalog, &text, &self.usage).steps;
            Ok(clock.now_monotonic().duration_since(started))
        });
        let times = times.collect::<Result<_, _>>()?;
        Ok((times, steps))
    }
}

/// The most expensive text: ten different words, 199 characters, each one letter repeated with
/// two others inside. Each is two changes away from [`REPEATED`], so that no search of an element
/// ends early, and differs from every word of the descriptions only after a long equal run.
#[must_use]
pub fn most_expensive() -> String {
    let word = |changed: usize| {
        let rest = REPEATED.len() - 2 - changed;
        format!("{}z{}z", "a".repeat(changed), "a".repeat(rest))
    };
    (0..10).map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use accipiter_ports::SystemClock;

    use super::*;

    #[test]
    fn ops_7_2_the_most_expensive_text_is_within_the_limits_and_compares_every_word() {
        let shape = Shape {
            facts: 1,
            dimensions: 1,
            joins: 1,
            fields: 2,
            metrics: 3,
        };
        let searched = Searched::of(&shape);
        assert_eq!(searched.elements(), 2 + 4 + 3);
        let text = most_expensive();
        assert_eq!(text.chars().count(), 199);
        let clock = SystemClock::new();
        let (times, steps) = searched.times(&clock, &text, 2).unwrap();
        assert_eq!(times.len(), 2);
        // The ten words by the different words: `dataset`, 2 numbers of datasets, `field`, 2 of
        // fields, `metric`, 3 of metrics, 5 of the label, the synonym and the descriptions.
        let different = 1 + 2 + 1 + 2 + 1 + 3 + 5 + 1 + 9 * 14;
        // Then by the words of each element: its reference, the label and synonym, and 14 more.
        let own = 2 * (2 + 20) + 4 * (4 + 20) + 3 * (2 + 20);
        assert_eq!(steps, 10 * (different + own));
    }
}
