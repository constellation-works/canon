//! The `resolve` payload and its human view: each binding standard with why
//! it binds and its rule index, then the citations.

use serde::Serialize;
use std::fmt::Write as _;

/// A resolved change as every output mode sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolvePayload {
    /// Each binding standard, by id number.
    pub(crate) standards: Vec<ResolveStandard>,
    /// Each rule the text cites, in the order first cited.
    pub(crate) citations: Vec<ResolveCitation>,
    /// Citations resolved through the lock.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) forwarded: Vec<canon_core::app::resolve::Forwarded>,
    /// Cited live canon principles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) principles: Vec<canon_core::format::principle::Principle>,
    /// What could not be resolved.
    pub(crate) errors: Vec<ResolveError>,
    /// The rules the indexes list, against the limit.
    pub(crate) bound: ResolveBound,
}

/// One binding standard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveStandard {
    /// Bound format 2 parts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) parts: Vec<String>,
    /// `STD-nn`.
    pub(crate) id: String,
    /// The vendored version.
    pub(crate) version: u32,
    /// Why it binds.
    pub(crate) reasons: Vec<ResolveReason>,
    /// Its rule index.
    pub(crate) index: ResolveIndex,
}

/// Why a standard binds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum ResolveReason {
    /// A tag of the change, as the change spells it.
    Tag {
        /// The tag.
        tag: String,
    },
    /// A glob matching a path of the change.
    Glob {
        /// The glob.
        glob: String,
        /// The first path it matches.
        path: String,
        /// `canon` or `adopter`.
        source: &'static str,
    },
    /// Rules the change's text cites.
    Citation {
        /// The rules, `Rn`.
        rules: Vec<String>,
    },
}

/// A rule index, whole or reduced to cluster headings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "form", rename_all = "lowercase")]
pub(crate) enum ResolveIndex {
    /// Every live rule, by cluster.
    Full {
        /// The clusters.
        clusters: Vec<ResolveCluster>,
    },
    /// Each cluster's count and ranges.
    Headings {
        /// The clusters.
        clusters: Vec<ResolveHeading>,
    },
}

/// One cluster of a full index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveCluster {
    /// The subgroup holding this cluster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) subgroup: Option<String>,
    /// The `###` heading, or `Rules`.
    pub(crate) name: String,
    /// Its live rules.
    pub(crate) rules: Vec<ResolveRule>,
}

/// One rule of a full index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveRule {
    /// The local deviation, when one applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) deviation: Option<canon_core::app::resolve::Deviation>,
    /// `Rn`.
    pub(crate) id: String,
    /// Its first sentence.
    pub(crate) text: String,
    /// `portable`, `local` or `review`; `null` when the copy has no
    /// `rules.toml`.
    pub(crate) check: Option<&'static str>,
}

/// One cluster of a reduced index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveHeading {
    /// The subgroup holding this cluster.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) subgroup: Option<String>,
    /// The `###` heading, or `Rules`.
    pub(crate) name: String,
    /// How many live rules it has.
    pub(crate) count: usize,
    /// Its rules as ranges, `R1–R3, R7`.
    pub(crate) ranges: String,
}

/// One cited rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveCitation {
    /// `STD-nn`.
    pub(crate) standard: String,
    /// `Rn`.
    pub(crate) rule: String,
    /// The vendored version.
    pub(crate) version: u32,
    /// Who cited it: the text of the change, `filer`.
    pub(crate) source: &'static str,
    /// Whether the rule is retired.
    pub(crate) retired: bool,
    /// The version that retired it; `null` when live or unrecorded.
    pub(crate) retired_in: Option<u32>,
    /// The live rule it was merged into, `Rn`; `null` when not merged.
    pub(crate) merged_into: Option<String>,
}

/// What could not be resolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveError {
    /// A stable `snake_case` code.
    pub(crate) code: &'static str,
    /// `STD-nn`; `null` for a path, or an id that names no standard.
    pub(crate) standard: Option<String>,
    /// The cited rule, `Rn`; `null` when not a citation.
    pub(crate) rule: Option<String>,
    /// The vendored version; `null` when nothing is vendored.
    pub(crate) pin: Option<u32>,
    /// A one-line message.
    pub(crate) message: String,
}

