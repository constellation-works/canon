//! The managed block in an adopter's instruction file: its text, and its
//! splice into the file between `<!-- canon:begin -->` and
//! `<!-- canon:end -->`, replacing the umbrella's
//! `constellation-standards` markers where they are.

use super::{Refusal, Standard};
use crate::format::config::Adopt;

/// The line that opens the block.
pub const BEGIN: &str = "<!-- canon:begin -->";

/// The line that closes the block.
pub const END: &str = "<!-- canon:end -->";

/// The line that opened the block the umbrella's sync wrote.
pub const LEGACY_BEGIN: &str = "<!-- constellation-standards:begin -->";

/// The line that closed the block the umbrella's sync wrote.
pub const LEGACY_END: &str = "<!-- constellation-standards:end -->";

/// The most characters a standard's phrase in the block may hold.
const PHRASE_CAP: usize = 120;

/// Why the instruction file's block cannot be replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed;

/// The block for `standards` of the canon `name`, as the declaration
/// `adopt` vendors them: a heading, one line per standard with its pin, a
/// link and its title, and the sentences on deviations and review.
///
/// # Errors
///
/// [`Refusal::Invalid`] when a title has no cut within 120 characters.
pub fn text(name: &str, standards: &[Standard], adopt: &Adopt) -> Result<String, Refusal> {
    let path = &adopt.path;
    let up = up(&adopt.instruction_file);
    let mut out = format!(
        "{BEGIN}\n<!-- Managed by canon sync; edits inside this block are overwritten. -->\n\
         ## Standards from the {name} canon\n\n\
         This repository adopts these standards from the `{name}` canon, vendored read-only \
         in `{path}/` (each a directory: `STD-nn.md` holds the rules, `why.md` and \
         `checks.md` the reasons and gates):\n\n"
    );
    for standard in standards {
        let phrase = phrase(&standard.title).ok_or_else(|| {
            Refusal::Invalid(format!(
                "{}/{}.md in the canon has a title with no cut within {PHRASE_CAP} characters",
                standard.directory, standard.id
            ))
        })?;
        let file = format!("{path}/{}/{}.md", standard.directory, standard.id);
        out.push_str(&format!(
            "- `{id}@{version}` — [{file}]({up}{file}): {phrase}\n",
            id = standard.id,
            version = standard.version,
        ));
    }
    out.push_str(&format!(
        "\nFollow them; they are normative. To deviate from a rule, record a decision in \
         this repository's design docs citing `STD-nn@<version> §Rn` and list it under \
         `[[adopt.deviation]]` in `canon.toml`; never edit `{path}/` \
         (`sh {path}/check.sh` enforces this).\n\
         Reviewers check every change against the adopted standards and report violations \
         as `STD-nn §Rn` with file:line evidence.\n{END}\n"
    ));
    Ok(out)
}

/// `text` with its block replaced by `block`, or `block` appended after a
/// blank line when it has none; `None` text is a new file holding the
/// block alone. Every byte outside the block is kept.
///
/// # Errors
///
/// [`Malformed`] when the markers are not one opening line followed by
/// one closing line of the same kind, or both kinds are present.
pub fn splice(text: Option<&str>, block: &str) -> Result<String, Malformed> {
    let Some(text) = text else {
        return Ok(block.to_owned());
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let current = span(&lines, BEGIN, END)?;
    let legacy = span(&lines, LEGACY_BEGIN, LEGACY_END)?;
    let found = match (current, legacy) {
        (Some(_), Some(_)) => return Err(Malformed),
        (Some(found), None) | (None, Some(found)) => found,
        (None, None) => {
            let mut out = text.to_owned();
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str(block);
            return Ok(out);
        }
    };
    let (first, last) = found;
    let mut out: String = lines.get(..first).unwrap_or_default().concat();
    out.push_str(block);
    out.push_str(&lines.get(last + 1..).unwrap_or_default().concat());
    Ok(out)
}

/// Whether `text` holds a block between the current markers.
#[must_use]
pub fn present(text: &str) -> bool {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    matches!(span(&lines, BEGIN, END), Ok(Some(_)))
}

/// Whether `text` holds a block between the current markers or the ones
/// the umbrella's sync wrote.
#[must_use]
pub fn present_any(text: &str) -> bool {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    present(text) || matches!(span(&lines, LEGACY_BEGIN, LEGACY_END), Ok(Some(_)))
}

/// The line indexes of the one `begin` and the one `end` line, `None` when
/// neither is there.
fn span(lines: &[&str], begin: &str, end: &str) -> Result<Option<(usize, usize)>, Malformed> {
    let at = |marker: &str| -> Vec<usize> {
        lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.trim() == marker)
            .map(|(index, _)| index)
            .collect()
    };
    match (at(begin).as_slice(), at(end).as_slice()) {
        ([], []) => Ok(None),
        ([first], [last]) if first < last => Ok(Some((*first, *last))),
        _ => Err(Malformed),
    }
}

/// The phrase the block shows for `title`: the whole title when it has at
/// most 120 characters, else the longest prefix ending before a space that
/// leaves room for `…`, without a trailing `,`, `;` or `:`.
fn phrase(title: &str) -> Option<String> {
    if title.chars().count() <= PHRASE_CAP {
        return Some(title.to_owned());
    }
    let cut = title
        .char_indices()
        .rev()
        .find(|(index, ch)| *ch == ' ' && title[..*index].chars().count() < PHRASE_CAP)
        .map(|(index, _)| index)
        .filter(|index| *index > 0)?;
    let prefix = title[..cut].trim_end_matches([',', ';', ':']);
    Some(format!("{prefix}…"))
}

/// The `../` steps from the instruction file's directory to the root.
fn up(instruction_file: &str) -> String {
    "../".repeat(instruction_file.matches('/').count())
}
