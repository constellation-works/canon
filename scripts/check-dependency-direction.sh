#!/usr/bin/env bash
# scripts/check-dependency-direction.sh — STD-02 R1–R6, R16, R17, R35, R39, R61 for this workspace.
#
# Two layers of checks, neither of which compiles, so the gate runs in
# `make ci-fast`:
#
#   1. Crate edges, read from Cargo's own package graph
#      (`cargo metadata --no-deps --locked`), which names each dependency by
#      its package, so a quoted key or a renamed dependency
#      (`files = { package = "cw-fs" }`) is seen for what it is. Every
#      workspace crate needs a policy below. A normal or build dependency may
#      name only the internal crates in ALLOWED and the cw-kit crates (`cw-*`,
#      from the satellites repository) in KIT, and never an external crate in
#      BANNED. A dev-dependency may name the kit crates in KIT and KIT_DEV;
#      other dev edges are free. A crate without a policy fails the check, so
#      a new member forces a decision. Needs cargo and jq.
#   2. Module edges inside a crate: grep and grouped-import bans over
#      non-test sources, plus per-subdomain direct sibling allowlists for
#      units split into subdomains (`canon-core`'s `app/` and `format/`,
#      STD-02 R61), which refuse any undeclared use, grouped use, alias,
#      qualified path, re-export or declared cycle. Needs python3.
#   3. No import cycle between units (STD-02 R6, R39):
#      `scripts/check-module-cycles.sh` checks each crate's top-level modules
#      and the modules of each top-level directory. Cargo refuses a cyclic
#      crate graph itself.
#   4. No `deny(warnings)` in any Rust source, tests included (STD-02 R35):
#      CI denies warnings with `-D warnings`, and a source-level deny turns a
#      new toolchain's new lint into a broken build for everyone.
#
# File access, the process environment and spawning a process are refused
# by clippy, not here: `clippy.toml` lists the std paths (and
# cw_app::Env::capture) and the workspace denies `clippy::disallowed_methods`
# and `clippy::disallowed_types`, which see through `use std::env;` and every
# alias. What clippy cannot state stays here: crate edges, `crate::` imports,
# module-to-module rules, `std::net` and names that are not paths.
#
# The layer order is written down in ARCHITECTURE.md; change it and this
# script in the same commit (STD-02 R6).
set -euo pipefail
cd "$(dirname "$0")/.."

PREFIX="canon"
KIT_PREFIX="cw"
fail=0

err() { echo "dependency-direction: $*" >&2; fail=1; }

# Decide emptiness from Cargo (not a path glob): a workspace with no packages
# yet has no crate or module edge to check.
for tool in cargo jq python3; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "dependency-direction: cannot run: $tool is not installed" >&2
    exit 2
  fi
done
if ! metadata=$(cargo metadata --format-version 1 --no-deps --locked 2>/dev/null); then
  echo "dependency-direction: cannot run: cargo metadata failed" >&2
  exit 2
fi
package_count=$(jq -er '.packages | length' <<<"$metadata") || {
  echo "dependency-direction: cannot run: cargo metadata gave no package list" >&2
  exit 2
}
if [[ "$package_count" -eq 0 ]]; then
  echo "dependency-direction: workspace has no packages yet; nothing to check"
  exit 0
fi

# Step 1: the crate policies.
# policy <crate>  -> sets ALLOWED (internal deps), KIT (cw-kit deps),
# KIT_DEV (cw-kit crates allowed as dev-dependencies only) and BANNED
# (external deps)
policy() {
  case "$1" in
    canon-store)
      ALLOWED=""
      # The one error type (cw-base), file access for the data directory
      # (cw-fs), and the database (cw-sqlite). The store is the only crate
      # that names cw-fs or cw-sqlite. It holds no audit code: the audit log
      # is cw-app's, named by the core.
      KIT="cw-base cw-fs cw-sqlite"
      # Test isolation, for its unit tests' private temp roots.
      KIT_DEV="cw-testkit"
      # Persistence never parses arguments, draws on a terminal or installs a
      # log subscriber: those belong to surfaces. It reaches files only
      # through cw-fs and the database only through cw-sqlite, which
      # re-exports rusqlite, so it names no file or SQLite crate itself. It
      # receives a resolved root, so it takes no path-finding crate either.
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size"
      BANNED="$BANNED crossterm owo-colors colored tempfile rustix rusqlite"
      BANNED="$BANNED libsqlite3-sys dirs dirs-next directories home"
      ;;
    canon-core)
      ALLOWED="canon-store"
      # The one error type (cw-base) and the command path (cw-app: the
      # chokepoint, the captured environment and the audit log). The apps
      # reach the records through the store. cw-git runs `git` for the
      # core's git module; cw-supervise runs an adopter's check.sh and a
      # configured inbox backend or scribe for its script module.
      KIT="cw-base cw-app cw-git cw-supervise"
      # Test isolation, for its tests' private temp roots, and cw-fs for the
      # capacity the kit's audit reader takes (cw-app does not re-export it).
      KIT_DEV="cw-testkit cw-fs"
      # The apps reach files only through the store, so they need no file or
      # process crate either, and the data directory is the kit's, so no
      # path-finding crate.
      BANNED="clap tracing-subscriber anstream anstyle termcolor terminal_size"
      BANNED="$BANNED crossterm owo-colors colored tempfile rustix rusqlite"
      BANNED="$BANNED libsqlite3-sys dirs dirs-next directories home"
      ;;
    canon)
      # The binary names only the core; the core re-exports the record shapes
      # it renders, the one error type (cw-base's, as canon_core::Error)
      # and what a surface needs of cw-app (Env, Origin, the runtime). The
      # command line's mechanism is cw-cli's: the terminal decision, the
      # sink, error rendering, logging and grouped help. Its second surface,
      # the MCP server, is cw-mcp's. No other crate names cw-cli or cw-mcp
      # (they are in no other KIT list).
      ALLOWED="canon-core"
      KIT="cw-cli cw-mcp"
      # Test isolation: the temp root, the isolated child and goldens.
      KIT_DEV="cw-testkit"
      # SQLite belongs to the store alone. Terminal state, colour and the log
      # subscriber are cw-cli's, so the CLI names none of their crates.
      BANNED="rusqlite libsqlite3-sys tracing-subscriber anstream anstyle termcolor"
      BANNED="$BANNED terminal_size crossterm owo-colors colored rustix"
      ;;
    *) return 1 ;;
  esac
}

