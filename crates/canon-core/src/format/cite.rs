//! Citations of rules in free text (docs/format.md §3.2): `STD-nn §Rn` in
//! its spellings, and a standard id alone. Pure; read by every app that
//! reads what a change or a repository cites.

/// The standard id `text` names, `STD-nn`, matched ignoring case, the
/// number read as two digits at least (`std-2` is `STD-02`); `None` when
/// it is not one.
pub fn standard_id(text: &str) -> Option<String> {
    let chars: Vec<char> = text.trim().chars().collect();
    let at = keyword(&chars, 0, "std-")?;
    let (number, end) = digits(&chars, at)?;
    (end == chars.len()).then(|| format!("STD-{number:0>2}"))
}

/// Each `(STD-nn, rule digits)` `text` cites, once, in the order first cited:
/// `STD-01 §R12`, `STD-07@20 §R4, R39`, `std-1 §r3 and §R5` (any case, the
/// id read as two digits at least, a version ignored).
pub fn citations(text: &str) -> Vec<(String, String)> {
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
