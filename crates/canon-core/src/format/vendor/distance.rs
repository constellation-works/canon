//! How far a pin is from the canon: the one measure `status` and `check`
//! report, from the pinned version, the canon's version and whether the
//! standard's git trees match.

/// How far a pin is from the canon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distance {
    /// The canon has the pinned version, byte for byte.
    Current,
    /// The canon has a later version.
    Behind,
    /// The canon has the pinned version with other bytes: an editorial
    /// change, which carries no version.
    Editorial,
    /// The canon has an earlier version.
    Ahead,
    /// The canon has no such standard.
    Missing,
}

impl Distance {
    /// Its stable name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Behind => "behind",
            Self::Editorial => "editorial",
            Self::Ahead => "ahead",
            Self::Missing => "missing",
        }
    }
}

/// The distance of a pin at `pinned` from the canon's `current` version,
/// `None` when the canon lacks the standard. `same_tree` says whether the
/// pinned tree id equals the canon's; it matters only when the versions are
/// equal, and `None` (no tree was pinned) reads as current.
#[must_use]
pub fn measure(pinned: u32, current: Option<u32>, same_tree: Option<bool>) -> Distance {
    match current {
        None => Distance::Missing,
        Some(version) if version > pinned => Distance::Behind,
        Some(version) if version < pinned => Distance::Ahead,
        Some(_) => match same_tree {
            Some(false) => Distance::Editorial,
            Some(true) | None => Distance::Current,
        },
    }
}
