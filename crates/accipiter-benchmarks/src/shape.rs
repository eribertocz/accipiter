//! The parameters of the generated model.

/// A model of facts and dimensions. Each fact joins some of the dimensions, many to one, so that
/// there is one path at most between two datasets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    /// The datasets that hold measures.
    pub facts: usize,
    /// The datasets that hold attributes.
    pub dimensions: usize,
    /// The dimensions each fact joins.
    pub joins: usize,
    /// The fields of each dataset.
    pub fields: usize,
    /// The metrics over each fact.
    pub metrics: usize,
}

impl Shape {
    /// The model of the performance targets: 1,000 metrics, 5,000 fields, 100 datasets and 200
    /// relationships.
    pub const TARGET: Self = Self {
        facts: 10,
        dimensions: 90,
        joins: 20,
        fields: 50,
        metrics: 100,
    };

    /// The datasets of the model.
    #[must_use]
    pub const fn datasets(&self) -> usize {
        self.facts + self.dimensions
    }

    /// The fields of every dataset together.
    #[must_use]
    pub const fn total_fields(&self) -> usize {
        self.datasets() * self.fields
    }

    /// The relationships of the model.
    #[must_use]
    pub const fn relationships(&self) -> usize {
        self.facts * self.joins
    }

    /// The metrics of the model.
    #[must_use]
    pub const fn total_metrics(&self) -> usize {
        self.facts * self.metrics
    }

    /// The dimension that `fact` joins at the place `join`, from 0. The facts start at different
    /// dimensions, so that every dimension is joined.
    #[must_use]
    pub const fn joined(&self, fact: usize, join: usize) -> usize {
        (fact * self.dimensions / self.facts + join) % self.dimensions
    }
}
