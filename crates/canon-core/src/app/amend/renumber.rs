//! `renumber` (docs/format.md §9.6): the one renumbering of standards.
//! Each moved standard's directory and rules file take the new number, its
//! version goes above every version that number carried, and no rule is
//! marked changed. `canon.toml` gains `[canon.renumbering]`, and a retired
//! standard whose number is given out again gains `until`. Inside the canon
//! a citation of a moved standard that names no version is rewritten, and
//! one of a retired standard whose number is given out is pinned to its
//! last version.
//!
//! Refused a second time, and the first time while an adopter the tool can
//! read still cites, without a version, a number about to be given out.

use super::change::{Change, Op};
use super::draft::Draft;
use super::edit::{invalid, refused, version};
use super::retire::RETIRED;
use super::text::{changelog, standard};
use super::{Amended, Error, Other};
use crate::composition::Ctx;
use crate::format::foresight::FILE as FORESIGHT;
use crate::format::index::{self, Facts};
use crate::format::{FileKind, cite, config, listing, part, retire, standard_id};
use crate::git::Repository;
use crate::worktree::Worktree;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The name canon-wide problems are reported under.
const CANON: &str = "canon";

/// One standard that takes a new number.
struct Move {
    /// Its id before.
    old: String,
    /// Its id after.
    new: String,
    /// Its directory before.
    from: String,
    /// Its directory after.
    to: String,
    /// The version it held.
    held: u32,
    /// The version it takes.
    version: u32,
}

/// The last version the retired standard `id` held, read from its last
/// text under `retired/`.
fn last_version(draft: &Draft, id: &str) -> Option<u32> {
    let prefix = format!("{RETIRED}/{id}-");
    let main = format!("/{id}.md");
    draft
        .tree
        .files
        .keys()
        .find(|path| path.starts_with(&prefix) && path.ends_with(&main))
        .and_then(|path| draft.text(path))
        .and_then(|text| version(&text))
}

/// The clone of the adopter `declared` under `clones`, the commit at its
/// `origin/<branch>` (`origin/HEAD` with no branch) and its vendored path
/// there, as `status` finds an adopter; `None` for one that cannot be read.
fn clone_of(
    clones: Option<&Path>,
    search_path: Option<OsString>,
    declared: &config::Adopter,
) -> Option<(Repository, String, String)> {
    let plain = config::beneath(&declared.name) && !declared.name.contains(['/', '\\', ':']);
    let path = clones.filter(|_| plain)?.join(&declared.name);
    if !Worktree::new(path.clone()).holds_git() {
        return None;
    }
    let reference = declared.branch.as_ref().map_or_else(
        || "origin/HEAD".to_owned(),
        |branch| format!("origin/{branch}"),
    );
    let repository = Repository::new(path, search_path);
    let commit = repository.commit(&reference).ok()?;
    let text = String::from_utf8(repository.read(&commit, config::FILE).ok()?).ok()?;
    let adopt = config::parse_up_to(&text, config::LATEST).ok()?.adopt?;
    Some((repository, commit, adopt.path))
}

/// Each adopter of the canon that still cites, without a version, a
/// number of `given`: the first such file of each, as one line. The second
/// list names each adopter that could not be read.
fn citing(
    ctx: &Ctx<'_>,
    draft: &Draft,
    clones: Option<&Path>,
    given: &BTreeSet<String>,
) -> Result<(Vec<String>, Vec<String>), Error> {
    let mut blocking = Vec::new();
    let mut unread = Vec::new();
    for adopter in &draft.canon.declaration.adopter {
        let Some((repository, commit, path)) =
            clone_of(clones, ctx.state().search_path().cloned(), adopter)
        else {
            unread.push(adopter.name.clone());
            continue;
        };
        let vendored = format!("{}/", path.trim_end_matches('/'));
        let mut found: Vec<(String, String)> = Vec::new();
        for cited in repository.cited_lines(&commit)? {
            if cited.path.starts_with(&vendored) {
                continue;
            }
            for id in cite::unversioned(&cited.line, given) {
                if !found.iter().any(|(_, held)| *held == id) {
                    found.push((cited.path.clone(), id));
                }
            }
        }
        for (path, id) in found {
            blocking.push(format!("{} cites {id} in {path}", adopter.name));
        }
    }
    Ok((blocking, unread))
}

/// The targets of `facts` rewritten by `rewrite`; whether any changed.
fn retarget(facts: &mut Facts, rewrite: &dyn Fn(&str) -> String) -> bool {
    let mut changed = false;
    for reach in facts.reach.values_mut() {
        for target in reach.moved_to.iter_mut().chain(&mut reach.moved_from) {
            let new = rewrite(target);
            if new != *target {
                *target = new;
                changed = true;
            }
        }
    }
    changed
}

