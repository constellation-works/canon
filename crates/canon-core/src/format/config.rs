//! `canon.toml` (docs/format.md §2): the `[canon]` table of a repository
//! that hosts a canon and the `[adopt]` table of one that adopts.

use serde::Deserialize;
use std::collections::BTreeMap;

/// The format version this tool reads.
pub const FORMAT: u32 = 1;

/// The file a repository holds its declaration in.
pub const FILE: &str = "canon.toml";

/// The standards directory when none is named.
pub const DEFAULT_DIRECTORY: &str = "docs/standards";

/// The whole of `canon.toml`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The canon this repository hosts.
    pub canon: Option<Canon>,
    /// What this repository adopts.
    pub adopt: Option<Adopt>,
}

/// `[canon]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Canon {
    /// The format version the canon follows.
    pub format: u32,
    /// The canon's name.
    pub name: String,
    /// The directory holding the standards.
    #[serde(default = "default_path")]
    pub path: String,
    /// Standard ids that are never reused.
    #[serde(default)]
    pub retired: Vec<Retired>,
    /// Live-rule lines per standard id.
    #[serde(default)]
    pub budget: BTreeMap<String, Budget>,
    /// When an upkeep pass is due.
    pub upkeep: Option<Upkeep>,
    /// The repositories that adopt the canon.
    #[serde(default)]
    pub adopter: Vec<Adopter>,
}

/// One retired standard id.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Retired {
    /// The retired id, `STD-nn`.
    pub id: String,
    /// The standard that took its rules, if one did.
    pub into: Option<String>,
}

/// A standard's budget line.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// The number of live rules past which the tool warns.
    pub rules: u32,
}

/// `[canon.upkeep]`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Upkeep {
    /// Normative changes between upkeep passes.
    pub every: u32,
}

/// One `[[canon.adopter]]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Adopter {
    /// The adopter's name.
    pub name: String,
    /// Its repository URL.
    pub url: String,
    /// The branch it integrates on.
    pub branch: Option<String>,
}

/// `[adopt]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Adopt {
    /// The format version the declaration follows; absent means
    /// [`FORMAT`].
    pub format: Option<u32>,
    /// The canon's repository URL.
    pub canon: String,
    /// The adopted standard ids.
    pub standards: Vec<String>,
    /// Where the vendored copy lives.
    #[serde(default = "default_path")]
    pub path: String,
    /// The file that carries the managed block.
    #[serde(default = "default_instruction_file")]
    pub instruction_file: String,
    /// Globs added to a standard's own binds.
    #[serde(default)]
    pub binds: BTreeMap<String, Vec<String>>,
    /// The gate of each `local` rule here, by citation.
    #[serde(default)]
    pub gates: BTreeMap<String, String>,
    /// Recorded deviations.
    #[serde(default)]
    pub deviation: Vec<Deviation>,
}

/// One `[[adopt.deviation]]`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    /// The rule at the version decided against, `STD-nn@v §Rn`.
    pub rule: String,
    /// The decision's path, with an optional anchor.
    pub decision: String,
}

/// Why `canon.toml` could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// `[canon] format` is missing or names a version this tool does not read.
    FormatUnsupported(Option<i64>),
    /// `[adopt] format` names a version this tool does not read.
    AdoptFormatUnsupported(i64),
    /// The file is not TOML, or breaks the shape above.
    Invalid(String),
}

impl Refusal {
    /// The lint code of the refusal.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::FormatUnsupported(_) | Self::AdoptFormatUnsupported(_) => "format_unsupported",
            Self::Invalid(_) => "config_invalid",
        }
    }

    /// A one-line message.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::FormatUnsupported(Some(found)) => {
                format!(
                    "canon.toml: format {found} is not supported; this tool needs format {FORMAT}"
                )
            }
            Self::FormatUnsupported(None) => {
                format!("canon.toml: [canon] has no format; this tool needs format {FORMAT}")
            }
            Self::AdoptFormatUnsupported(found) => {
                format!(
                    "canon.toml: [adopt] format {found} is not supported; this tool needs format {FORMAT}"
                )
            }
            Self::Invalid(reason) => format!("canon.toml: {reason}"),
        }
    }
}

