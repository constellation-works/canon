//! The pure part of `resolve` (docs/design/canon/2_design.md §6.1): what a
//! path selector names, whether a bind glob matches it, a rule's one-line
//! summary, the citations a text makes, and rule numbers as ranges.

/// The rules one response lists across every standard's index before each
/// index collapses to its cluster headings.
pub(super) const INDEX_RULE_LIMIT: usize = 60;

/// The longest summary, in characters, its ellipsis included.
const SUMMARY_LIMIT: usize = 120;

/// What ends a cut summary.
const ELLIPSIS: char = '…';

/// Words whose trailing `.` does not end a sentence.
const ABBREVIATIONS: [&str; 5] = ["e.g", "i.e", "etc", "vs", "cf"];

/// A path a change touches, as `--paths` gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Selector {
    /// The path relative to the root; empty for the root itself.
    pub(super) path: String,
    /// Whether it names a directory, so a glob matching a file under it
    /// binds.
    pub(super) under: bool,
}

/// The path `text` names, relative to the root: `file:a/b.rs`, `dir:a/b`,
/// `symbol:a/b.rs#name` (a symbol counts as its file), or a bare path, read
/// as a directory when it ends in `/` and as a file otherwise. `.`
/// segments are dropped and `dir:.` is the root. An absolute path is made
/// relative to the root by `relative`, which says `None` when it is not
/// beneath it.
///
/// # Errors
///
/// One line saying why, when the path is absolute and not beneath the
/// root, holds a `..` segment, or names nothing (an empty `file:` or
/// `dir:`).
pub(super) fn selector(
    text: &str,
    relative: impl Fn(&str) -> Option<String>,
) -> Result<Selector, String> {
    let (kind, rest) = match text.split_once(':') {
        Some((kind @ ("file" | "dir" | "symbol"), rest)) => (kind, rest),
        _ if text.trim_end().ends_with('/') => ("dir", text),
        _ => ("file", text),
    };
    let rest = if kind == "symbol" {
        rest.split_once('#').map_or(rest, |(path, _)| path)
    } else {
        rest
    };
    let rest = rest.trim();
    let outside = || format!("{text:?} is outside the repository's root");
    let relative = if rest.starts_with('/') {
        if rest.split('/').any(|part| part == "..") {
            return Err(outside());
        }
        let found = relative(rest).ok_or_else(outside)?;
        if found.is_empty() {
            ".".to_owned()
        } else {
            found
        }
    } else {
        rest.to_owned()
    };
    if relative.is_empty() {
        return Err(format!("{text:?} names no path"));
    }
    let mut parts = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("{text:?} leaves its directory with \"..\"")),
            part => parts.push(part),
        }
    }
    if kind != "dir" && parts.is_empty() {
        return Err(format!("{text:?} names no file"));
    }
    Ok(Selector {
        path: parts.join("/"),
        under: kind == "dir",
    })
}

/// The standard id `text` names, `STD-nn`, matched ignoring case, the
/// number read as two digits at least (`std-2` is `STD-02`); `None` when
/// it is not one.
pub(super) fn standard_id(text: &str) -> Option<String> {
    let chars: Vec<char> = text.trim().chars().collect();
    let at = keyword(&chars, 0, "std-")?;
    let (number, end) = digits(&chars, at)?;
    (end == chars.len()).then(|| format!("STD-{number:0>2}"))
}

/// Whether `glob` matches the file `selector` names, or, for a directory,
/// could match a file under it. Both are anchored at the root. `*` and `?`
/// stay inside one segment and `[...]` is a class (`[!...]` negated); a
/// whole segment `**` spans any number of segments, none included, except
/// as the last, where at least one must remain.
pub(super) fn glob_matches(glob: &str, selector: &Selector) -> bool {
    let glob: Vec<&str> = glob.trim_matches('/').split('/').collect();
    let path: Vec<&str> = selector
        .path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    segments(&glob, &path, selector.under)
}

/// [`glob_matches`] over segments.
fn segments(glob: &[&str], path: &[&str], under: bool) -> bool {
    let Some((first, rest)) = glob.split_first() else {
        return path.is_empty() && !under;
    };
    if *first == "**" {
        if rest.is_empty() {
            return !path.is_empty() || under;
        }
        return segments(rest, path, under)
            || (!path.is_empty() && segments(glob, &path[1..], under));
    }
    let Some((name, path_rest)) = path.split_first() else {
        return under;
    };
    let pattern: Vec<char> = first.chars().collect();
    let name: Vec<char> = name.chars().collect();
    segment(&pattern, &name) && segments(rest, path_rest, under)
}