/// `renumber`: write `change` into the canon in `dir`.
pub(super) fn renumber(
    ctx: &Ctx<'_>,
    dir: PathBuf,
    change: &Change,
    expected: Option<&str>,
) -> Result<Amended, Error> {
    let mut draft = Draft::open(ctx, dir, expected, Op::Renumber)?;
    let declared = draft.canon.declaration.clone();
    if let Some(done) = &declared.renumbering {
        return Err(refused(
            "renumber_done",
            format!(
                "canon.toml already holds [canon.renumbering], dated {}; the renumbering happens once and nothing was written",
                done.date
            ),
        ));
    }
    let map = change.map.clone().unwrap_or_default();
    let given: BTreeSet<String> = map.values().cloned().collect();
    let (tree_dirs, _) = draft.canon.directories();
    // What each number given out carried before: a retired standard's last
    // version, or nothing.
    let mut until: BTreeMap<String, u32> = BTreeMap::new();
    for new in &given {
        if tree_dirs.contains_key(new) {
            return Err(refused(
                "renumber_taken",
                format!(
                    "{new} is a live standard; the renumbering gives out a number no live standard holds"
                ),
            ));
        }
        if !declared.is_retired(new) {
            continue;
        }
        let last = last_version(&draft, new)
            .or_else(|| change.until.as_ref().and_then(|given| given.get(new).copied()))
            .ok_or_else(|| {
                refused(
                    "until_required",
                    format!(
                        "{new} was a standard and {}/{RETIRED}/ holds no last text of it; give its last version as until = {{ \"{new}\": <version> }}",
                        draft.canon.path
                    ),
                )
            })?;
        until.insert(new.clone(), last);
    }
    let mut moves = Vec::new();
    for (old, new) in &map {
        let book = draft.book(old, None)?;
        let slug = book
            .directory
            .strip_prefix(&format!("{old}-"))
            .unwrap_or_default();
        let floor = until.get(new).copied().unwrap_or(0);
        moves.push(Move {
            old: old.clone(),
            new: new.clone(),
            from: book.directory.clone(),
            to: format!("{new}-{slug}"),
            held: book.to_version,
            version: book.to_version.max(floor) + 1,
        });
    }
    let clones = change.clones.as_deref().map(|clones| {
        let path = Path::new(clones);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            draft.dir.join(path)
        }
    });
    let (blocking, unread) = citing(ctx, &draft, clones.as_deref(), &given)?;
    if let Some(first) = blocking.first() {
        let more = match blocking.len() - 1 {
            0 => String::new(),
            more => format!(" (and {more} more)"),
        };
        return Err(refused(
            "renumber_blocked",
            format!(
                "{first} without a version{more}; pin each citation to the version it meant, or drop it, then retry; nothing was written"
            ),
        ));
    }
    // Citations inside the canon: a retired standard whose number is given
    // out is pinned first, then each moved standard takes its new number.
    let pins: BTreeMap<String, String> = until
        .iter()
        .map(|(id, last)| (id.clone(), format!("{id}@{last}")))
        .collect();
    let rewrite = |text: &str| cite::renumbered(&cite::renumbered(text, &pins), &map);
    let prose: Vec<String> = draft
        .tree
        .files
        .iter()
        .filter(|(path, file)| {
            file.kind != FileKind::Other
                && !path.starts_with(&format!("{RETIRED}/"))
                && !path.ends_with("/CHANGELOG.md")
                && !path.ends_with(&format!("/{}", index::FILE))
                && !path.ends_with(&format!("/{}", listing::FILE))
                && (path.ends_with(".md") || path.as_str() == FORESIGHT)
        })
        .map(|(path, _)| path.clone())
        .collect();
    for path in prose {
        if let Some(text) = draft.text(&path) {
            let new = rewrite(&text);
            if new != text {
                draft.put(&path, &new);
            }
        }
    }
    // Directories and names, then each moved standard's version.
    let names: BTreeMap<&str, &str> = moves
        .iter()
        .map(|moved| (moved.from.as_str(), moved.to.as_str()))
        .collect();
    let paths: Vec<String> = draft.tree.files.keys().cloned().collect();
    for path in paths {
        let Some((directory, rest)) = path.split_once('/') else {
            continue;
        };
        let Some(moved) = moves.iter().find(|moved| moved.from == directory) else {
            continue;
        };
        let rest = if rest == format!("{}.md", moved.old) {
            format!("{}.md", moved.new)
        } else {
            rest.to_owned()
        };
        if let Some(file) = draft.tree.files.remove(&path) {
            draft
                .tree
                .files
                .insert(format!("{}/{rest}", moved.to), file);
        }
    }
    let mains: Vec<String> = draft
        .tree
        .files
        .keys()
        .filter(|path| {
            path.split_once('/').is_some_and(|(directory, file)| {
                standard_id(directory).is_some_and(|id| file == format!("{id}.md"))
            })
        })
        .cloned()
        .collect();
    for path in mains {
        let mut lines = draft.lines(&path);
        let close = lines
            .iter()
            .skip(1)
            .position(|line| line.trim_end() == "---")
            .map_or(0, |at| at + 1);
        for line in lines.iter_mut().take(close) {
            for (from, to) in &names {
                if line.contains(from) {
                    *line = line.replace(from, to);
                }
            }
            if let Some(successor) = line.strip_prefix("successor:")
                && let Some(new) = map.get(successor.trim())
            {
                *line = format!("successor: {new}");
            }
        }
        draft.put_lines(&path, &lines);
    }
    let entry_text = change.changelog_text(&[]);
    let today = draft.today.clone();
    for moved in &moves {
        let main = format!("{}/{}.md", moved.to, moved.new);
        let mut lines = draft.lines(&main);
        for line in &mut lines {
            let placeholder = format!("{}@<version>", moved.old);
            if line.contains(&placeholder) {
                *line = line.replace(&placeholder, &format!("{}@<version>", moved.new));
            }
        }
        standard::stamp(&mut lines, moved.version, &today)
            .map_err(|reason| invalid(&moved.old, &reason))?;
        draft.put_lines(&main, &lines);
        let log = format!("{}/CHANGELOG.md", moved.to);
        let mut lines = draft.lines(&log);
        changelog::write(
            &mut lines,
            changelog::Entry::Version(moved.version),
            &entry_text,
            &today,
        );
        draft.put_lines(&log, &lines);
    }
    // rules.toml targets and the generated listings.
    let target = |text: &str| rewrite(text);
    let directories: BTreeMap<String, String> = draft
        .tree
        .files
        .keys()
        .filter_map(|path| path.split_once('/'))
        .filter_map(|(directory, _)| Some((standard_id(directory)?, directory.to_owned())))
        .collect();
    for (id, directory) in &directories {
        let file = format!("{directory}/{}", index::FILE);
        let Some(held) = draft.text(&file) else {
            continue;
        };
        let Ok(mut facts) = index::parse_facts(&held) else {
            continue;
        };
        let parts = part::parts(&draft.tree, directory, &format!("{id}.md"));
        if retarget(&mut facts, &target) {
            let order: Vec<u32> = parts
                .iter()
                .flat_map(|part| part.rules.iter().map(|bullet| bullet.number))
                .collect();
            draft.put(&file, &index::render_facts(&facts, &order));
        }
        let listed = format!("{directory}/{}", listing::FILE);
        if draft.text(&listed).is_some() {
            draft.put(&listed, &listing::render(id, &parts, &facts));
        }
    }
    // canon.toml: the retired entries, then the table.
    let mut retired = declared.retired.clone();
    for entry in &mut retired {
        if entry.until.is_none()
            && let Some(last) = until.get(&entry.id)
        {
            entry.until = Some(*last);
        }
        if let Some(new) = entry.into.as_ref().and_then(|into| map.get(into)) {
            entry.into = Some(new.clone());
        }
        for targets in entry.rules.iter_mut().flat_map(BTreeMap::values_mut) {
            for held in targets {
                *held = target(held);
            }
        }
    }
    let mut config = draft.config.clone();
    if retired != declared.retired {
        config = retire::set_retired(&config, &retired)
            .map_err(|reason| invalid("canon.toml", &reason))?;
    }
    draft.config =
        retire::renumber(&config, &today, &map).map_err(|reason| invalid("canon.toml", &reason))?;
    let mut affected: Vec<&str> = vec![CANON];
    affected.extend(moves.iter().map(|moved| moved.new.as_str()));
    let files = draft.publish(&[], &affected)?;
    let pairs: Vec<String> = moves
        .iter()
        .map(|moved| format!("{} is now {}", moved.old, moved.new))
        .collect();
    let mut follow_up = vec![
        format!(
            "Show the diff to the owner, then commit the renumbering whole ({}); amend commits nothing and the renumbering cannot be run again.",
            pairs.join(", ")
        ),
        format!(
            "A citation written before {today} keeps its meaning: one with a version at or below a retired standard's last still names it, and canon resolve --as-of <date> reads one without a version as written on that date."
        ),
        "Each adopter rewrites its citations of a moved number that name no version when it \
         takes the renumbering."
            .to_owned(),
    ];
    if !unread.is_empty() {
        follow_up.push(format!(
            "Not read, so not checked for a citation without a version of a number given out: {}; give clones, the directory holding their clones, to check them.",
            unread.join(", ")
        ));
    }
    Ok(Amended {
        dir: draft.dir.clone(),
        standard: CANON.to_owned(),
        op: Op::Renumber,
        rules: Vec::new(),
        directory: draft.canon.path.clone(),
        from_version: 0,
        to_version: 0,
        pending: false,
        files,
        warnings: Vec::new(),
        follow_up,
        others: moves
            .iter()
            .map(|moved| Other {
                standard: moved.new.clone(),
                directory: draft.canon.at(&moved.to),
                from_version: moved.held,
                to_version: moved.version,
            })
            .collect(),
    })
}
