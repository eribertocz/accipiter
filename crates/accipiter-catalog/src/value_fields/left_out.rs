//! Why declared fields are left out over the active model and the adopted publication, which the
//! alarms follow (DIS-9.2a, DIS-9.3).

use std::collections::{BTreeMap, BTreeSet};

use accipiter_ports::{ActiveModel, AdoptedPublication, ManifestId, ModelVersion};

/// A model and a publication the declared fields are checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Checked(ModelVersion, ManifestId);

impl Checked {
    /// `model` and `publication`.
    pub(super) fn new(model: &ActiveModel, publication: &AdoptedPublication) -> Self {
        Self(model.version().clone(), publication.manifest_id().clone())
    }
}

/// The declared fields left out over the active model and the adopted publication. What a search
/// finds counts only over those two: a session pinned to other ones raises no alarm.
#[derive(Debug, Default)]
pub(super) struct LeftOut {
    /// What the active model and the adopted publication were when they were checked last.
    checked: Option<Checked>,
    /// Those that do not exist or are personal.
    unknown_or_personal: BTreeSet<String>,
    /// Those whose type is not `text`, as the last search over `checked` that saw each one found:
    /// only the catalog of a user gives the type.
    not_text: BTreeSet<String>,
    /// Those with too many values for some user, each with where it was last found so.
    too_large: BTreeMap<String, Checked>,
}

impl LeftOut {
    /// Whether `checked` is what was checked last.
    pub(super) fn is_checked(&self, checked: &Checked) -> bool {
        self.checked.as_ref() == Some(checked)
    }

    /// Takes what the check against `checked` found. The types found over the earlier model or
    /// publication are forgotten: they may be others now, and the next search finds them.
    pub(super) fn check(&mut self, checked: Checked, unknown_or_personal: BTreeSet<String>) {
        self.unknown_or_personal = unknown_or_personal;
        self.not_text.clear();
        self.checked = Some(checked);
    }

    /// Notes whether the type of the declared field `reference` is `text`, as a search over
    /// `checked` saw it in the catalog of its user.
    pub(super) fn note_type(&mut self, checked: &Checked, reference: &str, is_text: bool) {
        if !self.is_checked(checked) {
            return;
        }
        if is_text {
            self.not_text.remove(reference);
        } else {
            self.not_text.insert(reference.to_owned());
            // How many values it had when it was text says nothing of a later model.
            self.too_large.remove(reference);
        }
    }

    /// Notes whether the list of the declared field `reference` over `checked` was `admitted`.
    /// Another user may see fewer values, so an admitted list only ends what was found over an
    /// earlier model or publication.
    pub(super) fn note_size(&mut self, checked: Checked, reference: &str, admitted: bool) {
        if !self.is_checked(&checked) {
            return;
        }
        if !admitted {
            self.too_large.insert(reference.to_owned(), checked);
        } else if self.too_large.get(reference) != Some(&checked) {
            self.too_large.remove(reference);
        }
    }

    /// The fields that are not searchable (DIS-9.2a).
    pub(super) fn excluded(&self) -> BTreeSet<String> {
        self.unknown_or_personal
            .union(&self.not_text)
            .cloned()
            .collect()
    }

    /// The searchable fields with too many values (DIS-9.3).
    pub(super) fn too_large(&self) -> BTreeSet<String> {
        let excluded = self.excluded();
        let fields = self.too_large.keys();
        fields
            .filter(|field| !excluded.contains(*field))
            .cloned()
            .collect()
    }
}
