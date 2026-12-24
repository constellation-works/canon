//! Masks secret values, header credentials and key shapes in text; imports no sibling modules.
//!
//! Pure: the one redactor every free-text persistence boundary passes through
//! — inbox writes, inbox-to-amend drafts, and captured subprocess diagnostics
//! (STD-05 R13, R14).

use cw_app::Env;

/// What a masked live value or provider key becomes. `from_env` keeps only
/// values of at least [`MIN_VALUE_CHARS`] characters (`with_values` does not
/// filter), and a provider key is longer than this, so the mask does not
/// outgrow either. An `Authorization` header credential or bearer token is
/// masked by [`mask_for`] instead, which cuts this mask to a shorter token.
const MASK: &str = "***";

/// A value shorter than this is not masked: a short value is a word, and
/// masking it would mask every ordinary use of the word (STD-05 R14).
const MIN_VALUE_CHARS: usize = 8;

/// Common words that are not credential values even when an environment
/// variable with a secret-bearing name holds one (STD-05 R14).
const ORDINARY_VALUES: [&str; 14] = [
    "authentication",
    "authorization",
    "credential",
    "credentials",
    "definitely",
    "development",
    "example",
    "password",
    "passwords",
    "placeholder",
    "production",
    "secret",
    "secrets",
    "token",
];

/// The variables whose live values are masked wherever they appear: the
/// credentials an operator's agent and git tooling keep in the environment.
/// A secret under another name is caught only when it has a known shape.
pub(crate) const SECRET_VARS: [&str; 13] = [
    "ANTHROPIC_API_KEY",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GITLAB_TOKEN",
    "GOOGLE_API_KEY",
    "NPM_TOKEN",
    "OPENAI_API_KEY",
    "SLACK_BOT_TOKEN",
    "SLACK_TOKEN",
];

/// The provider key prefixes masked: each is long enough that an ordinary
/// identifier does not reach it.
const SHAPES: [Shape; 15] = [
    Shape::at_least("sk-ant-", 20),
    Shape::at_least("sk-proj-", 20),
    Shape::at_least("sk-", 32),
    Shape::at_least("ghp_", 30),
    Shape::at_least("gho_", 30),
    Shape::at_least("ghu_", 30),
    Shape::at_least("ghs_", 30),
    Shape::at_least("ghr_", 30),
    Shape::at_least("github_pat_", 30),
    Shape::at_least("glpat-", 20),
    Shape::at_least("xoxb-", 20),
    Shape::at_least("xoxp-", 20),
    Shape::exactly("AKIA", 16),
    Shape::exactly("ASIA", 16),
    Shape::exactly("AIza", 35),
];

/// The header whose credential is masked.
const NAME: &str = "authorization";

/// The scheme words of an `Authorization` header whose credential is masked.
const SCHEMES: [&str; 4] = [BEARER, "basic", "token", "apikey"];

/// The scheme word whose token is masked without a header name too.
const BEARER: &str = "bearer";

/// What may quote a header's name, value or token: a backslash is part of a
/// quote inside a quoted string.
const QUOTES: [char; 4] = ['"', '\'', '`', '\\'];

/// A credential shape: a token that starts with `prefix`, holds only
/// characters of a token, and has at least `min` characters after it.
struct Shape {
    prefix: &'static str,
    min: usize,
    exact: bool,
}

impl Shape {
    const fn at_least(prefix: &'static str, min: usize) -> Self {
        Self {
            prefix,
            min,
            exact: false,
        }
    }

    const fn exactly(prefix: &'static str, len: usize) -> Self {
        Self {
            prefix,
            min: len,
            exact: true,
        }
    }

    fn matches(&self, token: &str) -> bool {
        let Some(rest) = token.strip_prefix(self.prefix) else {
            return false;
        };
        let len = rest.chars().count();
        if self.exact {
            len == self.min
        } else {
            len >= self.min
        }
    }
}

/// The latest run of token characters read. Header names and separators can
/// stand inside one run, so each header in it asks about a later part of the
/// same run; remembering it keeps the scan linear.
#[derive(Default)]
struct Runs {
    start: usize,
    end: usize,
    /// Where the run's last digit and last capital are.
    digit: Option<usize>,
    capital: Option<usize>,
}

impl Runs {
    /// Where the run at `from` in `text` ends, and whether it looks generated
    /// rather than written: at least [`MIN_VALUE_CHARS`] long, with a digit or
    /// a capital after its first letter.
    fn at(&mut self, text: &str, from: usize) -> (usize, bool) {
        if !(self.start..self.end).contains(&from) {
            let token = &text.as_bytes()[from..from + run(&text[from..])];
            let last = |is: fn(&u8) -> bool| token.iter().rposition(is).map(|at| from + at);
            *self = Self {
                start: from,
                end: from + token.len(),
                digit: last(u8::is_ascii_digit),
                capital: last(u8::is_ascii_uppercase),
            };
        }
        let generated =
            self.digit.is_some_and(|at| at >= from) || self.capital.is_some_and(|at| at > from);
        (self.end, generated && self.end - from >= MIN_VALUE_CHARS)
    }
}