/// Parse `canon.toml`. The format of each table is read before its fields
/// are parsed strictly, so a later format's new keys are reported as the
/// format, not as unknown keys. `[canon]` is read first; `[adopt]`'s
/// `format` may be absent, which means [`FORMAT`].
///
/// # Errors
///
/// A [`Refusal`] naming what is wrong.
pub fn parse(text: &str) -> Result<Config, Refusal> {
    let table: toml::Table =
        toml::from_str(text).map_err(|err| Refusal::Invalid(one_line(&err.to_string())))?;
    if let Some(canon) = table.get("canon").and_then(toml::Value::as_table) {
        let format = canon.get("format").and_then(toml::Value::as_integer);
        if format != Some(i64::from(FORMAT)) {
            return Err(Refusal::FormatUnsupported(format));
        }
    }
    if let Some(format) = table
        .get("adopt")
        .and_then(toml::Value::as_table)
        .and_then(|adopt| adopt.get("format"))
    {
        match format.as_integer() {
            Some(found) if found == i64::from(FORMAT) => {}
            Some(found) => return Err(Refusal::AdoptFormatUnsupported(found)),
            None => {
                return Err(Refusal::Invalid(
                    "[adopt] format must be an integer".to_owned(),
                ));
            }
        }
    }
    let config: Config =
        toml::from_str(text).map_err(|err| Refusal::Invalid(one_line(&err.to_string())))?;
    if let Some(canon) = &config.canon {
        if !valid_name(&canon.name) {
            return Err(Refusal::Invalid(name_rule(&canon.name)));
        }
        if !beneath(&canon.path) {
            return Err(Refusal::Invalid(path_rule(&canon.path)));
        }
    }
    Ok(config)
}

/// Whether `name` is a canon name: 1 to 64 lowercase letters, digits and
/// single hyphens.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

/// The sentence refusing `name` as a canon name.
#[must_use]
pub fn name_rule(name: &str) -> String {
    format!("canon name {name:?} must be 1 to 64 lowercase letters, digits and single hyphens")
}

/// The sentence refusing `path` as a canon path.
#[must_use]
pub fn path_rule(path: &str) -> String {
    format!("canon path {path:?} must name a directory beneath the canon root")
}

/// Whether `path` names a directory beneath the canon's root: not empty,
/// no control character, and no segment empty, `.`, `..` or `.git` in any
/// case.
#[must_use]
pub fn beneath(path: &str) -> bool {
    !path.is_empty()
        && !path.chars().any(char::is_control)
        && path.split('/').all(super::is_plain_segment)
}

/// The `[canon]` declaration of a new canon named `name` with its
/// standards under `path`, once both are ones the format accepts and the
/// text parses back to them.
///
/// # Errors
///
/// The one-line reason when the name or the path is refused.
pub fn declaration(name: &str, path: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err(name_rule(name));
    }
    if !beneath(path) || path.contains(['"', '\\']) {
        return Err(format!(
            "--path {path:?} must name a directory beneath the root"
        ));
    }
    let text = format!("[canon]\nformat = {FORMAT}\nname = \"{name}\"\npath = \"{path}\"\n");
    let parsed = parse(&text).map_err(|refusal| refusal.message())?;
    let same = parsed
        .canon
        .is_some_and(|canon| canon.name == name && canon.path == path);
    if same { Ok(text) } else { Err(name_rule(name)) }
}

/// The default directory of a canon's or an adopter's standards.
fn default_path() -> String {
    DEFAULT_DIRECTORY.to_owned()
}

/// The default instruction file.
fn default_instruction_file() -> String {
    "AGENTS.md".to_owned()
}

/// A multi-line parser message as one line.
fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}
