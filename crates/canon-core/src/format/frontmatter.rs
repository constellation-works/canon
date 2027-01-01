//! The frontmatter of a standard's rules file: its `key: value` fields and
//! the `binds` mapping, read the way today's canon tools read them.
//!
//! The grammar is a small subset of YAML (docs/format.md §3.1): top-level
//! `key: value` lines between `---` lines, and `binds` as a block or flow
//! mapping of `tags` and `globs` lists. Explicitly tagged double-quoted
//! top-level strings are decoded; other top-level quotes are only stripped.

use std::collections::BTreeMap;

/// The fields of a frontmatter block: each top-level key with its value,
/// surrounding quotes stripped. Explicit `!!str` double-quoted values have
/// their escapes decoded. The first occurrence of a key wins.
pub type Fields = BTreeMap<String, String>;

/// What a standard binds in an adopter: task tags and path globs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Binds {
    /// Task tags that bind the standard.
    pub tags: Vec<String>,
    /// Path globs, anchored at the adopter's root, that bind the standard.
    pub globs: Vec<String>,
}

/// One scalar of a flow or block list, and whether YAML reads it as a string.
struct Scalar {
    text: String,
    is_string: bool,
}

/// The version a `version` field spells (format §3.1): a positive integer
/// with no sign or leading zero, so neither `0` nor `03` is a version. `lint`, `sync`, `check` and
/// `status` all read a version through this.
#[must_use]
pub fn positive(raw: &str) -> Option<u32> {
    let valid =
        !raw.is_empty() && !raw.starts_with('0') && raw.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| raw.parse().ok()).flatten()
}

/// The strict positive `version` among already parsed `fields`; `None` when
/// it is missing or not spelled as one (see [`positive`]).
#[must_use]
pub(crate) fn version(fields: &Fields) -> Option<u32> {
    fields.get("version").and_then(|raw| positive(raw))
}

/// The top-level fields of `text`'s first `---` block; empty when the text
/// does not open with one.
#[must_use]
pub fn fields(text: &str) -> Fields {
    let mut found = Fields::new();
    for line in block_lines(text).unwrap_or_default() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.is_empty() || key.starts_with(char::is_whitespace) || found.contains_key(key) {
            continue;
        }
        let value = value.trim();
        let decoded = value
            .strip_prefix("!!str")
            .filter(|rest| rest.starts_with([' ', '\t']))
            .and_then(|rest| {
                let token = rest.trim_start_matches([' ', '\t']);
                double_quoted(strip_comment(token).trim_end()).ok()
            })
            .map_or_else(|| unquote(value).to_owned(), |scalar| scalar.text);
        found.insert(key.to_owned(), decoded);
    }
    found
}

/// The first item of a top-level list field, written as a flow list
/// (`key: [a, b]`) or a block list (`key:` then `- a`), quotes stripped.
#[must_use]
pub fn first_item(text: &str, key: &str) -> Option<String> {
    let lines = block_lines(text)?;
    let position = lines
        .iter()
        .position(|line| line.split_once(':').is_some_and(|(name, _)| name == key))?;
    let value = strip_comment(lines[position].split_once(':')?.1).trim();
    let first = if let Some(inner) = value.strip_prefix('[') {
        split_flow(inner.strip_suffix(']')?)
            .ok()?
            .into_iter()
            .next()?
    } else if value.is_empty() {
        let next = lines.get(position + 1)?.trim();
        next.strip_prefix('-')
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))?
            .trim()
            .to_owned()
    } else {
        return None;
    };
    Some(unquote(first.trim()).to_owned())
}

/// Every item of a top-level list field, written as a flow list
/// (`key: [a, b]`) or a block list (`key:` then `- a` lines), quotes
/// stripped; `None` when the field is absent or not a list.
#[must_use]
pub fn items(text: &str, key: &str) -> Option<Vec<String>> {
    let lines = block_lines(text)?;
    let position = lines
        .iter()
        .position(|line| line.split_once(':').is_some_and(|(name, _)| name == key))?;
    let value = strip_comment(lines[position].split_once(':')?.1).trim();
    if let Some(inner) = value.strip_prefix('[') {
        let found = split_flow(inner.strip_suffix(']')?).ok()?;
        return Some(
            found
                .iter()
                .map(|item| unquote(item.trim()).to_owned())
                .filter(|item| !item.is_empty())
                .collect(),
        );
    }
    if !value.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    for line in &lines[position + 1..] {
        let trimmed = strip_comment(line).trim();
        let Some(item) = trimmed
            .strip_prefix('-')
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
        else {
            break;
        };
        found.push(unquote(item.trim()).to_owned());
    }
    Some(found)
}