/// The redactor: the live values it masks, and the shapes it always masks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Redactor {
    values: Vec<String>,
}

impl Redactor {
    /// A redactor for the live values `env` holds under [`SECRET_VARS`].
    pub(crate) fn from_env(env: &Env) -> Self {
        let values = SECRET_VARS
            .iter()
            .filter_map(|name| env.var(name)?.to_str())
            .filter(|value| value.chars().count() >= MIN_VALUE_CHARS)
            .filter(|value| !ordinary_value(value))
            .map(str::to_owned);
        Self::with_values(values)
    }

    /// A redactor that masks these values, the longest first so a value
    /// that holds another is masked whole.
    pub(crate) fn with_values(values: impl IntoIterator<Item = String>) -> Self {
        let mut values: Vec<String> = values.into_iter().collect();
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        Self { values }
    }

    /// `text` with every live secret value, header credential and provider key
    /// masked.
    pub(crate) fn text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for value in &self.values {
            out = mask_value(&out, value);
        }
        mask_shapes(&mask_bearer(&mask_authorization(&out)))
    }
}

/// Whether `ch` can be part of an identifier or a word.
fn word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Whether `value` is a common ordinary word, rather than a credential.
fn ordinary_value(value: &str) -> bool {
    value.chars().all(char::is_alphabetic)
        && ORDINARY_VALUES
            .iter()
            .any(|ordinary| value.eq_ignore_ascii_case(ordinary))
}

/// Whether `ch` can be part of a provider key.
fn token(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'
}

/// `text` with each whole occurrence of `value` masked. An occurrence inside
/// a longer word is left: it is part of an ordinary identifier.
fn mask_value(text: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (start, _) in text.match_indices(value) {
        if start < last {
            continue;
        }
        let end = start + value.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        let first = value.chars().next();
        let final_ch = value.chars().next_back();
        let glued = before.is_some_and(word) && first.is_some_and(word)
            || after.is_some_and(word) && final_ch.is_some_and(word);
        if glued {
            continue;
        }
        out.push_str(&text[last..start]);
        out.push_str(MASK);
        last = end;
    }
    out.push_str(&text[last..]);
    out
}

/// What a token of `len` bytes becomes: [`MASK`], cut to `len` when the token
/// is shorter, so masking a one- or two-character token never lengthens its
/// field.
fn mask_for(len: usize) -> &'static str {
    &MASK[..len.min(MASK.len())]
}

