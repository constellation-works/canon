//! Masks secret values, bearer tokens and key shapes in text; imports no sibling modules.
//!
//! Pure: the one redactor every free-text persistence boundary passes through
//! — inbox writes, inbox-to-amend drafts, and captured subprocess diagnostics
//! (STD-05 R13, R14).

use cw_app::Env;

/// What a masked live value or provider key becomes. `from_env` keeps only
/// values of at least [`MIN_VALUE_CHARS`] characters (`with_values` does not
/// filter), and a provider key is longer than this, so the mask does not
/// outgrow either. A bearer token is masked by [`mask_for`] instead, which
/// cuts this mask to a shorter token.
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

    /// `text` with every live secret value, bearer token and provider key
    /// masked.
    pub(crate) fn text(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for value in &self.values {
            out = mask_value(&out, value);
        }
        mask_shapes(&mask_bearer(&out))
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

/// `text` with the token of each `Bearer <token>` header masked. The token
/// follows one or more spaces or tabs after `Bearer`, which are kept, and so
/// does any repeat of the scheme word that such a run sets off from it:
/// `Bearer bearer <token>` masks `<token>` (see [`token_start`]). A standalone
/// token holds a digit: `Bearer authentication` is prose.
fn mask_bearer(text: &str) -> String {
    const SCHEME: &str = "bearer";
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    // Where the token of the latest scheme word starts. A repeat before it
    // names the same token, so skipping it keeps the scan linear.
    let mut scanned = 0;
    for (start, _) in lower.match_indices(SCHEME) {
        if start < last.max(scanned) || text[..start].chars().next_back().is_some_and(word) {
            continue;
        }
        let scheme_end = start + SCHEME.len();
        let from = token_start(text, scheme_end);
        scanned = from;
        if from == scheme_end {
            continue;
        }
        let authorization_header = lower[..start]
            .trim_end()
            .strip_suffix("authorization:")
            .is_some_and(|prefix| prefix.chars().next_back().is_none_or(|ch| !word(ch)));
        let len = text[from..]
            .find(|ch: char| !(ch.is_ascii_alphanumeric() || "._~+/=-".contains(ch)))
            .unwrap_or(text.len() - from);
        let secret = &text[from..from + len];
        if len > 0
            && (authorization_header
                || len >= MIN_VALUE_CHARS && secret.bytes().any(|byte| byte.is_ascii_digit()))
        {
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
    const SCHEME: &str = "bearer";
    let mut end = scheme_end;
    loop {
        let rest = text[end..].trim_start_matches([' ', '\t']);
        let from = text.len() - rest.len();
        let repeat = from > end
            && rest
                .get(..SCHEME.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(SCHEME))
            && rest[SCHEME.len()..].starts_with([' ', '\t']);
        if !repeat {
            return from;
        }
        end = from + SCHEME.len();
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