/// The `binds` mapping of `text`'s frontmatter, empty when absent.
///
/// # Errors
///
/// A one-line reason, naming `binds`, when the mapping is malformed.
pub fn binds(text: &str) -> Result<Binds, String> {
    let Some(lines) = block_lines(text) else {
        return Ok(Binds::default());
    };
    let mut blocks: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let is_binds = !line.trim().is_empty()
            && !line.trim_start().starts_with('#')
            && !line.starts_with(char::is_whitespace)
            && line.split_once(':').is_some_and(|(key, _)| key == "binds");
        index += 1;
        if !is_binds {
            continue;
        }
        let start = index;
        while index < lines.len() && is_continuation(lines[index]) {
            index += 1;
        }
        blocks.push((line, lines[start..index].to_vec()));
    }
    let Some((header, raw_children)) = blocks.first() else {
        return Ok(Binds::default());
    };
    if blocks.len() > 1 {
        return Err("binds appears more than once".to_owned());
    }
    let rest = strip_comment(header.split_once(':').map_or("", |(_, rest)| rest)).trim();
    let children: Vec<(usize, &str)> = raw_children
        .iter()
        .map(|raw| strip_comment(raw).trim_end())
        .filter(|cleaned| !cleaned.trim().is_empty())
        .map(|cleaned| {
            (
                cleaned.len() - cleaned.trim_start_matches(' ').len(),
                cleaned.trim(),
            )
        })
        .collect();
    let mapping = if rest.is_empty() {
        block_mapping(&children)?
    } else if children.is_empty() {
        flow_mapping(rest)?
    } else {
        return Err("binds has unexpected indented lines after inline value".to_owned());
    };
    validate(mapping)
}

/// Whether `text` opens its frontmatter with `---` and no `---` line closes
/// it. The lint reports such a block; the readers still take its lines to the
/// end of the text, as `block_lines` does.
#[must_use]
pub fn is_unterminated(text: &str) -> bool {
    let mut lines = text
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    lines.next() == Some("---") && !lines.any(|line| line == "---")
}

/// The lines between the opening and closing `---`, or `None` when the
/// text does not open with `---`. A block with no closing line runs to the
/// end of the text.
fn block_lines(text: &str) -> Option<Vec<&str>> {
    let mut lines = text
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line));
    if lines.next() != Some("---") {
        return None;
    }
    Some(lines.take_while(|line| *line != "---").collect())
}

/// Whether a line after `binds:` still belongs to its block.
fn is_continuation(line: &str) -> bool {
    line.trim().is_empty()
        || line.starts_with(char::is_whitespace)
        || line.trim_start().starts_with('#')
}

/// `value` without one pair of matching surrounding quotes.
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == bytes[bytes.len() - 1] && matches!(bytes[0], b'"' | b'\'') {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

/// `text` without a `# …` comment that sits outside quotes.
fn strip_comment(text: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut previous_is_space = true;
    for (offset, character) in text.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if character == '\\' => escaped = true,
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if matches!(character, '"' | '\'') => quote = Some(character),
            None if character == '#' && previous_is_space => return &text[..offset],
            None => {}
        }
        previous_is_space = character.is_whitespace();
    }
    text
}