/// Whether one glob segment matches one path segment.
fn segment(pattern: &[char], name: &[char]) -> bool {
    let Some((first, rest)) = pattern.split_first() else {
        return name.is_empty();
    };
    match first {
        '*' => (0..=name.len()).any(|skip| segment(rest, &name[skip..])),
        '?' => !name.is_empty() && segment(rest, &name[1..]),
        '[' => match class(rest) {
            Some((matches, after)) => name
                .split_first()
                .is_some_and(|(ch, name_rest)| matches(*ch) && segment(after, name_rest)),
            None => name
                .split_first()
                .is_some_and(|(ch, name_rest)| *ch == '[' && segment(rest, name_rest)),
        },
        literal => name
            .split_first()
            .is_some_and(|(ch, name_rest)| ch == literal && segment(rest, name_rest)),
    }
}

/// The class opening `pattern` after its `[`: a test for one character and
/// the pattern after the closing `]`, or `None` when no `]` closes it, so
/// the `[` is a literal. A `]` first in the class is a member.
fn class(pattern: &[char]) -> Option<(impl Fn(char) -> bool + '_, &[char])> {
    let negated = matches!(pattern.first(), Some('!'));
    let body_start = usize::from(negated);
    let close = pattern
        .iter()
        .enumerate()
        .skip(body_start + 1)
        .find(|(_, ch)| **ch == ']')
        .map(|(index, _)| index)?;
    let body = &pattern[body_start..close];
    let test = move |ch: char| {
        let mut index = 0;
        let mut found = false;
        while index < body.len() {
            if index + 2 < body.len() && body[index + 1] == '-' {
                found |= body[index] <= ch && ch <= body[index + 2];
                index += 3;
            } else {
                found |= body[index] == ch;
                index += 1;
            }
        }
        found != negated
    };
    Some((test, &pattern[close + 1..]))
}

/// A rule bullet's one-line summary from its text after the `**Rn.**`
/// marker: its first sentence, after the italic name it may open with
/// (`*Declared layer order.* Code ...` gives `Declared layer order. Code
/// ...`), emphasis marks dropped and code kept whole, cut to 120
/// characters.
pub(super) fn summary(text: &str) -> String {
    let (name, body) = label(text.trim_start());
    let body = body.replace('*', "");
    let sentence = first_sentence(body.trim());
    let name = name.map(|name| name.trim().trim_end_matches('.'));
    let whole = match name {
        Some(name) if !sentence.is_empty() => format!("{name}. {sentence}"),
        Some(name) => format!("{name}."),
        None => sentence.to_owned(),
    };
    let whole = whole.trim();
    if whole.chars().count() <= SUMMARY_LIMIT {
        return whole.to_owned();
    }
    let cut: String = whole.chars().take(SUMMARY_LIMIT - 1).collect();
    format!("{}{ELLIPSIS}", cut.trim_end())
}

/// The italic name `*...*` a text opens with, and the text after it.
fn label(text: &str) -> (Option<&str>, &str) {
    let Some(inner) = text.strip_prefix('*') else {
        return (None, text);
    };
    match inner.find('*') {
        Some(end) if end > 0 => (Some(&inner[..end]), inner[end + 1..].trim_start()),
        _ => (None, text),
    }
}

/// The text up to its first `.`, `!` or `?` followed by a space or the
/// end, outside backticks and not after an abbreviation.
fn first_sentence(text: &str) -> &str {
    let mut ticks = false;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        let ends = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if ch == '`' {
            ticks = !ticks;
        } else if matches!(ch, '.' | '!' | '?') && !ticks && ends {
            let before = text[..index].to_lowercase();
            if ch == '.' && ABBREVIATIONS.iter().any(|word| before.ends_with(word)) {
                continue;
            }
            return &text[..index + ch.len_utf8()];
        }
    }
    text
}

