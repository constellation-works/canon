---
type: policy
summary: How to report a security problem in canon privately, what the report may cover, and the limits the tool knowingly has.
created_date: 2026-11-25
updated_date: 2026-12-30
---

# Security

## Reporting a problem

Report a vulnerability privately through GitHub's private vulnerability
reporting on this repository: open its **Security and quality** page, then
**Reporting → Advisories → Report a vulnerability**. Do not open a public
issue or pull request for it. Say what you ran, what happened and what you
expected; a report is answered there, and the fix and any advisory are
published once a release carries it.

## Scope

In scope: the code in this repository and what it builds.
That is the `canon` binary and its crates, the files it keeps in its
data directory (the audit log `audit.jsonl` and its `.audit.lock`, the
SQLite inbox store `store.db` and its `store.db-wal` and `store.db-shm`
files, the advisory lock files `setup.lock` and `amend-<key>.lock`, the
operator's `config.toml`, and the `canons/` git mirrors), the child
processes it starts (the checkout's `check.sh` under `sh`, the configured
inbox backend command, the scribe program, and `git`), and the MCP server
it runs on stdin and stdout (`canon mcp`).

The `fetch` command, the first fetch by `adopt` and the direct publication
check by `sync` run Git with your profile. Every other `git` call runs
sealed, with no system or global configuration and no hooks. This includes
the offline check by `sync --mirrors`.

Out of scope, and reported where they live:

- the shared kit crates (`cw-*`), to `constellation-works/satellites`;
- third-party dependencies, to their own maintainers (`cargo deny` in CI
  checks the advisory database);
- the host itself: its accounts, its file permissions outside the data
  directory, and other programs running as the same user.

## Known limits

A change that knowingly leaves a limit lists it here in the same change.

- **One local user.** `canon` acts with the authority of the user who
  runs it and trusts that user. It opens no network socket of its own;
  its built-in network operations use `git` children. The `fetch` command
  clones or updates mirrors. When adding IDs, `adopt` fetches only if
  the canon has a supported Git URL (HTTPS, SSH or Git protocol) and no
  mirror yet. For local paths and `file://` URLs it adds IDs unchecked
  and warns. Listing and removal never fetch. The `sync` command checks
  publication at the canon URL unless you supply `--mirrors`. Canon
  checks that its data directory is owner-only on every read and write.
  Keep it in a location other users cannot write to.
- **Concurrent edits during init.** Rollback checks file identity (on Unix)
  and contents before cleanup. Checking a name and removing or renaming it are
  separate filesystem operations. Keep other writers out of the working
  tree while `init` runs, and inspect any remaining entries before retrying.
- **Check runs the checkout's script.** `canon check` (and the MCP `check`
  tool, with the server's access) runs `sh ./<path>/check.sh` from the
  repository's root. It refuses a missing script or a path reached through
  a link. With a format 2 lock, it checks the generated-check record and
  declared config for freshness, but does not verify the script's complete
  contents against `sync` output; a modified script that retains the
  expected record can still run. The deadline, output cap and allow-listed
  environment bound that child without authenticating it. Only run `check`
  in a checkout whose script you trust, and review each sync's diff like a
  dependency bump.
- **Configured programs run as you.** The `[inbox] command` backend named
  in the data directory's `config.toml` runs with your authority and no
  shell, with only `PATH`, `HOME` and the names listed in `[inbox] env`.
  In `--scribe-source cli` mode, `inbox import --from scribe` runs scribe with
  your authority and no shell, with only `PATH`, `HOME` and `SCRIBE_ROOT`.
  Name only programs you trust, and keep the config writable by you alone.
- **The relay spool carries source authority.** With `--scribe-source relay`,
  canon treats the spool's scribe snapshot as the source of owner quotes.
  Use a spool written only by the trusted relay and its consumers. The CLI
  chooses the spool root and canon refuses symbolic links below that root.
- **Networked git calls use your git profile.** The `fetch` command, the
  first fetch by `adopt` and the direct publication check by `sync` run `git`
  with your git configuration, credential helpers, ssh agent and proxies.
  Canon stores mirrors under `canons/` and refuses a mirror whose origin
  differs from the declared canon URL.
- **No encryption at rest.** The database and the audit log are plain
  files; anyone who can read the data directory can read them.
- **The MCP server trusts its client.** It serves whatever process launched
  it over stdio, with no authentication of its own, and every tool can do
  what the matching command can do, including the mutating ones. Give it
  only to a client you would let run the command line.
- **The audit log is written ahead.** A mutating command whose started line
  cannot be written is refused before it runs (`audit_start_failed`); one
  whose outcome line cannot be written has already run, completes and
  prints a warning. The log records identifiers and error codes, never
  argument values.
