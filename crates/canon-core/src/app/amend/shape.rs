//! The shape of a format 2 change (docs/reference.md, *Amend*): which fields
//! each op needs and takes, checked before any canon is read.

use super::Error;
use super::change::{COMMON, Change, Op, has_lead, invalid, new_rule_facts, one_line};
use crate::format::adopt::is_standard_id;
use crate::format::{principle, rule, vocabulary};

/// What a `subgroup` change does.
pub(super) const SUBGROUP_ACTIONS: [&str; 4] = ["create", "activate", "deprecate", "retire"];

/// What a `principle` change does.
pub(super) const ACTIONS: [&str; 4] = ["add", "reword", "move", "retire"];

/// Every field of a change with whether it is given.
fn given(change: &Change) -> Vec<(&'static str, bool)> {
    vec![
        ("standard", change.standard.is_some()),
        ("expect_version", change.expect_version.is_some()),
        ("rule", change.rule.is_some()),
        ("absorbs", change.absorbs.is_some()),
        ("cluster", change.cluster.is_some()),
        ("text", change.text.is_some()),
        ("why", change.why.is_some()),
        ("check", change.check.is_some()),
        ("kind", change.kind.is_some()),
        ("script", change.script.is_some()),
        ("partial", change.partial.is_some()),
        ("origin", change.origin.is_some()),
        ("refs", change.refs.is_some()),
        ("exemplar", change.exemplar.is_some()),
        ("binds", change.binds.is_some()),
        ("changelog", change.changelog.is_some()),
        ("source", change.source.is_some()),
        ("slug", change.slug.is_some()),
        ("title", change.title.is_some()),
        ("summary", change.summary.is_some()),
        ("intro", change.intro.is_some()),
        ("applies_to", change.applies_to.is_some()),
        ("tags", change.tags.is_some()),
        ("related", change.related.is_some()),
        ("rules", change.rules.is_some()),
        ("from", change.from.is_some()),
        ("subgroup", change.subgroup.is_some()),
        ("realizes", change.realizes.is_some()),
        ("to", change.to.is_some()),
        ("status", change.status.is_some()),
        ("successor", change.successor.is_some()),
        ("concern", change.concern.is_some()),
        ("action", change.action.is_some()),
        ("principle", change.principle.is_some()),
        ("refines", change.refines.is_some()),
        ("before", change.before.is_some()),
        ("replaced_by", change.replaced_by.is_some()),
        ("successors", change.successors.is_some()),
        ("relocated", change.relocated.is_some()),
        ("into", change.into.is_some()),
        ("map", change.map.is_some()),
        ("until", change.until.is_some()),
        ("clones", change.clones.is_some()),
    ]
}

/// The fields `op` needs and the further fields it takes.
fn fields(op: Op) -> (&'static [&'static str], &'static [&'static str]) {
    match op {
        Op::Convert => (
            &["standard", "expect_version", "concern", "changelog"],
            &["status", "source"],
        ),
        Op::Place => (
            &["standard", "expect_version", "rule", "changelog"],
            &["subgroup", "cluster", "realizes", "source"],
        ),
        Op::Transfer => (
            &["standard", "expect_version", "rule", "to", "changelog"],
            &[
                "cluster", "subgroup", "realizes", "text", "why", "check", "source",
            ],
        ),
        Op::Split => (
            &[
                "standard",
                "expect_version",
                "rule",
                "text",
                "rules",
                "changelog",
            ],
            &["source"],
        ),
        Op::Subgroup => (
            &[
                "standard",
                "expect_version",
                "subgroup",
                "action",
                "changelog",
            ],
            &["title", "status", "tags", "binds", "source"],
        ),
        Op::Status => (
            &["standard", "expect_version", "status", "changelog"],
            &["successor", "source"],
        ),
        Op::Principle => (
            &["action", "expect_version", "changelog"],
            &[
                "principle",
                "title",
                "text",
                "before",
                "replaced_by",
                "why",
                "source",
            ],
        ),
        Op::Renumber => (&["map", "changelog"], &["until", "clones", "source"]),
        Op::RetireStandard => (
            &["standard", "expect_version", "successors", "changelog"],
            &["relocated", "into", "source"],
        ),
        Op::Create | Op::Add | Op::Change | Op::Retire | Op::Merge | Op::Editorial => (&[], &[]),
    }
}

