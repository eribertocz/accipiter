//! The doors fixture of `conformance/fixtures/`: numbers that JSON cannot hold, texts with control
//! characters, a row policy and a dataset that the readers do not see.

use crate::isolation_support::lake::{Fixture, Published, Relation};

/// The fixture.
pub const DOORS: Fixture = Fixture {
    name: "doors",
    relations: &[
        Relation {
            name: "gold.samples",
            columns: &[
                ("sample_id", "INTEGER"),
                ("region", "VARCHAR"),
                ("big", "BIGINT NULL"),
                ("huge", "HUGEINT NULL"),
                ("amount", "DECIMAL(18,3) NULL"),
                ("ratio", "DOUBLE NULL"),
                ("label", "VARCHAR NULL"),
                ("day", "DATE NULL"),
            ],
            published: Published::Pinned,
        },
        Relation {
            name: "gold.payroll",
            columns: &[("payroll_id", "INTEGER")],
            published: Published::Pinned,
        },
    ],
    searched: (&[], 100),
    requests: (10_000, 100),
};