/// The mapping of a `binds:` block written as indented lines.
fn block_mapping(children: &[(usize, &str)]) -> Result<BTreeMap<String, Vec<Scalar>>, String> {
    let Some(&(base, _)) = children.first() else {
        return Err("binds must be a mapping with optional 'tags' and 'globs' lists".to_owned());
    };
    let mut mapping = BTreeMap::new();
    let mut index = 0;
    while index < children.len() {
        let (indent, item) = children[index];
        if indent != base {
            return Err("binds has unexpected indentation".to_owned());
        }
        let (key, value) = mapping_key(item).ok_or_else(|| {
            "binds must be a mapping with optional 'tags' and 'globs' lists".to_owned()
        })?;
        check_key(&mapping, key)?;
        index += 1;
        if !value.is_empty() {
            let list = flow_list(value, key)?;
            if children.get(index).is_some_and(|&(next, _)| next > base) {
                return Err(format!(
                    "binds.{key} has unexpected indented lines after inline list"
                ));
            }
            mapping.insert(key.to_owned(), list);
            continue;
        }
        let mut sequence = Vec::new();
        while let Some(&(next, entry)) = children.get(index) {
            if next < base {
                return Err("binds has inconsistent indentation".to_owned());
            }
            let is_item = entry == "-" || entry.starts_with("- ") || entry.starts_with("-\t");
            if !is_item && next == base {
                break;
            }
            if !is_item {
                return Err(format!("binds.{key} must be a list of strings"));
            }
            let raw = entry[1..].trim();
            if raw.is_empty() {
                return Err(format!("binds.{key} contains an empty item"));
            }
            sequence.push(scalar(raw).map_err(|reason| format!("binds.{key} {reason}"))?);
            index += 1;
        }
        if sequence.is_empty() {
            return Err(format!("binds.{key} must be a list of strings, not null"));
        }
        mapping.insert(key.to_owned(), sequence);
    }
    Ok(mapping)
}

/// The mapping of a `binds: { … }` flow value.
fn flow_mapping(rest: &str) -> Result<BTreeMap<String, Vec<Scalar>>, String> {
    let Some(inner) = rest
        .strip_prefix('{')
        .and_then(|body| body.strip_suffix('}'))
    else {
        return Err("binds must be a mapping with optional 'tags' and 'globs' lists".to_owned());
    };
    let mut mapping = BTreeMap::new();
    let inner = inner.trim();
    if inner.is_empty() {
        return Ok(mapping);
    }
    for entry in split_flow(inner).map_err(|reason| format!("binds is malformed: {reason}"))? {
        let (key, value) = mapping_key(&entry).ok_or_else(|| {
            format!("binds entry {entry:?} must be 'tags: [...]' or 'globs: [...]'")
        })?;
        check_key(&mapping, key)?;
        let list = flow_list(value, key)?;
        mapping.insert(key.to_owned(), list);
    }
    Ok(mapping)
}

/// A `key: value` entry, its key being letters, digits, `_` and `-`.
fn mapping_key(item: &str) -> Option<(&str, &str)> {
    let (key, value) = item.split_once(':')?;
    let key = key.trim_end();
    let valid = !key.is_empty()
        && key
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'));
    valid.then(|| (key, value.trim()))
}

/// Refuse a duplicate or unknown key of `binds`.
fn check_key(mapping: &BTreeMap<String, Vec<Scalar>>, key: &str) -> Result<(), String> {
    if mapping.contains_key(key) {
        return Err(format!("binds has duplicate key {key:?}"));
    }
    if key != "tags" && key != "globs" {
        return Err(format!(
            "binds has unknown key {key:?}; expected only 'tags' and 'globs'"
        ));
    }
    Ok(())
}

/// A flow list `[…]` of scalars.
fn flow_list(raw: &str, key: &str) -> Result<Vec<Scalar>, String> {
    let label = format!("binds.{key}");
    let Some(inner) = raw
        .strip_prefix('[')
        .and_then(|body| body.strip_suffix(']'))
    else {
        return Err(format!("{label} must be a list of strings"));
    };
    let inner = inner.trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let parts = split_flow(inner).map_err(|reason| format!("{label} {reason}"))?;
    if parts.iter().any(String::is_empty) {
        return Err(format!("{label} contains an empty list item"));
    }
    parts
        .iter()
        .map(|part| scalar(part).map_err(|reason| format!("{label} {reason}")))
        .collect()
}