/// Each `(STD-nn, rule digits)` `text` cites, once, in the order first cited:
/// `STD-01 §R12`, `STD-07@20 §R4, R39`, `std-1 §r3 and §R5` (any case, the
/// id read as two digits at least, a version ignored).
pub(super) fn citations(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut found: Vec<(String, String)> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let Some((id, rules, end)) = citation_at(&chars, index) else {
            index += 1;
            continue;
        };
        for rule in rules {
            if !found
                .iter()
                .any(|(known, number)| *known == id && *number == rule)
            {
                found.push((id.clone(), rule));
            }
        }
        index = end;
    }
    found
}

/// The citation starting at `start`: its id, its rule numbers and where it
/// ends.
fn citation_at(chars: &[char], start: usize) -> Option<(String, Vec<String>, usize)> {
    if start > 0 && is_word(chars[start - 1]) {
        return None;
    }
    let mut at = keyword(chars, start, "std-")?;
    let (number, after) = digits(chars, at)?;
    at = after;
    if chars.get(at) == Some(&'@') {
        at = digits(chars, at + 1)?.1;
    }
    at = spaces(chars, at);
    if chars.get(at) != Some(&'§') {
        return None;
    }
    let (first, after) = rule_number(chars, spaces(chars, at + 1))?;
    let mut rules = vec![first];
    at = after;
    loop {
        let separated = spaces(chars, at);
        let Some(after) = separator(chars, separated) else {
            break;
        };
        let mut next = spaces(chars, after);
        if chars.get(next) == Some(&'§') {
            next = spaces(chars, next + 1);
        }
        let Some((rule, after)) = rule_number(chars, next) else {
            break;
        };
        rules.push(rule);
        at = after;
    }
    Some((format!("STD-{number:0>2}"), rules, at))
}

/// After `,`, `and`, `&` or `/` at `at`.
fn separator(chars: &[char], at: usize) -> Option<usize> {
    match chars.get(at) {
        Some(',' | '&' | '/') => Some(at + 1),
        _ => keyword(chars, at, "and"),
    }
}

/// After `R` or `r` and its digits at `at`.
fn rule_number(chars: &[char], at: usize) -> Option<(String, usize)> {
    match chars.get(at) {
        Some('R' | 'r') => digits(chars, at + 1),
        _ => None,
    }
}

/// After `word` at `at`, matched ignoring ASCII case.
fn keyword(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let mut end = at;
    for expected in word.chars() {
        if !chars.get(end)?.eq_ignore_ascii_case(&expected) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

/// The ASCII digits at `at`, leading zeros dropped (`0` for all zeros),
/// and the index after them. Kept as text, so a number too large for any
/// integer is still read whole.
fn digits(chars: &[char], at: usize) -> Option<(String, usize)> {
    let end = chars[at.min(chars.len())..]
        .iter()
        .position(|ch| !ch.is_ascii_digit())
        .map_or(chars.len(), |offset| at + offset);
    if end == at {
        return None;
    }
    let text: String = chars[at..end].iter().collect();
    let trimmed = text.trim_start_matches('0');
    let number = if trimmed.is_empty() { "0" } else { trimmed };
    Some((number.to_owned(), end))
}

/// The index after the whitespace at `at`.
fn spaces(chars: &[char], at: usize) -> usize {
    chars[at.min(chars.len())..]
        .iter()
        .position(|ch| !ch.is_whitespace())
        .map_or(chars.len(), |offset| at + offset)
}

/// Whether `ch` is a word character, as a regex `\w` reads it.
fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// `[1, 2, 3, 7]` as `R1–R3, R7`.
pub(super) fn ranges(numbers: &[u32]) -> String {
    let mut sorted = numbers.to_vec();
    sorted.sort_unstable();
    let mut parts: Vec<String> = Vec::new();
    let mut run: Option<(u32, u32)> = None;
    for number in sorted {
        run = match run {
            Some((first, last)) if number == last + 1 => Some((first, number)),
            Some((first, last)) => {
                parts.push(range(first, last));
                Some((number, number))
            }
            None => Some((number, number)),
        };
    }
    if let Some((first, last)) = run {
        parts.push(range(first, last));
    }
    parts.join(", ")
}

/// One run of rule numbers.
fn range(first: u32, last: u32) -> String {
    if first == last {
        format!("R{first}")
    } else {
        format!("R{first}–R{last}")
    }
}
