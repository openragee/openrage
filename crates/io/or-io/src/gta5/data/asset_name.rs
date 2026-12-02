//! The `_hi` and `+hi` asset-pair conventions.
//!
//! RAGE content ships high-detail companions beside their base asset, named by
//! convention rather than by any reference the files carry: `prop_x.yft` has
//! `prop_x_hi.yft`, and a vehicle's `vehicle.ytd` has `vehicle+hi.ytd` holding
//! **the same texture names** at higher resolution. Nothing in either file
//! points at the other.
//!
//! ⚠ **This is a naming convention, so it cannot be verified from one name.**
//! An asset legitimately ending in `_hi` is indistinguishable from a
//! high-detail companion, and no amount of parsing separates them.

/// Whether a name is a base asset or its high-detail companion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Detail {
    Base,
    /// The `_hi` / `+hi` companion.
    High,
}

/// A RAGE asset name split into the part that identifies the asset and the
/// part that says which detail level it is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetName {
    /// Lowercased, with any detail marker removed.
    pub base: String,
    pub detail: Detail,
    /// The marker as it was written, so a name can be rebuilt exactly.
    marker: Option<&'static str>,
}

/// The markers, longest first so `+hi` is not mistaken for a bare `hi`.
const MARKERS: [&str; 2] = ["+hi", "_hi"];

impl AssetName {
    /// Split a file stem — **not** a path and not a name with an extension.
    pub fn parse(stem: &str) -> Self {
        let lowered = stem.to_ascii_lowercase();
        for marker in MARKERS {
            if let Some(base) = lowered.strip_suffix(marker) {
                // ⚠ A stem that is *only* the marker has no base to pair
                // with, so it is a name in its own right.
                if !base.is_empty() {
                    return Self {
                        base: base.to_string(),
                        detail: Detail::High,
                        marker: Some(marker),
                    };
                }
            }
        }
        Self {
            base: lowered,
            detail: Detail::Base,
            marker: None,
        }
    }

    pub fn is_high_detail(&self) -> bool {
        self.detail == Detail::High
    }

    /// Whether these two name the same asset at either detail level.
    ///
    /// ⚠ True for two names at the *same* level, including a name and
    /// itself. It answers "do these belong together", not "is one the
    /// other's companion" — [`is_companion_of`](Self::is_companion_of) is
    /// that question.
    pub fn pairs_with(&self, other: &Self) -> bool {
        self.base == other.base
    }

    pub fn is_companion_of(&self, other: &Self) -> bool {
        self.base == other.base && self.detail != other.detail
    }

    /// The name of this asset's companion at the other detail level.
    ///
    /// ⚠ `_hi` for a base name, because it is the convention for the paged
    /// asset formats. A texture dictionary's companion uses `+hi`, which a
    /// caller that knows it is naming a `.ytd` asks for with
    /// [`companion_with`](Self::companion_with).
    pub fn companion(&self) -> String {
        self.companion_with("_hi")
    }

    pub fn companion_with(&self, marker: &str) -> String {
        match self.detail {
            Detail::Base => format!("{}{marker}", self.base),
            Detail::High => self.base.clone(),
        }
    }

    /// The name as parsed, marker included.
    pub fn to_written_string(&self) -> String {
        match self.marker {
            Some(marker) => format!("{}{marker}", self.base),
            None => self.base.clone(),
        }
    }
}