/// The comma-separated items of a flow collection's body, respecting quotes
/// and nested brackets; a trailing comma is allowed.
fn split_flow(inner: &str) -> Result<Vec<String>, String> {
    let characters: Vec<char> = inner.chars().collect();
    let mut items = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut depth: i32 = 0;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if character == '\\' => escaped = true,
            Some('"') if character == '"' => quote = None,
            Some('\'') if character == '\'' => {
                if characters.get(index + 1) == Some(&'\'') {
                    index += 1;
                } else {
                    quote = None;
                }
            }
            Some(_) => {}
            None => match character {
                '"' | '\'' => quote = Some(character),
                '[' | '{' => depth += 1,
                ']' | '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return Err("unmatched closing bracket".to_owned());
                    }
                }
                ',' if depth == 0 => {
                    items.push(
                        characters[start..index]
                            .iter()
                            .collect::<String>()
                            .trim()
                            .to_owned(),
                    );
                    start = index + 1;
                }
                _ => {}
            },
        }
        index += 1;
    }
    if quote.is_some() {
        return Err("unclosed quote".to_owned());
    }
    if depth != 0 {
        return Err("unclosed bracket".to_owned());
    }
    let tail = characters[start..]
        .iter()
        .collect::<String>()
        .trim()
        .to_owned();
    if !tail.is_empty() || items.is_empty() {
        items.push(tail);
    }
    Ok(items)
}

/// One YAML scalar token.
fn scalar(token: &str) -> Result<Scalar, String> {
    let Some(first) = token.chars().next() else {
        return Err("empty scalar".to_owned());
    };
    match first {
        '"' => double_quoted(token),
        '\'' => single_quoted(token),
        '*' | '&' | '{' | '}' | '[' | ']' | '!' | '|' | '>' => Err(format!(
            "invalid unquoted scalar {token:?} (quote globs like \"**/*.rs\")"
        )),
        _ => Ok(Scalar {
            text: token.to_owned(),
            is_string: !is_plain_non_string(token),
        }),
    }
}

/// A double-quoted scalar with its escapes resolved.
fn double_quoted(token: &str) -> Result<Scalar, String> {
    let body = token
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|_| token.len() >= 2)
        .ok_or_else(|| "unclosed double-quoted string".to_owned())?;
    let mut text = String::new();
    let mut characters = body.chars();
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                let escape = characters
                    .next()
                    .ok_or_else(|| "trailing backslash in double-quoted string".to_owned())?;
                text.push(match escape {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    ' ' => ' ',
                    other => return Err(format!("unsupported escape \\{other}")),
                });
            }
            '"' => return Err("unescaped quote inside double-quoted string".to_owned()),
            other => text.push(other),
        }
    }
    Ok(Scalar {
        text,
        is_string: true,
    })
}

/// A single-quoted scalar, `''` standing for one quote.
fn single_quoted(token: &str) -> Result<Scalar, String> {
    let body = token
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .filter(|_| token.len() >= 2)
        .ok_or_else(|| "unclosed single-quoted string".to_owned())?;
    let mut text = String::new();
    let mut characters = body.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\'' {
            text.push(character);
        } else if characters.next_if_eq(&'\'').is_some() {
            text.push('\'');
        } else {
            return Err("unescaped single quote inside single-quoted string".to_owned());
        }
    }
    Ok(Scalar {
        text,
        is_string: true,
    })
}

/// Whether a plain scalar is a boolean, a null or a number to YAML.
fn is_plain_non_string(token: &str) -> bool {
    if matches!(
        token.to_ascii_lowercase().as_str(),
        "true" | "false" | "null" | "~"
    ) {
        return true;
    }
    let unsigned = token.strip_prefix(['+', '-']).unwrap_or(token);
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, None), |(whole, fraction)| {
            (whole, Some(fraction))
        });
    let whole_ok = whole == "0"
        || (!whole.is_empty()
            && !whole.starts_with('0')
            && whole.bytes().all(|byte| byte.is_ascii_digit()));
    let fraction_ok = fraction.is_none_or(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    });
    whole_ok && fraction_ok
}

/// The checked `binds` of a parsed mapping.
fn validate(mapping: BTreeMap<String, Vec<Scalar>>) -> Result<Binds, String> {
    let mut binds = Binds::default();
    for (key, values) in mapping {
        for value in values {
            if key == "tags" {
                if !value.is_string
                    || value.text.is_empty()
                    || value.text.contains(char::is_whitespace)
                {
                    return Err(
                        "binds.tags entries must be non-empty tag strings without whitespace"
                            .to_owned(),
                    );
                }
                binds.tags.push(value.text);
            } else {
                if !value.is_string
                    || value.text.trim().is_empty()
                    || value.text.contains(['\n', '\r'])
                {
                    return Err(
                        "binds.globs entries must be non-empty single-line glob strings".to_owned(),
                    );
                }
                binds.globs.push(value.text);
            }
        }
    }
    Ok(binds)
}
