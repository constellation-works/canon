//! Path globs (docs/format.md §3.1): the grammar of a standard's `binds`
//! globs, an adopter's own and a profile key's `detect` globs, anchored at
//! the adopter's root. `*` and `?` stay inside one segment and `[...]` is a
//! class (`[!...]` negated); a whole segment `**` spans any number of
//! segments, none included, except as the last, where at least one must
//! remain.

/// What one position of a glob segment matches.
enum Token<'pattern> {
    /// `*`: any run of characters, none included.
    Star,
    /// `?`: any one character.
    Any,
    /// `[...]`: one character in the class, or outside it when negated.
    Class {
        /// The class opened with `!`.
        negated: bool,
        /// The members between the brackets, ranges included.
        body: &'pattern [char],
    },
    /// Any other character, itself.
    Literal(char),
}

impl Token<'_> {
    /// Whether this token, other than [`Token::Star`], matches `ch`.
    fn accepts(&self, ch: char) -> bool {
        match self {
            Self::Star => false,
            Self::Any => true,
            Self::Class { negated, body } => in_class(body, ch) != *negated,
            Self::Literal(literal) => *literal == ch,
        }
    }
}

/// Whether `glob` matches the file at `path`, both relative to the root.
#[must_use]
pub fn matches(glob: &str, path: &str) -> bool {
    let glob: Vec<&str> = glob.trim_matches('/').split('/').collect();
    let path: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    segments(&glob, &path, false)
}

/// Whether the segments of `glob` match the segments of `path`; with
/// `under`, whether they could match a file beneath it.
///
/// One pass over `path` carries the set of glob positions reachable so far,
/// so each glob segment is compared with each path segment at most once,
/// however many `**` the glob holds.
pub(crate) fn segments(glob: &[&str], path: &[&str], under: bool) -> bool {
    let end = glob.len();
    let mut reached = vec![false; end + 1];
    reached[0] = true;
    skip_globstars(glob, &mut reached);
    for part in path {
        let name: Vec<char> = part.chars().collect();
        let mut next = vec![false; end + 1];
        for (at, pattern) in glob.iter().enumerate() {
            if !reached[at] {
                continue;
            }
            if *pattern == "**" {
                next[at] = true;
                // The last `**` has spanned the segment it needs.
                next[at + 1] |= at + 1 == end;
            } else if segment(pattern, &name) {
                next[at + 1] = true;
            }
        }
        skip_globstars(glob, &mut next);
        if !next.contains(&true) {
            return false;
        }
        reached = next;
    }
    if under {
        // Whatever is left of the glob could match beneath the path.
        reached[..end].contains(&true)
    } else {
        reached[end]
    }
}

/// Reach the position after each reached `**`, which may span no segment
/// unless it is the last.
fn skip_globstars(glob: &[&str], reached: &mut [bool]) {
    for at in 1..glob.len() {
        reached[at] |= reached[at - 1] && glob[at - 1] == "**";
    }
}

/// Whether one glob segment matches one path segment.
///
/// Every token but `*` takes exactly one character, so on a mismatch only
/// the latest `*` needs to take one more. Each retry moves that `*` forward,
/// which bounds the work by the pattern's length times the name's.
fn segment(pattern: &str, name: &[char]) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let tokens = tokens(&pattern);
    let (mut at, mut taken) = (0, 0);
    // The token after the latest `*`, and the characters taken up to there.
    let mut retry: Option<(usize, usize)> = None;
    while taken < name.len() {
        match tokens.get(at) {
            Some(Token::Star) => {
                at += 1;
                retry = Some((at, taken));
            }
            Some(token) if token.accepts(name[taken]) => {
                at += 1;
                taken += 1;
            }
            Some(_) | None => {
                let Some((after, start)) = retry else {
                    return false;
                };
                at = after;
                taken = start + 1;
                retry = Some((at, taken));
            }
        }
    }
    tokens[at..]
        .iter()
        .all(|token| matches!(token, Token::Star))
}

/// The tokens of one glob segment. A `[` no `]` closes is a literal, and a
/// `]` first in a class is a member.
fn tokens(pattern: &[char]) -> Vec<Token<'_>> {
    let mut tokens = Vec::with_capacity(pattern.len());
    let mut at = 0;
    // Once one `[` is left open, no later one can be closed either.
    let mut closable = true;
    while let Some(ch) = pattern.get(at) {
        at += 1;
        let class = if *ch == '[' && closable {
            class(&pattern[at..])
        } else {
            None
        };
        tokens.push(match (ch, class) {
            (_, Some((token, length))) => {
                at += length;
                token
            }
            ('*', None) => Token::Star,
            ('?', None) => Token::Any,
            (literal, None) => {
                closable &= *literal != '[';
                Token::Literal(*literal)
            }
        });
    }
    tokens
}

/// The class opening `pattern` after its `[`, and the characters it spans up
/// to and with its `]`; `None` when no `]` closes it.
fn class(pattern: &[char]) -> Option<(Token<'_>, usize)> {
    let negated = matches!(pattern.first(), Some('!'));
    let start = usize::from(negated);
    let close = pattern
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, ch)| **ch == ']')
        .map(|(index, _)| index)?;
    let body = &pattern[start..close];
    Some((Token::Class { negated, body }, close + 1))
}

/// Whether `ch` is a member of the class `body`, alone or in a range.
fn in_class(body: &[char], ch: char) -> bool {
    let mut index = 0;
    while index < body.len() {
        if index + 2 < body.len() && body[index + 1] == '-' {
            if body[index] <= ch && ch <= body[index + 2] {
                return true;
            }
            index += 3;
        } else {
            if body[index] == ch {
                return true;
            }
            index += 1;
        }
    }
    false
}