/// `text` with the credential of each `Authorization` header masked, however
/// the header is quoted, spaced or folded (see [`credential`]).
fn mask_authorization(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut runs = Runs::default();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (start, _) in lower.match_indices(NAME) {
        if text[..start].chars().next_back().is_some_and(word) {
            continue;
        }
        // A name inside a run already masked still starts a header, whose
        // credential may stand after that run.
        if let Some(secret) = credential(text, &lower, start + NAME.len(), &mut runs)
            .filter(|secret| secret.start >= last)
        {
            out.push_str(&text[last..secret.start]);
            out.push_str(mask_for(secret.len()));
            last = secret.end;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Where the credential is in the header whose name ends at `name_end` of
/// `text`, with `lower` its lower case. The value starts after `:` or `=`, or
/// after a comma that follows a quoted name, and must begin with one of
/// [`SCHEMES`]. Each scheme word that a gap and more text follow is part of
/// the scheme, so the credential is the run after the last of them.
///
/// After `Bearer` any run is the credential, unless a comma or an unfolded
/// break stands in any gap ([`unfolded`]): then, as after another scheme, the
/// words can be prose, so the run must look like one ([`Runs`]). Right after an
/// unfolded break the run can also be the name of the next header
/// ([`header_name`]), which is no credential.
fn credential(
    text: &str,
    lower: &str,
    name_end: usize,
    runs: &mut Runs,
) -> Option<std::ops::Range<usize>> {
    let named = lower[name_end..].trim_start_matches(QUOTES);
    let quoted = named.len() < lower.len() - name_end;
    let value = named
        .trim_start_matches([' ', '\t'])
        .strip_prefix(|ch| ch == ':' || ch == '=' || ch == ',' && quoted)?;
    let start = lower.len() - value.len();
    let mut from = lower.len()
        - value
            .trim_start_matches(|ch: char| ch.is_whitespace() || QUOTES.contains(&ch))
            .len();
    let mut certain = false;
    let mut first = true;
    let mut broken = false;
    while let Some(scheme) = SCHEMES.into_iter().find(|scheme| {
        lower[from..]
            .strip_prefix(scheme)
            .is_some_and(|rest| !rest.starts_with(word))
    }) {
        let end = from + scheme.len();
        let next = gap_end(lower, end);
        if next == end && !first {
            // Nothing sets it off from what follows: it is the token itself.
            break;
        }
        if next == end || !lower[next..].starts_with(run_char) {
            return None;
        }
        certain = (certain || scheme == BEARER) && !lower[end..next].contains(',');
        broken = unfolded(&lower[end..next]);
        from = next;
        first = false;
    }
    if first {
        return None;
    }
    certain = certain && !unfolded(&lower[start..from]);
    let (end, random) = runs.at(text, from);
    if broken && header_name(&text[from..end], &text[end..]) {
        return None;
    }
    (end > from && (certain || random)).then_some(from..end)
}

/// Whether `run`, with `after` the text behind it, is a header's name such as
/// `User-Agent`: letters and at least one hyphen, then `:`. A name that holds a
/// digit is not told apart from a token.
fn header_name(run: &str, after: &str) -> bool {
    after.starts_with(':')
        && run.contains('-')
        && run
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'-')
}

/// Whether `text` holds a line break that does not fold a header: one that no
/// space or tab follows, so the header ended there. A blank line is two.
fn unfolded(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find(['\r', '\n']) {
        rest = &rest[at..];
        rest = rest.strip_prefix("\r\n").unwrap_or(&rest[1..]);
        if !rest.starts_with([' ', '\t']) {
            return true;
        }
    }
    false
}

/// Where the gap after a scheme word that ends at `end` ends: spaces, tabs,
/// `:`, `=`, commas and line breaks, then the quotes that open what comes
/// next. A break without an indent is crossed like one before the scheme
/// word; [`credential`] treats either as uncertain (see [`unfolded`]). `end`
/// itself when there is no gap; a quote right after the word closes it.
fn gap_end(text: &str, end: usize) -> usize {
    let mut rest = &text[end..];
    loop {
        rest = rest.trim_start_matches([' ', '\t', ':', '=', ',']);
        let after = rest.trim_start_matches(['\r', '\n']);
        if after.len() == rest.len() {
            break;
        }
        rest = after;
    }
    if rest.len() < text.len() - end {
        rest = rest
            .trim_start_matches(QUOTES)
            .trim_start_matches([' ', '\t']);
    }
    text.len() - rest.len()
}

/// How many bytes at the start of `text` can be part of a header's token.
fn run(text: &str) -> usize {
    text.find(|ch| !run_char(ch)).unwrap_or(text.len())
}

/// Whether `ch` can be part of a header's token.
fn run_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || "._~+/=-".contains(ch)
}

/// `text` with the token of each `Bearer <token>` outside a header masked. The
/// token follows one or more spaces or tabs after `Bearer`, which are kept,
/// and so does any repeat of the scheme word that such a run sets off from it:
/// `Bearer bearer <token>` masks `<token>` (see [`token_start`]). The token
/// holds a digit: `Bearer authentication` is prose.
fn mask_bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    // Where the token of the latest scheme word starts. A repeat before it
    // names the same token, so skipping it keeps the scan linear.
    let mut scanned = 0;
    for (start, _) in lower.match_indices(BEARER) {
        if start < last.max(scanned) || text[..start].chars().next_back().is_some_and(word) {
            continue;
        }
        let scheme_end = start + BEARER.len();
        let from = token_start(text, scheme_end);
        scanned = from;
        if from == scheme_end {
            continue;
        }
        let len = run(&text[from..]);
        let secret = &text[from..from + len];
        if len >= MIN_VALUE_CHARS && secret.bytes().any(|byte| byte.is_ascii_digit()) {
            out.push_str(&text[last..from]);
            out.push_str(mask_for(len));
            last = from + len;
        }
    }
    out.push_str(&text[last..]);
    out
}

/// Where the bearer token after the scheme word that ends at `scheme_end`
/// starts. A repeat of the scheme word is part of the scheme when a space or
/// tab sets it off from what precedes it and a space or tab follows it, so the
/// token starts after the repeat: `Bearer bearer <token>` names `<token>`. A
/// repeat glued to what follows, such as `bearer99999`, is the token itself,
/// and `scheme_end` is returned when no space or tab follows the scheme word.
fn token_start(text: &str, scheme_end: usize) -> usize {
    let mut end = scheme_end;
    loop {
        let rest = text[end..].trim_start_matches([' ', '\t']);
        let from = text.len() - rest.len();
        let repeat = from > end
            && rest
                .get(..BEARER.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(BEARER))
            && rest[BEARER.len()..].starts_with([' ', '\t']);
        if !repeat {
            return from;
        }
        end = from + BEARER.len();
    }
}

/// `text` with each whole token of a provider key shape masked. A token is a
/// run of key characters; a run that merely contains a prefix, such as
/// `task-sk-...`, is an ordinary identifier and stays.
fn mask_shapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if SHAPES.iter().any(|shape| shape.matches(run)) {
            out.push_str(MASK);
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for ch in text.chars() {
        if token(ch) {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush(&mut run, &mut out);
    out
}
