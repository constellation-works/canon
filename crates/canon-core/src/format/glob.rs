//! Path globs (docs/format.md §3.1): the grammar of a standard's `binds`
//! globs, an adopter's own and a profile key's `detect` globs, anchored at
//! the adopter's root. `*` and `?` stay inside one segment and `[...]` is a
//! class (`[!...]` negated); a whole segment `**` spans any number of
//! segments, none included, except as the last, where at least one must
//! remain.

/// Whether `glob` matches the file at `path`, both relative to the root.
#[must_use]
pub fn matches(glob: &str, path: &str) -> bool {
    let glob: Vec<&str> = glob.trim_matches('/').split('/').collect();
    let path: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    segments(&glob, &path, false)
}

/// Whether the segments of `glob` match the segments of `path`; with
/// `under`, whether they could match a file beneath it.
pub(crate) fn segments(glob: &[&str], path: &[&str], under: bool) -> bool {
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