contains() { # contains <word> <space-separated list>
  local word="$1" item
  for item in $2; do [[ "$item" == "$word" ]] && return 0; done
  return 1
}

# check_crate_edges: layer 1, on Cargo's package graph.
check_crate_edges() {
  local members edges crate kind dep
  # One line per workspace package: its name.
  members=$(jq -er '.packages[].name' <<<"$metadata") || {
    echo "dependency-direction: cannot run: cargo metadata gave no package list" >&2
    exit 2
  }
  # One line per edge: "<crate> <kind> <package>", kind normal, build or dev.
  edges=$(jq -er '.packages[] | .name as $crate
    | .dependencies[] | "\($crate) \(.kind // "normal") \(.name)"' <<<"$metadata") || edges=""
  while IFS= read -r crate; do
    policy "$crate" || err "crate '$crate' has no policy; add one here and a row in ARCHITECTURE.md"
  done <<<"$members"
  while read -r crate kind dep; do
    [[ -n "$crate" ]] || continue
    policy "$crate" || continue
    if [[ "$kind" == "dev" ]]; then
      if [[ "$dep" == "$KIT_PREFIX"-* ]]; then
        contains "$dep" "$KIT $KIT_DEV" ||
          err "$crate must not depend on kit crate $dep, even for tests" \
            "(allowed: ${KIT:-none} ${KIT_DEV})"
      fi
    elif [[ "$dep" == "$PREFIX" || "$dep" == "$PREFIX"-* ]]; then
      contains "$dep" "$ALLOWED" || err "$crate must not depend on internal crate $dep"
    elif [[ "$dep" == "$KIT_PREFIX"-* ]]; then
      contains "$dep" "$KIT" ||
        err "$crate must not depend on kit crate $dep (allowed: ${KIT:-none})"
    elif contains "$dep" "$BANNED"; then
      err "$crate must not depend on $dep (surface crate in the domain)"
    fi
  done <<<"$edges"
}

# Step 2: the module bans.
# ban <path> <extended-regex> <message>: fail if the pattern appears in
# non-test, non-comment lines of the Rust sources under <path> (a file or a
# directory).
ban() {
  local hits
  hits=$(grep -rnHE --include='*.rs' --exclude-dir=tests "$2" "$1" 2>/dev/null \
    | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
  if [[ -n "$hits" ]]; then
    echo "$hits" >&2
    err "$3"
  fi
}

# ban_import <path> <prefix> <members_regex> <message>: fail if a grouped
# `use <prefix>::{ ... }` (single- or multi-line) imports any direct member
# matching <members_regex> in non-test, non-comment Rust sources.
ban_import() {
  local target="$1" prefix="$2" members="$3" msg="$4"
  local files=() hits
  while IFS= read -r source_file; do
    [[ -n "$source_file" ]] && files+=("$source_file")
  done < <(find "$target" -name '*.rs' -not -path '*/tests/*' 2>/dev/null | sort)
  [[ ${#files[@]} -eq 0 ]] && return 0
  hits=$(awk -v prefix="$prefix" -v members="$members" '
    FNR == 1 { in_use = 0; depth = 0; skip_next = 0; skip_rest = 0 }
    {
      line = $0
      sub(/\/\/.*/, "", line)
      use_prefix = "^[[:space:]]*(pub(\\([^)]*\\))?[[:space:]]+)?" "use[[:space:]]+(::)?" prefix
      if (!in_use) {
        if (line ~ use_prefix "::\\{") {
          in_use = 1
          depth = 0
          skip_next = 0
          skip_rest = 0
          sub(use_prefix "::", "", line)
        } else {
          next
        }
      }
      token = ""
      n = length(line)
      for (i = 1; i <= n; i++) {
        c = substr(line, i, 1)
        if (c == "{") {
          if (depth == 1 && token != "" && !skip_next && !skip_rest && token ~ "^(" members ")$") {
            printf "%s:%d:%s\n", FILENAME, FNR, $0
          }
          token = ""
          depth++
        } else if (c == "}") {
          if (depth == 1 && token != "" && !skip_next && !skip_rest && token ~ "^(" members ")$") {
            printf "%s:%d:%s\n", FILENAME, FNR, $0
          }
          token = ""
          depth--
          if (depth <= 0) {
            in_use = 0
            break
          }
        } else if (depth == 1 && !skip_rest && c ~ /[A-Za-z0-9_]/) {
          token = token c
        } else {
          if (depth == 1 && token != "") {
            if (!skip_next && !skip_rest && token ~ "^(" members ")$") {
              printf "%s:%d:%s\n", FILENAME, FNR, $0
            }
            if (token == "as") {
              skip_next = 1
            } else {
              skip_next = 0
            }
            token = ""
          }
          if (depth == 1 && c == ":") {
            skip_rest = 1
          } else if (depth == 1 && c == ",") {
            skip_rest = 0
            skip_next = 0
          }
        }
      }
      token_matches = (token ~ "^(" members ")$")
      if (in_use && depth == 1 && token != "" && !skip_next && !skip_rest && token_matches) {
        printf "%s:%d:%s\n", FILENAME, FNR, $0
      }
    }
  ' "${files[@]}" || true)
  if [[ -n "$hits" ]]; then
    echo "$hits" >&2
    err "$msg"
  fi
}

STORE=crates/canon-store/src
CORE=crates/canon-core/src
CLI=crates/canon/src

# Store: no code here names a file, process or network primitive; it reaches
# the data directory through the kit's cw-fs and the database through the
# kit's cw-sqlite. driver/ sets each mechanism up and returns its handle;
# repository/ holds each record's use of it (its SQL and row mapping);
# contract/ holds shapes that know nothing of how they are stored and hold no
# rule (R4). The audit log is cw-app's: the store holds no audit code.
ban "$STORE" \
    'std::net|tempfile::|rustix::' \
    "the store reaches files through cw_fs and opens no socket"
ban_import "$STORE" 'std' 'net' \
    "the store opens no socket"
ban "$STORE" \
    'audit\.jsonl|\.audit\.lock|Audit(Event|Status|Line|Guard)|cw_app\b' \
    "the store holds no audit code or file: the audit log is cw-app's"
ban "$STORE/contract" \
    'crate::(driver|repository|store|Store)|super::super::|cw_fs::|'\
'cw_sqlite\b|rusqlite\b' \
    "contract/ holds record shapes; they must not import the driver, repository, \
the store, file access or SQLite"
ban_import "$STORE/contract" 'crate' 'driver|repository|store|Store' \
    "contract/ holds record shapes; they must not import the driver, repository or the store"
ban "$STORE/contract" \
    'fn check_|now_utc|SystemTime' \
    "contract/ holds shapes only: no checks across records and no clock"
[[ -e "$STORE/db" || -e "$STORE/db.rs" ]] &&
    err "store/db: each record's mapping lives in its repository"
[[ -e "$STORE/driver/fs" || -e "$STORE/driver/fs.rs" ]] &&
    err "store/driver/fs: there is no file driver;" \
        "a file record's repository uses cw_fs directly"
# Module names are singular: one record's module is named for the record.
[[ -e "$STORE/contracts" ]] && err "store/contracts: the record shapes live in contract/"
[[ -e "$CORE/apps" ]] && err "core/apps: the apps live in app/"
[[ -e "$CLI/commands" ]] && err "cli/commands: the command handlers live in command/"
compgen -G "$CORE/app/*/rules.rs" >/dev/null &&
    err "core/app/<app>/rules.rs: an app's rules live in rule.rs"
compgen -G "$CORE/app/*/rules" >/dev/null &&
    err "core/app/<app>/rules/: an app's rules live in rule.rs or rule/"
[[ -e "$STORE/repository/notes.rs" || -e "$STORE/repository/notes" ]] &&
    err "store/repository/notes: the note repository is repository/note.rs"
# rusqlite is named only through the kit's re-export (cw_sqlite::rusqlite),
# never as a crate of its own.
ban "$STORE" \
    '(^|[^:[:alnum:]_])rusqlite::|extern crate rusqlite' \
    "the store names rusqlite only through cw_sqlite's re-export"
# cw-supervise is named only in the core's script/ module, the one module
# that runs a child other than git.
hits=$(grep -rnHE --include='*.rs' --exclude-dir=tests '\bcw_supervise::' "$CORE" 2>/dev/null \
  | grep -v "^$CORE/script/" | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
[[ -n "$hits" ]] && {
    echo "$hits" >&2
    err "cw_supervise is named only in the core's script/ module"
}
# Example, not enforced: "this dependency only in this module". When a crate
# may name a dependency in one module alone (say an HTTP client only in the
# store's driver/http/), Cargo cannot state it, because the edge is the
# crate's; ban the name everywhere else in the crate, as the rusqlite rule
# above and the schema rule below do:
#
#   hits=$(grep -rnHE --include='*.rs' --exclude-dir=tests '\breqwest::' "$STORE" 2>/dev/null \
#     | grep -v "^$STORE/driver/http/" | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
#   [[ -n "$hits" ]] && { echo "$hits" >&2; err "reqwest is named only in the store's driver/http/";
#   }
#
# Example, not a grep: "only this module may spawn a process" is clippy's to
# hold, not this script's. clippy.toml already refuses std::process::Command's
# spawn, output and status everywhere, so the one module that must spawn
# (through the kit's cw_supervise, or std where that is the point) opens with
#
#   #![expect(clippy::disallowed_methods, reason = "the one module that spawns a process: <why>")]
#
# and a module that spawns without it fails `make ci-lint`.
# A statement that changes the schema appears only in driver/sqlite/schema/:
# one module per table and the one ordered list of steps.
schema_hits=$(grep -rnHiE --include='*.rs' --exclude-dir=tests \
    '\b(create|alter|drop)[[:space:]]+(table|index|view|trigger)\b|'\
'pragma[[:space:]]+user_version|Step::(sql|function)' \
    "$STORE" 2>/dev/null \
    | grep -v "^$STORE/driver/sqlite/schema/" \
    | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
if [[ -n "$schema_hits" ]]; then
  echo "$schema_hits" >&2
  err "a statement that changes the schema belongs in driver/sqlite/schema/"
fi
# A table's module exports named steps; only schema/mod.rs lists them, one by
# one, so a later step for an earlier table goes at the end (STD-03 R23).
list_hits=$(grep -rnHE --include='*.rs' '&\[(cw_sqlite::)?Step\]|\[(cw_sqlite::)?Step;' \
    "$STORE/driver/sqlite/schema" 2>/dev/null \
    | grep -v "^$STORE/driver/sqlite/schema/mod.rs:" || true)
if [[ -n "$list_hits" ]]; then
  echo "$list_hits" >&2
  err "a table's schema module exports named steps; only driver/sqlite/schema/mod.rs lists them"
fi
[[ -e "$STORE/driver/sqlite/schema/mod.rs" ]] ||
    err "store/driver/sqlite/schema/mod.rs: the one ordered list of schema steps is missing"
# No mechanism in the store's public surface: a public item names no
# rusqlite or cw_sqlite type. (A pub(crate) item may.)
ban "$STORE" \
    '^[[:space:]]*pub[[:space:]]+(fn|struct|enum|type|use|const|static|trait)'\
'[^;{]*(rusqlite|cw_sqlite|Connection|Transaction|Reader|\bDb\b)' \
    "the store's public surface names no rusqlite or cw_sqlite type"

# Core: apps and composition. Nothing in the core touches a file or
# a process; it reaches the data directory through the store (R5).
ban "$CORE" \
    'std::net|tempfile::|rustix::|cw_fs\b|cw_sqlite\b|rusqlite\b' \
    "the core reaches files only through canon-store"
# The record-access seam: the core reaches a record only through
# snapshot.<record>() and tx.<record>(). The store's `repository` module is
# private, so a repository path from the core does not compile: visibility
# holds the seam (STD-02 R6), and no grep repeats it here.
ban_import "$CORE" 'std' 'net' \
    "the core opens no socket"
# One chokepoint (R24): the kit's cw_app::exec. An app's exec forwards to it
# and supplies its parts by implementing cw_app::App; nothing calls an app's
# run itself, and there is no runtime of the template's own.
for app in "$CORE"/app/*/mod.rs; do
  [[ -e "$app" ]] || continue
  grep -q 'cw_app::exec::<' "$app" || err "${app#"$CORE"/}: exec must forward to cw_app::exec"
done
ban crates \
    '(App|App>)::run\b|cw_app::(Pending|audit::)|AuditLog::new|\.append\(' \
    "a command runs only through cw_app::exec, and only the kit writes the audit log"
# An app reaches another only through what its mod.rs exports: its
# submodules are private (`mod x;`), and mod.rs re-exports what another app
# needs, so rustc's visibility check holds the seam (STD-02 R6).
for app in "$CORE"/app/*/mod.rs; do
  [[ -e "$app" ]] || continue
  ban "$app" \
      '^[[:space:]]*pub(\([^)]*\))?[[:space:]]+mod\b' \
      "${app#"$CORE"/}: an app's submodules are private; \
re-export what another app needs from mod.rs"
done
# There is no shared app: code two apps need goes to the lower app.
for shared in common shared util; do
  [[ -e "$CORE/app/$shared" || -e "$CORE/app/$shared.rs" ]] &&
      err "core/app/$shared: put shared code in the lower app"
done

# Subdomain direct sibling import allowlists (STD-02 R61).
# One row per subdomain: "<subdomain>: <allowed direct sibling subdomains>".
# Reaching a sibling transitively grants no edge. Keep these rows and
# docs/architecture/canon-core.md in sync (STD-02 R6, R61).
APP_SIBLING_IMPORTS='
adopt: fetch sync
amend:
baseline: check fetch
check: fetch lint resolve sync
fetch:
inbox: amend
init:
lint:
resolve: fetch
setup:
status: inbox lint sync
sync: fetch
'

FORMAT_SIBLING_IMPORTS='
lint:
vendor: lint
'

# check_subdomain_imports <src_dir> <parent> <allowlist>:
# Verify every directory subdomain under <src_dir>/<parent>/ has a row, every
# row exists on disk, the declared graph is acyclic, and no non-test source in
# a subdomain (or flat <parent>/*.rs file beside them) imports or references an
# undeclared sibling subdomain via `use`, grouped/nested `use`, alias (direct
# or parent-module alias), wildcard parent import, qualified path or re-export.
check_subdomain_imports() {
  local src_dir="$1" parent="$2" table="$3"
  [[ -d "$src_dir/$parent" ]] || return 0
  if ! python3 -I - "$src_dir" "$parent" "$table" <<'PY'
import os
import re
import sys

src_dir, parent, table = sys.argv[1], sys.argv[2], sys.argv[3]
parent_dir = os.path.join(src_dir, parent)
parent_prefix = (parent,)
fails = []


def strip_comments_and_strings(text):
    """Strip Rust comments and literals while preserving newline counts."""
    out = []
    index = 0
    length = len(text)
    while index < length:
        ch = text[index]
        nxt = text[index + 1] if index + 1 < length else ""
        if ch == "/" and nxt == "/":
            index += 2
            while index < length and text[index] != "\n":
                index += 1
            continue
        if ch == "/" and nxt == "*":
            depth = 1
            index += 2
            while index < length and depth > 0:
                if index + 1 < length and text[index] == "/" and text[index + 1] == "*":
                    depth += 1
                    index += 2
                elif index + 1 < length and text[index] == "*" and text[index + 1] == "/":
                    depth -= 1
                    index += 2
                else:
                    if text[index] == "\n":
                        out.append("\n")
                    index += 1
            out.append(" ")
            continue
        # Raw strings: r"...", r#"..."#, br#"..."#, cr#"..."#
        if ch in ("r", "b", "c") and index + 1 < length:
            start = index
            scan_index = index + 1
            if ch in ("b", "c") and scan_index < length and text[scan_index] == "r":
                scan_index += 1
            if (ch == "r" or scan_index == index + 2) and (
                start == 0 or not (text[start - 1].isalnum() or text[start - 1] == "_")
            ):
                hashes = 0
                while scan_index < length and text[scan_index] == "#":
                    hashes += 1
                    scan_index += 1
                if scan_index < length and text[scan_index] == "\"":
                    scan_index += 1
                    end_marker = "\"" + ("#" * hashes)
                    pos = text.find(end_marker, scan_index)
                    if pos == -1:
                        out.append(" " + "\n" * text[scan_index:].count("\n"))
                        index = length
                    else:
                        out.append(" " + "\n" * text[scan_index:pos].count("\n"))
                        index = pos + len(end_marker)
                    continue
        if ch == "\"":
            index += 1
            newlines = 0
            while index < length:
                if text[index] == "\\":
                    if index + 1 < length and text[index + 1] == "\n":
                        newlines += 1
                    index += 2
                    continue
                if text[index] == "\"":
                    index += 1
                    break
                if text[index] == "\n":
                    newlines += 1
                index += 1
            out.append(" " + "\n" * newlines)
            continue
        if ch == "'" and index + 1 < length:
            if text[index + 1] == "\\" and index + 3 < length and text[index + 3] == "'":
                out.append(" ")
                index += 4
                continue
            if (
                text[index + 1] not in ("\\", "\n")
                and index + 2 < length
                and text[index + 2] == "'"
            ):
                out.append(" ")
                index += 3
                continue
        out.append(ch)
        index += 1
    return "".join(out)


TOKEN = re.compile(r"::|(?:r#)?[A-Za-z_][A-Za-z0-9_]*|[{}()\[\],;*<>.:=]")
IDENT = re.compile(r"(?:r#)?[A-Za-z_][A-Za-z0-9_]*")


def is_ident(tok):
    return IDENT.fullmatch(tok) is not None


def strip_raw(tok):
    return tok[2:] if tok.startswith("r#") else tok


def tokenize(text):
    tokens = []
    line = 1
    last_end = 0
    for match in TOKEN.finditer(text):
        line += text.count("\n", last_end, match.start())
        tokens.append((match.group(0), line))
        last_end = match.end()
    return tokens


def file_mod_path(path):
    rel = os.path.relpath(path, src_dir)
    parts = rel.split(os.sep)
    if parts[-1] in ("lib.rs", "main.rs", "mod.rs"):
        parts = parts[:-1]
    else:
        parts[-1] = parts[-1][:-3]
    return tuple(parts)


def extract_refs(path):
    text = strip_comments_and_strings(open(path, encoding="utf-8").read())
    tokens = tokenize(text)
    base_mod = file_mod_path(path)
    length = len(tokens)
    mod_stack = []
    brace_stack = []
    use_entries = []
    path_refs = []

    def parse_use_tree(prefix, pos, cur_mod, leading_global):
        segs = list(prefix)
        leaf_line = tokens[pos][1] if pos < length else 1
        while pos < length:
            tok, lineno = tokens[pos]
            if tok == "{":
                pos += 1
                while pos < length and tokens[pos][0] != "}":
                    before = pos
                    pos = parse_use_tree(segs, pos, cur_mod, leading_global)
                    if pos < length and tokens[pos][0] == ",":
                        pos += 1
                    elif pos == before:
                        pos += 1
                if pos < length and tokens[pos][0] == "}":
                    pos += 1
                return pos
            if tok == "::":
                pos += 1
                continue
            if tok == "*":
                if segs:
                    use_entries.append((cur_mod, lineno, tuple(segs), None, True, leading_global))
                return pos + 1
            if tok == "as":
                pos += 1
                alias = None
                if pos < length and is_ident(tokens[pos][0]):
                    alias = strip_raw(tokens[pos][0])
                    pos += 1
                if segs:
                    use_entries.append(
                        (cur_mod, leaf_line, tuple(segs), alias, False, leading_global)
                    )
                return pos
            if tok in (",", "}", ";"):
                if segs:
                    alias = segs[-1]
                    use_entries.append(
                        (cur_mod, leaf_line, tuple(segs), alias, False, leading_global)
                    )
                return pos
            if tok == "self" and segs:
                leaf_line = lineno
                pos += 1
                alias = segs[-1]
                if pos < length and tokens[pos][0] == "as":
                    pos += 1
                    if pos < length and is_ident(tokens[pos][0]):
                        alias = strip_raw(tokens[pos][0])
                        pos += 1
                use_entries.append((cur_mod, leaf_line, tuple(segs), alias, False, leading_global))
                return pos
            if not is_ident(tok):
                if segs:
                    use_entries.append(
                        (cur_mod, leaf_line, tuple(segs), segs[-1], False, leading_global)
                    )
                return pos
            segs.append(strip_raw(tok))
            leaf_line = lineno
            pos += 1
            if pos < length and tokens[pos][0] != "::":
                alias = segs[-1]
                if tokens[pos][0] == "as":
                    pos += 1
                    if pos < length and is_ident(tokens[pos][0]):
                        alias = strip_raw(tokens[pos][0])
                        pos += 1
                use_entries.append((cur_mod, leaf_line, tuple(segs), alias, False, leading_global))
                return pos
        if segs:
            use_entries.append((cur_mod, leaf_line, tuple(segs), segs[-1], False, leading_global))
        return pos

    index = 0
    while index < length:
        tok, lineno = tokens[index]
        prev_tok = tokens[index - 1][0] if index > 0 else None
        if (
            tok == "mod"
            and prev_tok not in ("::", ".")
            and index + 2 < length
            and is_ident(tokens[index + 1][0])
            and tokens[index + 2][0] == "{"
        ):
            mod_stack.append(strip_raw(tokens[index + 1][0]))
            brace_stack.append(True)
            index += 3
            continue
        if (
            tok == "use"
            and prev_tok not in ("::", ".")
            and not (index + 1 < length and tokens[index + 1][0] == "<")
        ):
            cur_mod = base_mod + tuple(mod_stack)
            pos = index + 1
            leading_global = False
            if pos < length and tokens[pos][0] == "::":
                leading_global = True
                pos += 1
            pos = parse_use_tree([], pos, cur_mod, leading_global)
            if pos < length and tokens[pos][0] == ";":
                pos += 1
            index = pos
            continue
        if tok == "{":
            brace_stack.append(False)
            index += 1
            continue
        if tok == "}":
            if brace_stack and brace_stack.pop():
                mod_stack.pop()
            index += 1
            continue
        if (
            is_ident(tok)
            and prev_tok not in ("::", ".")
            and index + 2 < length
            and tokens[index + 1][0] == "::"
            and is_ident(tokens[index + 2][0])
        ):
            cur_mod = base_mod + tuple(mod_stack)
            segs = [strip_raw(tok)]
            pos = index + 1
            while pos + 1 < length and tokens[pos][0] == "::" and is_ident(tokens[pos + 1][0]):
                segs.append(strip_raw(tokens[pos + 1][0]))
                pos += 2
            path_refs.append((cur_mod, lineno, tuple(segs)))
            index = pos
            continue
        index += 1

    return use_entries, path_refs


def resolve_segs(cur_mod, segs, aliases):
    if not segs:
        return None
    head = segs[0]
    if head == "crate":
        return segs[1:]
    if head == "self":
        return cur_mod + segs[1:]
    if head == "super":
        ups = 0
        while ups < len(segs) and segs[ups] == "super":
            ups += 1
        if ups > len(cur_mod):
            return None
        return cur_mod[:-ups] + segs[ups:]
    if head in aliases:
        return aliases[head] + segs[1:]
    return None


# 1. Parse declared rows.
declared = {}
for raw_line in table.splitlines():
    line = raw_line.split("#", 1)[0].strip()
    if not line:
        continue
    if ":" not in line:
        fails.append(f"{parent}: malformed allowlist row: {raw_line!r}")
        continue
    name, rest = line.split(":", 1)
    name = name.strip()
    if name in declared:
        fails.append(f"{parent}: duplicate allowlist row for `{name}`")
        continue
    declared[name] = set(rest.split())

# 2. Match declared rows against on-disk directory subdomains.
on_disk = set()
flat_files = []
for entry in sorted(os.listdir(parent_dir)):
    if entry.startswith(".") or entry in ("tests", "bin"):
        continue
    full = os.path.join(parent_dir, entry)
    if os.path.isdir(full):
        on_disk.add(entry)
    elif entry.endswith(".rs") and entry != "mod.rs":
        flat_files.append(full)

for name in sorted(on_disk - set(declared)):
    fails.append(f"{parent}/{name}: subdomain has no declared sibling-import row (STD-02 R61)")
for name in sorted(set(declared) - on_disk):
    fails.append(
        f"{parent}/{name}: declared in sibling-import allowlist, "
        f"but directory does not exist"
    )

# 3. Validate targets and acyclicity of the declared graph.
known = set(declared) | on_disk
for name, targets in sorted(declared.items()):
    for target in sorted(targets):
        if target == name:
            fails.append(f"{parent}/{name}: allowlist lists itself")
        elif target not in known:
            fails.append(f"{parent}/{name}: allowlist names unknown sibling `{target}`")

found_cycles = set()


def walk_cycles(start, node, path):
    for nxt in sorted(declared.get(node, ())):
        if nxt == start:
            found_cycles.add(tuple(path))
        elif nxt > start and nxt not in path:
            walk_cycles(start, nxt, path + [nxt])


for start in sorted(declared):
    walk_cycles(start, start, [start])
for cycle in sorted(found_cycles):
    fails.append(f"{parent}: declared sibling-import cycle: " + " -> ".join(cycle + (cycle[0],)))

# 4. Scan every non-test source file in each subdomain and flat sibling file.
all_subdomains = on_disk | set(declared)


def check_file(path, current_subdomain, owner_label, allowed):
    use_entries, path_refs = extract_refs(path)
    aliases_by_mod = {}
    changed = True
    while changed:
        changed = False
        for cur_mod, _line, segs, alias, is_glob, leading_global in use_entries:
            if leading_global or is_glob or not alias or alias == "_":
                continue
            mod_aliases = aliases_by_mod.setdefault(cur_mod, {})
            resolved = resolve_segs(cur_mod, segs, mod_aliases)
            if (
                resolved is not None
                and len(resolved) <= len(parent_prefix)
                and parent_prefix[:len(resolved)] == resolved
            ):
                if mod_aliases.get(alias) != resolved:
                    mod_aliases[alias] = resolved
                    changed = True

    rel_file = os.path.relpath(path, os.getcwd())
    allowed_desc = ", ".join(sorted(allowed)) if allowed else "none"
    seen = set()

    for cur_mod, lineno, segs, _alias, is_glob, leading_global in use_entries:
        if leading_global:
            continue
        resolved = resolve_segs(cur_mod, segs, aliases_by_mod.get(cur_mod, {}))
        if resolved is None:
            continue
        if is_glob and resolved == parent_prefix:
            key = (lineno, "*")
            if key not in seen:
                seen.add(key)
                fails.append(
                    f"{rel_file}:{lineno}: `{owner_label}` uses wildcard import of `{parent}`, "
                    f"which imports every sibling subdomain (STD-02 R61)"
                )
            continue
        if len(resolved) > len(parent_prefix) and resolved[:len(parent_prefix)] == parent_prefix:
            target = resolved[len(parent_prefix)]
            if target in all_subdomains and target != current_subdomain and target not in allowed:
                key = (lineno, target)
                if key not in seen:
                    seen.add(key)
                    fails.append(
                        f"{rel_file}:{lineno}: `{owner_label}` imports undeclared sibling "
                        f"`{parent}::{target}` (allowed: {allowed_desc}) (STD-02 R61)"
                    )

    for cur_mod, lineno, segs in path_refs:
        resolved = resolve_segs(cur_mod, segs, aliases_by_mod.get(cur_mod, {}))
        if resolved is None:
            continue
        if len(resolved) > len(parent_prefix) and resolved[:len(parent_prefix)] == parent_prefix:
            target = resolved[len(parent_prefix)]
            if target in all_subdomains and target != current_subdomain and target not in allowed:
                key = (lineno, target)
                if key not in seen:
                    seen.add(key)
                    fails.append(
                        f"{rel_file}:{lineno}: `{owner_label}` references undeclared sibling "
                        f"`{parent}::{target}` (allowed: {allowed_desc}) (STD-02 R61)"
                    )


for name in sorted(on_disk):
    allowed = declared.get(name, set())
    sub_dir = os.path.join(parent_dir, name)
    for dirpath, dirnames, filenames in os.walk(sub_dir):
        dirnames[:] = [
            dirname for dirname in sorted(dirnames) if dirname != "tests"
        ]
        for fn in sorted(filenames):
            if fn.endswith(".rs"):
                check_file(os.path.join(dirpath, fn), name, f"{parent}/{name}", allowed)

for flat in flat_files:
    flat_name = os.path.basename(flat)[:-3]
    check_file(flat, None, f"{parent}/{flat_name}", set())

for msg in fails:
    print(f"dependency-direction: {msg}", file=sys.stderr)
sys.exit(1 if fails else 0)
PY
  then
    fail=1
  fi
}

check_subdomain_imports "$CORE" "app" "$APP_SIBLING_IMPORTS"
check_subdomain_imports "$CORE" "format" "$FORMAT_SIBLING_IMPORTS"
# An app's rules are pure: no store, no context, no composition (R5).
for rules in "$CORE"/app/*/rule.rs "$CORE"/app/*/rule; do
  [[ -e "$rules" ]] || continue
  ban "$rules" \
      'crate::composition|cw_app\b|Ctx\b|Store\b|Snapshot|Tx\b' \
      "${rules#"$CORE"/}: rules are pure functions over record shapes"
  ban_import "$rules" 'crate' 'composition' \
      "${rules#"$CORE"/}: rules are pure functions over record shapes"
done

# Binary: argument declarations, the mapping to an app, rendering (R2). It
# names only the core, and its handlers open no store and read no environment.
ban "crates/canon" \
    'canon_store|cw_(base|fs|sqlite|app)\b|rusqlite\b' \
    "the binary names only canon-core"
ban "$CLI/command" \
    'Store\b|Runtime::|start\(|Ctx\b|\bEnv\b' \
    "a command handler maps arguments to an app command; it receives no environment, \
opens no store and starts no runtime"
# How check.sh ended is the check app's to read (`Outcome::failure`): the
# handler, a file or a directory, names no termination variant and no
# deadline, whatever path or alias brings them in. It may still pass the
# outcome's exit code to the payload.
for handler in "$CLI/command/check.rs" "$CLI/command/check"; do
  ban "$handler" \
      '\b(Ended|Exited|Signaled|TimedOut|Interrupted|DEADLINE)\b' \
      "the check handler takes a script's failure from the check app's Outcome::failure"
done
# Rendering is derived from payloads only; it never reaches back up (R1).
ban "$CLI/output" \
    'crate::(cli|command)' \
    "output must not import cli or command"
ban_import "$CLI/output" 'crate' 'cli|command' \
    "output must not import cli or command"

# rusqlite is named only inside canon-store, tests included: another
# crate's test that needs hand-made store state uses the store's
# `test-support` feature.
sqlite_hits=$(grep -rnHE --include='*.rs' '\b(rusqlite|cw_sqlite)\b' crates 2>/dev/null \
    | grep -v '^crates/canon-store/' | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' || true)
if [[ -n "$sqlite_hits" ]]; then
  echo "$sqlite_hits" >&2
  err "rusqlite and cw_sqlite are named only inside canon-store"
fi

# The kit's test isolation is for tests only: no non-test source names it.
ban crates \
    'cw_testkit' \
    "cw-testkit is a dev-dependency: only test code names it"

# Persisted shapes never fabricate a timestamp on read (R16).
ban crates \
    'serde\(default *= *"[A-Za-z_:]*(now|now_utc)"' \
    "a persisted timestamp must not default to the current time"

# Retired paths stay retired (R17). List a path here when you delete a module.
retired_paths=(
  crates/canon/src/app.rs
  crates/canon/src/audit_middleware.rs
  crates/canon/src/tests/app.rs
  crates/canon/src/tests/audit_middleware.rs
  crates/canon-core/src/error.rs
  crates/canon-core/src/query.rs
  crates/canon-core/src/store
  crates/canon-core/src/tests/query.rs
  crates/canon-core/tests/store.rs
  crates/canon/src/command.rs
  crates/canon/src/tests/command.rs
  crates/canon-core/src/fsio.rs
  crates/canon-core/src/store.rs
  crates/canon-core/src/tests/fsio.rs
  crates/canon-core/src/tests/store.rs
  crates/canon-core/src/runtime/errors.rs
  crates/canon-store/src/db/tests/fsio.rs
  crates/canon-store/src/db/format.rs
  crates/canon-store/src/db/tests/format.rs
  crates/canon-core/src/runtime
  crates/canon-core/src/test_support.rs
  crates/canon-store/src/repository/audit
  crates/canon-store/src/contract/audit.rs
  crates/canon-core/src/note.rs
  crates/canon-core/src/tests/note.rs
  crates/canon-core/src/app/audit
  crates/canon/src/command/audit.rs
  crates/canon/src/output/audit.rs
)
for retired in "${retired_paths[@]}"; do
  [[ -e "$retired" ]] && err "retired path exists again: $retired"
done

# Crate edges last: the module bans above run even where Cargo cannot.
check_crate_edges

# The module import graph is acyclic (STD-02 R6, R39).
./scripts/check-module-cycles.sh || fail=1

# No deny(warnings) in source, tests included (STD-02 R35): warnings are
# denied by CI's `-D warnings`, never by the code.
pkg_dirs=()
while IFS= read -r manifest; do
  [[ -n "$manifest" ]] && pkg_dirs+=("$(dirname "$manifest")")
done < <(jq -r '.packages[].manifest_path' <<<"$metadata")
if [[ ${#pkg_dirs[@]} -gt 0 ]]; then
  deny_hits=$(grep -rnHE --include='*.rs' \
      'deny\([[:space:]]*warnings[[:space:]]*\)' "${pkg_dirs[@]}" 2>/dev/null || true)
  if [[ -n "$deny_hits" ]]; then
    echo "$deny_hits" >&2
    err "deny(warnings) in source: CI denies warnings with -D warnings (STD-02 R35)"
  fi
fi

if [[ "$fail" -eq 0 ]]; then
  echo "dependency-direction: ok"
fi
exit "$fail"