/// The rules the indexes list, against the limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ResolveBound {
    /// The limit.
    pub(crate) limit: usize,
    /// The live rules of every binding standard.
    pub(crate) rules: usize,
    /// Whether the indexes are reduced to headings.
    pub(crate) reduced: bool,
}

/// Each standard, its reasons and its index, then the citations:
///
/// ```text
/// STD-07@1  tag ui; glob **/*.css matches a.css (canon)
///   Layout
///     R1  review  One MUST hold.
/// cited: STD-07 §R1 (v1)
/// ```
pub(super) fn to_text(resolve: &ResolvePayload) -> String {
    let mut out = String::new();
    for standard in &resolve.standards {
        let reasons: Vec<String> = standard.reasons.iter().map(reason).collect();
        let _infallible = writeln!(
            out,
            "{}@{}  {}",
            standard.id,
            standard.version,
            reasons.join("; ")
        );
        if !standard.parts.is_empty() {
            let _ = writeln!(out, "  parts: {}", standard.parts.join(", "));
        }
        match &standard.index {
            ResolveIndex::Full { clusters } => {
                for cluster in clusters {
                    let part = cluster
                        .subgroup
                        .as_ref()
                        .map_or_else(String::new, |key| format!("{key}/"));
                    let _infallible = writeln!(out, "  {part}{}", cluster.name);
                    for rule in &cluster.rules {
                        let check = rule.check.unwrap_or("-");
                        let _infallible =
                            writeln!(out, "    {:<4} {:<8} {}", rule.id, check, rule.text);
                        if let Some(deviation) = &rule.deviation {
                            let scope = deviation
                                .scope
                                .as_ref()
                                .map_or_else(String::new, |scope| format!(" ({scope})"));
                            let _ = writeln!(
                                out,
                                "      {}{scope}: {}",
                                deviation.kind, deviation.decision
                            );
                        }
                    }
                }
            }
            ResolveIndex::Headings { clusters } => {
                for cluster in clusters {
                    let part = cluster
                        .subgroup
                        .as_ref()
                        .map_or_else(String::new, |key| format!("{key}/"));
                    let _infallible = writeln!(
                        out,
                        "  {part}{} ({}): {}",
                        cluster.name, cluster.count, cluster.ranges
                    );
                }
            }
        }
    }
    for citation in &resolve.citations {
        let _infallible = write!(
            out,
            "cited: {} §{} (v{})",
            citation.standard, citation.rule, citation.version
        );
        if citation.retired {
            let _infallible = write!(out, ", retired");
            if let Some(version) = citation.retired_in {
                let _infallible = write!(out, " in v{version}");
            }
            if let Some(rule) = &citation.merged_into {
                let _infallible = write!(out, ", merged into §{rule}");
            }
        }
        out.push('\n');
    }
    for principle in &resolve.principles {
        let _ = writeln!(out, "CP-{}: {}", principle.number, principle.title);
    }
    for citation in &resolve.forwarded {
        let mut ends = citation.destination.successors.clone();
        ends.extend(
            citation
                .destination
                .relocated
                .iter()
                .map(|line| format!("relocated: {line}")),
        );
        let to = if ends.is_empty() {
            "deleted".into()
        } else {
            ends.join(", ")
        };
        let _ = writeln!(out, "{} → {to}", citation.id);
        if let Some(version) = &citation.version {
            let _ = writeln!(out, "  text at v{version} is in the canon history");
        }
    }
    if resolve.bound.reduced {
        let _infallible = writeln!(
            out,
            "{} rules are over the limit of {}: each index is its headings; pass --standard \
             <id> for one standard's rules",
            resolve.bound.rules, resolve.bound.limit
        );
    }
    out
}

/// One reason as a phrase.
fn reason(reason: &ResolveReason) -> String {
    match reason {
        ResolveReason::Tag { tag } => format!("tag {tag}"),
        ResolveReason::Glob { glob, path, source } => {
            format!("glob {glob} matches {path} ({source})")
        }
        ResolveReason::Citation { rules } => format!("cites {}", rules.join(", ")),
    }
}
