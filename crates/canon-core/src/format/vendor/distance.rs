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
    /// The canon has the standard, but its version cannot be read.
    Unreadable,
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
            Self::Unreadable => "unreadable",
        }
    }
}

/// What the canon holds for a pinned standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// No such standard.
    Missing,
    /// The standard, with a version that cannot be read.
    Unreadable,
    /// The standard at this version.
    Version(u32),
}

impl Found {
    /// The version, when there is one.
    #[must_use]
    pub fn version(self) -> Option<u32> {
        match self {
            Self::Version(version) => Some(version),
            Self::Missing | Self::Unreadable => None,
        }
    }
}

/// The distance of a pin at `pinned` from what the canon holds, `found`.
/// `same_tree` says whether the pinned tree id equals the canon's; it
/// matters only when the versions are equal, and `None` (no tree was
/// pinned, or it was not compared) reads as current.
#[must_use]
pub fn measure(pinned: u32, found: Found, same_tree: Option<bool>) -> Distance {
    match found {
        Found::Missing => Distance::Missing,
        Found::Unreadable => Distance::Unreadable,
        Found::Version(version) if version > pinned => Distance::Behind,
        Found::Version(version) if version < pinned => Distance::Ahead,
        Found::Version(_) => match same_tree {
            Some(false) => Distance::Editorial,
            Some(true) | None => Distance::Current,
        },
    }
}
