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

/// What an agent does with a vendored file it finds wrong: the fix lands in
/// the canon, never in a sync from a local clone, whose commit no published
/// canon has.
pub const GUIDANCE: &str = "If a vendored standards file is wrong, attach a patch for the canon \
     to the task and stop; never sync from a local canon clone.";

/// The most characters a standard's phrase in the block may hold.
const PHRASE_CAP: usize = 120;

/// Why the instruction file's block cannot be replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed;

/// The block for `standards` of the canon `name`, as the declaration
/// `adopt` vendors them: a heading, one line per standard with its pin, a
/// link and its title, the sentences on deviations and review, and
/// [`GUIDANCE`].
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
         as `STD-nn §Rn` with file:line evidence.\n{GUIDANCE}\n{END}\n"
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

/// Whether `bytes`, an instruction file, holds a block as the vendored
/// `check.sh` reads it. Scripts with a block digest check its bytes as well.
/// The markers are the ones that older scripts name: the
/// current ones for a format-1 script, the umbrella's for its older one,
/// either when `check` is `None` or names neither. As the script's `awk`
/// does, a line is compared once a trailing `\r` and surrounding spaces and
/// tabs are dropped, and the block is the first begin line, then the first
/// end line after it. The bytes need not be UTF-8.
#[must_use]
pub fn held(bytes: &[u8], check: Option<&[u8]>) -> bool {
    let hash = check.and_then(|script| {
        script
            .split(|byte| *byte == b'\n')
            .find_map(|line| line.strip_prefix(b"# canon-block-sha256: "))
    });
    if let Some(hash) = hash {
        return extracted(bytes, BEGIN, END)
            .is_some_and(|block| super::checksum::digest(&block).as_bytes() == hash);
    }
    let names = |marker: &str| check.is_some_and(|script| contains(script, marker.as_bytes()));
    let current = (BEGIN, END);
    let legacy = (LEGACY_BEGIN, LEGACY_END);
    let sets: &[(&str, &str)] = if names(BEGIN) {
        &[current]
    } else if names(LEGACY_BEGIN) {
        &[legacy]
    } else {
        &[current, legacy]
    };
    sets.iter().any(|(begin, end)| spanned(bytes, begin, end))
}

/// The first marked block as the generated checker's awk prints it.
fn extracted(bytes: &[u8], begin: &str, end: &str) -> Option<Vec<u8>> {
    let mut block = Vec::new();
    let mut opened = false;
    for line in bytes.split(|byte| *byte == b'\n') {
        let marker = trim_space_tab(line.strip_suffix(b"\r").unwrap_or(line));
        if !opened && marker == begin.as_bytes() {
            opened = true;
        }
        if opened {
            block.extend_from_slice(line);
            block.push(b'\n');
            if marker == end.as_bytes() {
                return Some(block);
            }
        }
    }
    None
}

/// Whether a line equal to `begin` comes before a line equal to `end`, as
/// the script's `awk` reads lines.
fn spanned(bytes: &[u8], begin: &str, end: &str) -> bool {
    let mut opened = false;
    for line in bytes.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = trim_space_tab(line);
        if !opened && line == begin.as_bytes() {
            opened = true;
        } else if opened && line == end.as_bytes() {
            return true;
        }
    }
    false
}

/// `line` without leading or trailing spaces and tabs.
fn trim_space_tab(line: &[u8]) -> &[u8] {
    let blank = |byte: &u8| *byte == b' ' || *byte == b'\t';
    let start = line
        .iter()
        .position(|byte| !blank(byte))
        .unwrap_or(line.len());
    let end = line
        .iter()
        .rposition(|byte| !blank(byte))
        .map_or(start, |last| last + 1);
    line.get(start..end).unwrap_or_default()
}

/// Whether `haystack` holds `needle`.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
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
pub(super) fn up(instruction_file: &str) -> String {
    "../".repeat(instruction_file.matches('/').count())
}
