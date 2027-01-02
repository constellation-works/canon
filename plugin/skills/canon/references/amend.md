# Amending a rule

Run every command from the root of the canon's git checkout, the directory holding its `canon.toml` with `[canon]`. Check `[canon] format` before choosing `op`.

## Writing a change

1. Read the standard's `STD-nn.md` and `rules.toml` at `HEAD`, and take its `version` as `expect_version` (`create` takes none or `0`; `renumber` takes none; `principle` uses `principles/principles.md` at `HEAD`, or `0` when absent).
2. Write the change as one JSON object with one `op`. `canon amend --help` summarizes the command, and `docs/reference/amend.md` (under *Amend*, and *In a format 2 canon*) lists every `op`'s input fields and contract.

   Both formats support these rule operations (in format 2, `add` and `retire` also take subgroup/principle fields and `add`, `change`, `retire` accept `principle` for a standard's own principles):

   | The change | `op` |
   |---|---|
   | A new rule (or a standard's own principle in format 2) | `add` |
   | A rule's normative text (or a standard's own principle in format 2) | `change` |
   | Drops a rule; its number is never reused | `retire` |
   | One rule takes over others | `merge` |
   | Wording, reasons, gates, exemplars, `binds` or `rules.toml` facts other than `kind` and `script`, with no change to what a rule requires | `editorial` |
   | A rule's `kind` or `script`, which `editorial` refuses | `change` |

   Format 1 only (`format = 1`; refused as `format_unsupported` in format 2):

   | The change | `op` |
   |---|---|
   | A new format 1 standard, or a copy of another canon's (`from`) | `create` |

   Format 2 only (`format = 2`; refused as `format_unsupported` in format 1):

   | The change | `op` |
   |---|---|
   | Split a format 1 standard into parts along its *Applies to* | `convert` |
   | Move a rule to another part or cluster of its standard | `place` |
   | Retire a rule and add it to another standard | `transfer` |
   | Keep part of a rule under its number and split off a new rule | `split` |
   | Create, activate, deprecate or retire a subgroup | `subgroup` |
   | Move a standard forward (`active` or `deprecated`) | `status` |
   | Add, reword, move or retire a canon principle | `principle` |
   | Retire a standard, recording where each rule and principle went | `retire-standard` |
   | Give standards new numbers, once in a canon's life | `renumber` |

3. For `add`, set `origin` to where the rule came from and `kind` to how it is checked: `portable` only with a check script the canon ships, `local` when each adopter's CI enforces it, else `review`. A rule that guards against a failure that has not happened in this project yet has origin `foresight`, even when it happened elsewhere.
4. Write `text` as one imperative rule, and `why` as the reason in one or two sentences, in the canon's own words. Never quote the owner or name a person: the approver is "the owner".
5. Run `canon amend --input change.json` (`-` reads standard input; the MCP tool takes the object as `change`).
6. Run `canon lint`, show the owner `git diff`, and commit only when they approve. Two normative changes before a commit share one version bump (`pending: true` in the result).

## From a drafted inbox item

1. `canon inbox show <ID>` and check that its draft is still what the owner approved.
2. `canon amend --item <ID>` writes the draft; the item stays `drafted`.
3. After the owner commits, run `canon inbox resolve <ID> --applied STD-nn@<new version>`.

## A stale index

In a format 2 canon, `canon lint` reports `index_stale` when a standard's generated `INDEX.md` differs from a fresh generation, naming the first differing line. Do not edit it by hand: run an `editorial` `canon amend --input change.json` on that standard, restating an existing field such as `binds` (or a rule's `text`, `why`, `check` or `exemplar`). It bumps no version and adds an editorial changelog entry. Run `canon lint`, show the owner `git diff`, and commit only when approved.

## Refusals

- `version_conflict`: the standard moved since you read it. Read it again and rebase the change.
- `format_unsupported`: the `op` or format-specific field does not match the canon's `[canon] format`.
- `canon_invalid`: the result would not lint; the error lists each problem. Fix the change, not the canon by hand.
- `origin_required`, `check_required`, `rule_incomplete`, `cluster_required`: the change lacks a field; add it.
- `item_quote_in_draft`: the draft holds a correction's quote; restate it.
- An `over_budget` warning still writes the change. Tell the owner the standard passed its budget and ask whether to raise the line or merge rules.
