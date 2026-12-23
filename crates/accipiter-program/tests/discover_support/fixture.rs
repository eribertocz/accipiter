//! The discover fixture of `conformance/fixtures/`: its model hides `areas` from the readers and
//! its row policy decides which places each one sees; a live table and one that is not published
//! back `visits` and `orphans`.

use crate::isolation_support::lake::{Fixture, Published, Relation};

/// The fixture. The data of `areas`, which no reader sees, is three days old, and that of
/// `places` one hour old.
pub const DISCOVER: Fixture = Fixture {
    name: "discover",
    relations: &[
        Relation {
            name: "gold.areas",
            source: "gold.areas",
            columns: &[("area_id", "INTEGER"), ("region", "VARCHAR")],
            published: Published::Fresh(72, "6h"),
        },
        Relation {
            name: "gold.places",
            source: "gold.places",
            columns: &[
                ("place_id", "INTEGER"),
                ("area_id", "INTEGER"),
                ("zone", "VARCHAR"),
                ("city", "VARCHAR"),
                ("segment_lower", "VARCHAR"),
                ("segment_upper", "VARCHAR"),
                ("segment_spaced", "VARCHAR"),
            ],
            published: Published::Fresh(1, "2h"),
        },
        Relation {
            name: "gold.readings",
            source: "gold.readings",
            columns: &[("reading_id", "INTEGER"), ("code", "VARCHAR")],
            published: Published::Fresh(1, "2h"),
        },
        Relation {
            name: "public.visits",
            source: "public.visits",
            columns: &[("visit_id", "INTEGER")],
            published: Published::Live,
        },
        Relation {
            name: "public.orphans",
            source: "public.orphans",
            columns: &[("orphan_id", "INTEGER")],
            published: Published::Absent,
        },
    ],
    searched: (
        &[
            "AREAS.REGION",
            "PLACES.CITY",
            "PLACES.ZONE",
            "READINGS.CODE",
        ],
        100,
    ),
    requests: (10_000, 100),
};