/// Refuse a change that lacks a field of `needs` or gives one outside
/// `needs` and `takes`.
fn within(change: &Change, name: &str, needs: &[&str], takes: &[&str]) -> Result<(), Error> {
    let given = given(change);
    let missing: Vec<&str> = needs
        .iter()
        .copied()
        .filter(|key| !given.iter().any(|(name, found)| name == key && *found))
        .collect();
    if !missing.is_empty() {
        return Err(invalid(&format!("{name} needs {}", missing.join(", "))));
    }
    let extra = given
        .iter()
        .find(|(key, found)| *found && !needs.contains(key) && !takes.contains(key));
    if let Some((key, _)) = extra {
        return Err(invalid(&format!(
            "{name} takes no {key}; it takes {}",
            needs
                .iter()
                .chain(takes)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    Ok(())
}

/// Check one-line values every op shares.
fn lines(change: &Change) -> Result<(), Error> {
    for (key, value) in [
        ("text", &change.text),
        ("why", &change.why),
        ("changelog", &change.changelog),
        ("check", &change.check),
        ("source", &change.source),
        ("title", &change.title),
        ("concern", &change.concern),
        ("cluster", &change.cluster),
        ("clones", &change.clones),
    ] {
        one_line(key, value.as_deref(), false)?;
        if value.as_deref().is_some_and(str::is_empty) {
            return Err(invalid(&format!("{key} is empty")));
        }
    }
    for tag in change.tags.iter().flatten() {
        one_line("tags entry", Some(tag), false)?;
    }
    for item in change.related.iter().flatten() {
        one_line("related entry", Some(item), false)?;
    }
    Ok(())
}

/// Check what `op` needs of `change`, before anything is read.
pub(super) fn of(change: &Change, op: Op) -> Result<(), Error> {
    if op.structural() {
        return check(change, op);
    }
    if op != Op::Create && change.principle.is_some() {
        change.check_classic()?;
        return own_principle(change, op);
    }
    change.check_shape(op)
}

/// Check the shape of a change whose `op` is one format 2 adds.
fn check(change: &Change, op: Op) -> Result<(), Error> {
    let (needs, takes) = fields(op);
    within(change, op.name(), needs, takes)?;
    lines(change)?;
    if let Some(named) = &change.rule
        && rule::parse_rule_number(named).is_none()
    {
        return Err(invalid(&format!(
            "rule {named:?} is not a rule such as R12"
        )));
    }
    if let Some(id) = &change.standard
        && !is_standard_id(id)
    {
        return Err(invalid(&format!(
            "standard {id:?} is not a standard id such as STD-13"
        )));
    }
    if change.text.as_deref().is_some_and(has_lead) {
        return Err(invalid("text is the words only; the tool writes the lead"));
    }
    let subgroup = change.subgroup.as_deref();
    if let Some(key) = subgroup
        && !vocabulary::is_key(key)
    {
        return Err(invalid(&format!(
            "subgroup {key:?} is not a profile key such as rust"
        )));
    }
    if op != Op::Place && subgroup == Some(COMMON) {
        return Err(invalid(
            "subgroup common names the common part for place only; omit subgroup",
        ));
    }
    realizes(change)?;
    match op {
        Op::Convert => status(change, &["draft", "active"]),
        Op::Place => {
            if subgroup.is_none() && change.cluster.is_none() {
                return Err(invalid(
                    "place needs subgroup (a profile key, or common) or cluster: where the rule goes",
                ));
            }
            Ok(())
        }
        Op::Transfer => {
            let to = change.to.as_deref().unwrap_or_default();
            if !is_standard_id(to) {
                return Err(invalid(&format!(
                    "to {to:?} is not a standard id such as STD-13"
                )));
            }
            if change.standard.as_deref() == Some(to) {
                return Err(invalid(
                    "transfer moves a rule to another standard; use place inside one",
                ));
            }
            Ok(())
        }
        Op::Split => split(change),
        Op::Subgroup => {
            let action = change.action.as_deref().unwrap_or_default();
            if !SUBGROUP_ACTIONS.contains(&action) {
                return Err(invalid(&format!(
                    "action {action:?} is not one of {}",
                    SUBGROUP_ACTIONS.join(", ")
                )));
            }
            let drafted = change.title.is_some()
                || change.status.is_some()
                || change.tags.is_some()
                || change.binds.is_some();
            if action != "create" && drafted {
                return Err(invalid(
                    "title, status, tags and binds describe a new subgroup; they apply to action create",
                ));
            }
            if let Some(binds) = &change.binds {
                binds.check()?;
            }
            status(change, &["draft", "active"])
        }
        Op::Status => {
            status(change, &["active", "deprecated"])?;
            if let Some(successor) = &change.successor {
                if !is_standard_id(successor) {
                    return Err(invalid(&format!(
                        "successor {successor:?} is not a standard id such as STD-13"
                    )));
                }
                if change.status.as_deref() != Some("deprecated") {
                    return Err(invalid(
                        "successor names the standard that replaces a deprecated one",
                    ));
                }
            }
            Ok(())
        }
        Op::Principle => canon_principle(change),
        Op::Renumber => renumber(change),
        Op::RetireStandard => retire_standard(change),
        Op::Create | Op::Add | Op::Change | Op::Retire | Op::Merge | Op::Editorial => Ok(()),
    }
}

/// Check `realizes`: each a rule such as `R3`.
fn realizes(change: &Change) -> Result<(), Error> {
    for target in change.realizes.iter().flatten() {
        if rule::parse_rule_number(target).is_none() {
            return Err(invalid(&format!(
                "realizes entry {target:?} is not a rule of the standard such as R3"
            )));
        }
    }
    Ok(())
}

/// Check `status` against the statuses the op can give.
fn status(change: &Change, allowed: &[&str]) -> Result<(), Error> {
    match change.status.as_deref() {
        Some(status) if !allowed.contains(&status) => Err(invalid(&format!(
            "status {status:?} is not one of {}",
            allowed.join(", ")
        ))),
        Some(_) | None => Ok(()),
    }
}

/// Check `split`: `rules` holds the one rule split off.
fn split(change: &Change) -> Result<(), Error> {
    let rules = change.rules.as_deref().unwrap_or_default();
    let [new] = rules else {
        return Err(invalid(
            "split needs rules to hold exactly one rule, the one split off; text is what the original keeps",
        ));
    };
    for (key, value) in [
        ("rules[0].text", Some(new.text.as_str())),
        ("rules[0].why", new.why.as_deref()),
        ("rules[0].check", new.check.as_deref()),
        ("rules[0].cluster", new.cluster.as_deref()),
        ("rules[0].script", new.script.as_deref()),
    ] {
        one_line(key, value, false)?;
    }
    for reference in new.refs.iter().flatten() {
        one_line("rules[0].refs entry", Some(reference), false)?;
    }
    if new.text.is_empty() || has_lead(&new.text) {
        return Err(invalid(
            "rules[0].text is the new rule's words only; the tool writes the lead",
        ));
    }
    new_rule_facts(
        "rules[0]",
        new.origin,
        new.kind,
        new.why.as_deref(),
        new.check.as_deref(),
    )
}

/// Check a `principle` change: a canon principle added, reworded, moved or
/// retired.
fn canon_principle(change: &Change) -> Result<(), Error> {
    let action = change.action.as_deref().unwrap_or_default();
    if !ACTIONS.contains(&action) {
        return Err(invalid(&format!(
            "action {action:?} is not one of {}",
            ACTIONS.join(", ")
        )));
    }
    let named = |key: &str, value: Option<&str>| match value {
        Some(id) if principle::parse_id(id).is_none() => Err(invalid(&format!(
            "{key} {id:?} is not a canon principle such as CP-3"
        ))),
        Some(_) | None => Ok(()),
    };
    named("principle", change.principle.as_deref())?;
    named("before", change.before.as_deref())?;
    for id in change.replaced_by.iter().flatten() {
        named("replaced_by entry", Some(id))?;
    }
    let has = |value: &Option<String>| value.is_some();
    let (missing, extra): (Vec<&str>, Vec<&str>) = match action {
        "add" => (
            [("title", has(&change.title)), ("text", has(&change.text))]
                .into_iter()
                .filter_map(|(key, found)| (!found).then_some(key))
                .collect(),
            [("replaced_by", change.replaced_by.is_some())]
                .into_iter()
                .filter_map(|(key, found)| found.then_some(key))
                .collect(),
        ),
        "reword" => (
            [
                ("principle", has(&change.principle)),
                ("title or text", has(&change.title) || has(&change.text)),
            ]
            .into_iter()
            .filter_map(|(key, found)| (!found).then_some(key))
            .collect(),
            [
                ("before", has(&change.before)),
                ("replaced_by", change.replaced_by.is_some()),
            ]
            .into_iter()
            .filter_map(|(key, found)| found.then_some(key))
            .collect(),
        ),
        "move" => (
            [("principle", has(&change.principle))]
                .into_iter()
                .filter_map(|(key, found)| (!found).then_some(key))
                .collect(),
            [
                ("title", has(&change.title)),
                ("text", has(&change.text)),
                ("replaced_by", change.replaced_by.is_some()),
            ]
            .into_iter()
            .filter_map(|(key, found)| found.then_some(key))
            .collect(),
        ),
        _ => (
            [("principle", has(&change.principle))]
                .into_iter()
                .filter_map(|(key, found)| (!found).then_some(key))
                .collect(),
            [
                ("title", has(&change.title)),
                ("text", has(&change.text)),
                ("before", has(&change.before)),
            ]
            .into_iter()
            .filter_map(|(key, found)| found.then_some(key))
            .collect(),
        ),
    };
    if !missing.is_empty() {
        return Err(invalid(&format!(
            "principle {action} needs {}",
            missing.join(", ")
        )));
    }
    if let Some(key) = extra.first() {
        return Err(invalid(&format!("principle {action} takes no {key}")));
    }
    if change
        .title
        .as_deref()
        .is_some_and(|title| title.contains("**") || title.ends_with('.'))
    {
        return Err(invalid(
            "title is the principle's name only, without bold marks or a closing full stop",
        ));
    }
    Ok(())
}

/// Check `renumber`: a map of standard ids, each old id once and each new
/// id once.
fn renumber(change: &Change) -> Result<(), Error> {
    let map = change.map.clone().unwrap_or_default();
    if map.is_empty() {
        return Err(invalid(
            "map names no standard; renumber takes each old id with its new one",
        ));
    }
    let mut given = std::collections::BTreeSet::new();
    for (old, new) in &map {
        if !is_standard_id(old) || !is_standard_id(new) {
            return Err(invalid(&format!(
                "map entry {old:?} = {new:?} is not a pair of standard ids such as STD-11 = STD-08"
            )));
        }
        if old == new {
            return Err(invalid(&format!(
                "map gives {old} its own number; leave a standard that keeps its number out"
            )));
        }
        if !given.insert(new.as_str()) {
            return Err(invalid(&format!("map gives {new} to two standards")));
        }
    }
    for (id, version) in change.until.iter().flatten() {
        if !is_standard_id(id) {
            return Err(invalid(&format!(
                "until key {id:?} is not a standard id such as STD-08"
            )));
        }
        if *version == 0 {
            return Err(invalid(&format!(
                "until.{id} must be at least 1; standard versions are positive integers"
            )));
        }
    }
    Ok(())
}

/// Check `retire-standard`: each key of `successors` and `relocated` a
/// rule or principle number, each `relocated` value one line.
fn retire_standard(change: &Change) -> Result<(), Error> {
    let number =
        |key: &str| rule::parse_rule_number(key).or_else(|| rule::parse_principle_number(key));
    for key in change
        .successors
        .iter()
        .flat_map(|map| map.keys())
        .chain(change.relocated.iter().flat_map(|map| map.keys()))
    {
        if number(key).is_none() {
            return Err(invalid(&format!(
                "{key:?} is not a rule or principle number such as R3 or P1"
            )));
        }
    }
    for value in change.relocated.iter().flat_map(|map| map.values()) {
        one_line("relocated entry", Some(value), false)?;
    }
    if let Some(into) = &change.into
        && !is_standard_id(into)
    {
        return Err(invalid(&format!(
            "into {into:?} is not a standard id such as STD-13"
        )));
    }
    Ok(())
}

/// Check `add`, `change` or `retire` of a standard's own principle.
fn own_principle(change: &Change, op: Op) -> Result<(), Error> {
    let name = format!("{} of a principle", op.name());
    let needs: &[&str] = match op {
        Op::Add | Op::Change => &[
            "standard",
            "expect_version",
            "principle",
            "text",
            "changelog",
        ],
        Op::Retire => &["standard", "expect_version", "principle", "changelog"],
        Op::Create
        | Op::Merge
        | Op::Editorial
        | Op::Convert
        | Op::Place
        | Op::Transfer
        | Op::Split
        | Op::Subgroup
        | Op::Status
        | Op::Principle
        | Op::Renumber
        | Op::RetireStandard => {
            return Err(invalid(&format!(
                "principle applies to add, change and retire, not {}",
                op.name()
            )));
        }
    };
    let takes: &[&str] = match op {
        Op::Add => &["refines", "subgroup", "source"],
        Op::Change => &["refines", "source"],
        Op::Retire
        | Op::Create
        | Op::Merge
        | Op::Editorial
        | Op::Convert
        | Op::Place
        | Op::Transfer
        | Op::Split
        | Op::Subgroup
        | Op::Status
        | Op::Principle
        | Op::Renumber
        | Op::RetireStandard => &["text", "source"],
    };
    within(change, &name, needs, takes)?;
    lines(change)?;
    if let Some(id) = &change.standard
        && !is_standard_id(id)
    {
        return Err(invalid(&format!(
            "standard {id:?} is not a standard id such as STD-13"
        )));
    }
    if let Some(key) = &change.subgroup
        && (!vocabulary::is_key(key) || key == COMMON)
    {
        return Err(invalid(&format!(
            "subgroup {key:?} is not a profile key such as rust; omit it for the common part"
        )));
    }
    let named = change.principle.as_deref().unwrap_or_default();
    let next = op == Op::Add && named == "next";
    if !next && rule::parse_principle_number(named).is_none() {
        return Err(invalid(&format!(
            "principle {named:?} is not a principle of the standard such as P2{}",
            if op == Op::Add { ", or next" } else { "" }
        )));
    }
    for id in change.refines.iter().flatten() {
        if principle::parse_id(id).is_none() {
            return Err(invalid(&format!(
                "refines entry {id:?} is not a canon principle such as CP-3"
            )));
        }
    }
    if change.text.as_deref().is_some_and(has_lead) {
        return Err(invalid(
            "text is the principle's words only; the tool writes the lead",
        ));
    }
    Ok(())
}
