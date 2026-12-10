//! `CHANGELOG.md`: one top-level bullet per version, newest first or
//! oldest first, in the style the file already uses; editorial entries
//! beside them.

use super::{block_end, continued, splice, trim_back};
use crate::format::rule;

/// What the entry records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app::amend) enum Entry {
    /// A normative change opening `version`.
    Version(u32),
    /// A normative change joining `version`, which the working tree already
    /// holds uncommitted.
    Pending(u32),
    /// A change of wording; the version stays.
    Editorial,
}

/// One top-level bullet: its version, when it is a version entry, and
/// its lines.
struct Bullet {
    version: Option<u32>,
    start: usize,
    end: usize,
}

/// Write `text` as `entry`, dated `today`.
pub(in crate::app::amend) fn write(lines: &mut Vec<String>, entry: Entry, text: &str, today: &str) {
    let bullets = bullets(lines);
    let versions: Vec<&Bullet> = bullets
        .iter()
        .filter(|bullet| bullet.version.is_some())
        .collect();
    if let Entry::Pending(version) = entry
        && let Some(open) = versions
            .iter()
            .rfind(|bullet| bullet.version == Some(version))
    {
        let at = open.end;
        splice(lines, at..at, continued(&format!("  - {text}")));
        return;
    }
    let line = match entry {
        Entry::Version(version) | Entry::Pending(version) => {
            let style = versions
                .iter()
                .rev()
                .max_by_key(|bullet| bullet.version)
                .and_then(|bullet| lines.get(bullet.start))
                .map_or("", String::as_str);
            version_line(style, version, today, text)
        }
        Entry::Editorial => format!("- **Editorial ({today}, version unchanged):** {text}"),
    };
    let mut new: Vec<String> = line.split('\n').map(str::to_owned).collect();
    let at = if newest_first(lines, &bullets, &versions) {
        bullets.first().map_or(0, |first| first.start)
    } else if let Some(last) = bullets.last() {
        last.end
    } else {
        let at = trim_back(lines, lines.len());
        if at > 0 {
            new.insert(0, String::new());
        }
        at
    };
    splice(lines, at..at, new);
}

/// Each top-level bullet, in file order.
fn bullets(lines: &[String]) -> Vec<Bullet> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("- "))
        .map(|(start, line)| Bullet {
            version: rule::version_entry(line),
            start,
            end: block_end(lines, start),
        })
        .collect()
}

/// A version entry in the style of `style`, the newest one there.
fn version_line(style: &str, version: u32, date: &str, text: &str) -> String {
    let bare = style.strip_prefix("- **").is_some_and(|rest| {
        let digits = rest.len()
            - rest
                .trim_start_matches(|character: char| character.is_ascii_digit())
                .len();
        digits > 0
            && rest
                .get(digits..)
                .is_some_and(|tail| tail.starts_with("**"))
    });
    let prefixed = style
        .strip_prefix("- v")
        .is_some_and(|rest| rest.starts_with(|character: char| character.is_ascii_digit()));
    if bare {
        format!("- **{version}** ({date}): {text}")
    } else if prefixed {
        format!("- v{version} ({date}): {text}")
    } else {
        format!("- **v{version} ({date}):** {text}")
    }
}

/// Whether the file keeps its newest entry on top: by the versions of its
/// first and last version entries when they differ, else by the dates of
/// its first and last entries. One entry, or no evidence, means append.
fn newest_first(lines: &[String], bullets: &[Bullet], versions: &[&Bullet]) -> bool {
    if let (Some(first), Some(last)) = (versions.first(), versions.last())
        && first.version != last.version
    {
        return first.version > last.version;
    }
    let date_of = |bullet: Option<&Bullet>| {
        bullet
            .and_then(|bullet| lines.get(bullet.start))
            .and_then(|line| first_date(line))
    };
    if bullets.len() >= 2
        && let (Some(first), Some(last)) = (date_of(bullets.first()), date_of(bullets.last()))
        && first != last
    {
        return first > last;
    }
    false
}

/// The first `YYYY-MM-DD` in a line, standing as a word.
fn first_date(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    (0..bytes.len()).find_map(|start| {
        let candidate = line.get(start..start + 10)?;
        let shape = candidate.bytes().enumerate().all(|(at, byte)| {
            if at == 4 || at == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
        let word =
            |at: Option<&u8>| at.is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_');
        let bounded = word(start.checked_sub(1).and_then(|before| bytes.get(before)))
            && word(bytes.get(start + 10));
        (shape && bounded).then_some(candidate)
    })
}
