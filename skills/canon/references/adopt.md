# Adopting and syncing

Run every command from the adopting repository's root. A sync's diff is reviewed like a dependency bump, and the owner of the repository commits it.

## Adopting standards

1. Add the standards with `canon adopt STD-nn [STD-nn…]`. To see what a supported Git URL offers first, run `canon fetch` if the mirror is missing, then `canon adopt --list`. Pass `--canon-url <url>` to each command until the repository has an `[adopt]` table.
   - `canon adopt --list` never fetches: for a canon that can be mirrored, with no mirror it refuses `canon_not_fetched` until `canon fetch` has run; for a local path, `file://` URL or other unsupported URL it refuses `canon_url_unsupported`, and `canon fetch` cannot help. With no `[adopt]` table, `canon fetch` takes the same `--canon-url <url>`.
   - In a repository with no `[adopt]` table, add `--canon-url <the canon's https, ssh or git URL>`. An existing `[adopt]` table keeps its own URL: `--canon-url` changes nothing when ids are added, and `--list` and `canon fetch` refuse another one.
   - `adopt` checks the URL of a new table only. It refuses that URL with `canon_url_invalid` (exit 2) when it starts with `-`, embeds a password or, outside SSH, any login, percent-escapes its authority, or names a remote helper (`ext::…`). SSH logins are accepted (`ssh://git@host/canon`, `git@host:canon.git`).
   - A new table takes the canon's format (format 1 when the canon has no mirror). A new format 2 table has no `profile`, so every part applies; the notice names the profile keys the repository matches, or why they could not be determined if walking the repository fails.
   - It refuses a change that would give the table a lint error, such as adding a declined standard (`declined_invalid`), and prints a new lint warning.
   - When adding ids from a supported URL (HTTPS, SSH or Git protocol), `adopt` fetches with your Git profile only if the mirror is missing and reports the URL it fetched. It reads an existing mirror offline. It refuses ids the mirror lacks (`standard_unknown`) or marks as retired (`standard_retired`).
   - It refuses a blank URL, or one with a control character, with `config_invalid` (exit 1).
   - It accepts a local path or a `file://` URL, adds the ids unchecked and warns; `--list` refuses there. `canon fetch` (step 3), `canon sync` without `--canon`, and `canon sync --mirrors` (even with `--canon`) refuse any URL outside https, ssh and git, such as a local path, a `file://` URL or a remote helper, with `canon_url_unsupported`; with `--canon`, a remote helper is `canon_url_invalid`. To vendor from a local clone, run `canon sync --canon <dir>` without `--mirrors`.
2. Run `canon lint` to validate the declaration.
3. Run `canon fetch` if the mirror was there before step 1, to update it. This uses the network with your own git credentials.
4. Run `canon sync` to vendor the declared standards at the mirror's default commit. It writes `[adopt] path` (default `docs/standards`), `canon.lock` and the managed block in the instruction file (default `AGENTS.md`).
5. Run `canon check` and fix what it reports before committing.
6. Commit the declaration, the vendored copy, the lock and the instruction file together.

To drop a standard, run `canon adopt --remove STD-nn`. Removal never fetches. Run `canon sync` afterward to remove the vendored directory.

## Moving the pins

1. Run `canon fetch`, then `canon sync --dry-run --json`. It writes nothing in the repository. Take each of these to the owner before the sync, or plan its work: every `rules` entry with `needs_decision`, every `deviations` entry and every standard in `retirements`.
2. Run `canon sync`. Use `canon sync --canon <a local clone> --to <rev>` to vendor a commit that is not the mirror's default; that commit must already be on the canon's URL, or the sync refuses it (`canon_commit_unpublished`); a shallow clone that cannot show it there is refused as `shallow_clone`, so pass a full clone. Never commit a fix in a local canon clone and sync from it: attach a patch for the canon to the task and stop.
3. Read every warning the sync prints: each changelog entry between the old and new pin, each check script added, changed or removed, and each `[[adopt.deviation]]` whose rule changed since its version.
4. For each deviation the sync names, read the rule's new text and update the decision or drop the deviation.
5. Review each added, changed or removed check script. Read added and changed scripts before running `canon check`, since it runs with your access.
6. Run `canon check`, then commit the sync as its own change.

## The declaration beyond `standards`

- `[adopt.binds]` adds globs for a standard in this repository; it never removes the canon's.
- `[adopt.gates]` maps a `local` rule (`"STD-nn §Rn"`) to the command or CI job that enforces it here. Add one when you add the gate.
- `[[adopt.deviation]]` points at the decision recording a departure; the reason stays in the decision.

## Refusals

- `adopt_not_declared`: no `[adopt]` table yet; pass `--canon-url`.
- `canon_not_fetched`: run `canon fetch` first.
- `canon_url_conflict`: `--canon-url` is not the URL `canon.toml` declares; drop it, or pass `--dir` with the repository you mean.
- `canon_url_invalid`: `adopt --canon-url` refuses a new table's URL that has credentials, a leading `-`, an escaped authority or a remote helper; `fetch` and `sync` refuse a declared URL with credentials, a leading `-` or an escaped authority. Remove the credentials from the URL and use a Git credential helper or SSH key.
- `canon_url_unsupported`: `canon fetch`, `canon sync` without `--canon`, or `canon sync --mirrors` (even with `--canon`) cannot use a URL outside https, ssh and git (a local path, `file://` URL or remote helper; with `--canon`, a remote helper is `canon_url_invalid`); read a local clone with `canon sync --canon <dir>` without `--mirrors`.
- `canon_commit_not_fetched`: `canon sync --mirrors` finds no branch or tag of the canon that held the commit at the last `canon fetch` on that host; land the commit on the canon, run `canon fetch` where the mirror lives, then sync again.
- `standard_unknown`: the canon at that commit has no such standard; pick an id from `canon adopt --list`, or run `canon fetch` first if the standard is newer than the mirror.
- `standard_retired`: the canon retired the standard; adopt the successor the message names, if any.
- `mirror_mismatch`: a mirror the command reads (`fetch`, `sync` without `--canon`, or `sync --mirrors`, even with `--canon`) has no single `remote.origin.url` matching the declared `canon` URL (missing, multiple entries, or cloned from another URL).
- `block_malformed`: the instruction file's managed block markers were edited by hand; restore them.
- `concurrent_edit`: another `adopt`, `sync` or `check` holds the repository; run again when it finishes.
