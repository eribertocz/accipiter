//! Whether a stored object has the form its component gives it (ADM-10.9).

/// What a component says of an object of a place, from its key and its bytes, without reading
/// anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectForm {
    /// Its key is in no folder of the component.
    Undefined,
    /// Its key and its bytes are what the component writes.
    Valid,
    /// Its key is in a folder of the component, and its name or its bytes are not what the
    /// component writes there.
    Invalid,
}

impl ObjectForm {
    /// The form of an object of a folder of the component: valid when `valid`.
    #[must_use]
    pub const fn of(valid: bool) -> Self {
        if valid { Self::Valid } else { Self::Invalid }
    }

    /// This form, or that of `other` when it is undefined.
    #[must_use]
    pub fn or_else(self, other: impl FnOnce() -> Self) -> Self {
        match self {
            Self::Undefined => other(),
            Self::Valid | Self::Invalid => self,
        }
    }
}
