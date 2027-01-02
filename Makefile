.PHONY: help build test goldens fmt fmt-check clippy deny msrv msrv-version structure standards-check docs-check plugin-check plugin-sync plugin-validate release-version-check release-key-check release-test orbit-plugin-check orbit-plugin-test orbit-plugin-conformance orbit-plugin-export installer-test feature-board doc-index ci-fast ci-lint ci install clean cleanup-branches

CARGO ?= cargo
# Every build uses the committed Cargo.lock as is; a stale lock fails instead
# of being rewritten (STD-05 R23).
LOCKED := --locked
BINARY := canon
INSTALL_BIN_DIR ?= $(HOME)/.cargo/bin
# `make goldens UPDATE=1` rewrites the golden files instead of comparing.
UPDATE ?=
# `STANDARDS_STRICT=1` makes a missing docs/standards/ a failure (CI sets it).
STANDARDS_STRICT ?=
# GitHub Actions sets CI=true. There a missing gate tool fails the gate;
# locally it warns and skips or falls back (STD-04 R10).
CI ?=
# `make cleanup-branches CONFIRM=1` passes `--confirm` to remove selected
# worktrees and branches; default is a dry run.
CONFIRM ?=
# Whether this workspace has no packages yet (from Cargo, not a path glob).
# Only a successful `cargo metadata` with an empty `packages` array skips
# Cargo targets; a broken manifest or missing cargo falls through and fails.
WORKSPACE_EMPTY := $(shell $(CARGO) metadata --format-version 1 --no-deps --offline 2>/dev/null | python3 -I -c 'import json, sys; data = json.load(sys.stdin); print("yes" if not data.get("packages") else "no")' 2>/dev/null)

# The oldest Rust the code supports: `rust-version` in Cargo.toml, its one
# statement. The pinned toolchain is rust-toolchain.toml's.
MSRV := $(shell sed -n 's/^rust-version = "\(.*\)"$$/\1/p' Cargo.toml)
# The gates a run went without, one line per missing tool, for the closing
# line of `make ci`.
SKIPPED_GATES := target/skipped-gates

# $(call missing_tool,<tool>,<what it provides>): fail under CI, else warn
# and record the gate as skipped.
define missing_tool
	if [ "$(CI)" = "true" ]; then \
		echo "error: $(1) is not installed; CI requires it for $(2)." >&2; exit 1; \
	fi; \
	echo "warning: $(1) not installed; continuing without $(2) (CI requires it)." >&2; \
	echo "         install: cargo install $(1) --locked" >&2; \
	mkdir -p target; echo "$(1) ($(2))" >>$(SKIPPED_GATES)
endef

help:
	@echo "canon make targets"
	@echo ""
	@echo "  make ci-fast          Pre-handoff gate, no compile: fmt, structure, docs, standards, plugins"
	@echo "  make ci-lint          clippy -D warnings + cargo-deny (skipped locally if not installed)"
	@echo "  make test             All tests (nextest when installed, else cargo test) + doctests"
	@echo "  make goldens          Compare --help and output goldens with the built binary"
	@echo "  make goldens UPDATE=1 Regenerate goldens after an intended surface change"
	@echo "  make standards-check  Run the vendored standards check (docs/standards/check.sh)"
	@echo "  make plugin-check     Check the plugin's skill mirror, versions and MCP entries"
	@echo "  make plugin-sync      Mirror skills/canon/ into plugin/skills/canon/"
	@echo "  make plugin-validate  Validate plugin/ with Claude Code (needs claude; local, before a release)"
	@echo "  make release-version-check  Check shipped versions match Cargo.toml and the install pins agree"
	@echo "  make release-key-check    Check install.sh and the npm installer trust exactly release-signing.pub"
	@echo "  make release-test         The release publish and promotion scripts, offline"
	@echo "  make orbit-plugin-check  The Orbit adapter's unit tests (python3, git, ps; no compile)"
	@echo "  make orbit-plugin-test   The Orbit adapter's tests against the built canon"
	@echo "  make installer-test   Run install.sh against the built canon with a fake download (no network)"
	@echo "  make orbit-plugin-conformance  orbit plugin validate and test (needs orbit; local)"
	@echo "  make orbit-plugin-export REV=<commit> OUT=<dir>  The adapter's archive and manifest"
	@echo "  make feature-board    Regenerate the design feature board"
	@echo "  make doc-index        Regenerate docs/INDEX.md from each document's summary"
	@echo "  make ci               Everything above; what CI runs. Its last line names any gate"
	@echo "                       skipped for a missing tool"
	@echo "  make msrv             Check every target with the oldest supported Rust (CI's msrv job)"
	@echo "  make build | fmt | install | clean"
	@echo "  make cleanup-branches  List every worktree and local branch except the primary and invoking checkouts, main, agent-main and their checked-out branches; CONFIRM=1 saves uncommitted and ignored files, build output excepted, and pins unmerged tips before removal, keeping worktrees with changed or unverifiable state since backup, failed or incomplete inspections, unsavable backups, staged or unreadable missing-worktree indexes, hidden edits, unsaved submodule work or locks, and branches whose tip moved since inspection or that a kept worktree or an in-progress rebase or bisect holds; branch configuration stays in place; do not run on a host where an Orbit drain is in progress (DESTRUCTIVE)"

# ---------------------------------------------------------------------------
# Cargo targets: skipped while the workspace has no crate
# ---------------------------------------------------------------------------

ifeq ($(WORKSPACE_EMPTY),yes)

build fmt fmt-check clippy deny msrv test goldens orbit-plugin-test install clean:
	@echo "$@: workspace has no packages yet; skipping" >&2

else

build:
	$(CARGO) build --workspace $(LOCKED)

fmt:
	$(CARGO) fmt --all

# STD-12 R11: rustfmt on the stable toolchain is the layout gate, and
# rustfmt.toml sets only stable options: stable rustfmt warns about an
# unstable one and ignores it, so that warning fails the gate. Its stderr is
# kept in target/ for the check.
fmt-check:
	@set -e; mkdir -p target; log=target/fmt-check.log; \
	status=0; $(CARGO) fmt --all -- --check 2>"$$log" || status=$$?; \
	cat "$$log" >&2; \
	if grep -qi 'unstable features are only available in nightly' "$$log"; then \
		echo "error: rustfmt.toml sets an option that is unstable on this toolchain (STD-12 R11)" >&2; exit 1; \
	fi; \
	exit $$status

clippy:
	$(CARGO) clippy --workspace --all-targets $(LOCKED) -- -D warnings

# The oldest supported Rust builds every target. It needs that toolchain
# (`rustup toolchain install $(MSRV)`), so it runs in CI's msrv job rather
# than in `make ci`.
msrv:
	$(CARGO) +$(MSRV) check --workspace --all-targets $(LOCKED)

# Supply chain (STD-02 R23, STD-05 R23/R24): advisories, licenses, sources.
deny:
	@set -e; if $(CARGO) deny --version >/dev/null 2>&1; then \
		advisory_db="$${CARGO_HOME:-$$HOME/.cargo}/advisory-dbs"; \
		parent="$$advisory_db"; \
		while [ ! -e "$$parent" ] && [ ! -L "$$parent" ]; do parent=$$(dirname "$$parent"); done; \
		if [ -d "$$parent" ] && [ -w "$$parent" ] && [ -x "$$parent" ] \
			&& { [ ! -e "$$advisory_db/db.lock" ] || [ -w "$$advisory_db/db.lock" ]; }; then \
			$(CARGO) deny check; \
		else \
			mkdir -p target/cargo-deny; \
			config=$$(mktemp target/cargo-deny/config.XXXXXXXX); \
			trap 'rm "$$config"' EXIT; \
			awk '{print} /^\[advisories\]$$/ {print "db-path = \"target/cargo-deny/advisory-dbs\""}' deny.toml > "$$config"; \
			$(CARGO) deny check --config "$$config"; \
		fi; \
	else \
		$(call missing_tool,cargo-deny,the supply-chain check); \
	fi

# nextest enforces per-test timeouts (.config/nextest.toml, STD-03 R21/R22)
# and fails a selection that matches no test (STD-04 R10); plain cargo test
# does neither, so the fallback says so. nextest does not run doctests, so
# they are a second leg; the store crate carries at least one (STD-04 R14).
test:
	@if $(CARGO) nextest --version >/dev/null 2>&1; then \
		$(CARGO) nextest run --workspace --all-targets $(LOCKED) --no-tests=fail; \
	else \
		$(call missing_tool,cargo-nextest,per-test timeouts and the zero-test check); \
		$(CARGO) test --workspace --all-targets $(LOCKED); \
	fi
	$(CARGO) test --workspace --doc $(LOCKED)

# Goldens of the shipped surface (STD-01 R24): captured from the built binary
# and the MCP server's `tools/list`.
goldens:
	@set -e; if $(CARGO) nextest --version >/dev/null 2>&1; then \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) nextest run -p $(BINARY) --test golden $(LOCKED) --no-tests=fail; \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) nextest run -p $(BINARY) --test mcp tools_list_matches_its_golden $(LOCKED) --no-tests=fail; \
	else \
		$(call missing_tool,cargo-nextest,the zero-test check); \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) test -p $(BINARY) --test golden $(LOCKED); \
		UPDATE_GOLDENS=$(if $(UPDATE),1,0) $(CARGO) test -p $(BINARY) --test mcp tools_list_matches_its_golden $(LOCKED); \
	fi

install:
	$(CARGO) build --release --bin $(BINARY) $(LOCKED)
	install -d $(INSTALL_BIN_DIR)
	install -m 755 target/release/$(BINARY) $(INSTALL_BIN_DIR)/$(BINARY)

clean:
	$(CARGO) clean

endif

# ---------------------------------------------------------------------------
# Gates that need no build
# ---------------------------------------------------------------------------

# The release installer (install.sh, RELEASING.md): its syntax, then the
# installer against the built canon with a fake `curl`, covering a checksum
# mismatch, an unsupported platform and a bad tag (scripts/test-install.sh).
# The release workflow runs the same script on each target's release binary.
installer-test:
	$(CARGO) build -p $(BINARY) $(LOCKED)
	sh -n install.sh
	sh scripts/test-install.sh

orbit-plugin-test:
	$(CARGO) build -p $(BINARY) $(LOCKED)
	CANON_BIN="$(CURDIR)/target/debug/$(BINARY)" $(ORBIT_PLUGIN_TESTS) -p 'test_integration.py'

# Source-only structure checks: the architecture map (STD-02 R43), dependency
# direction and no import cycle (STD-02 R1-R6, R39), unit-test module reachability (STD-02 R19), terminal/stream ownership (STD-01 R17),
# a recorded STD-04 R23 reason in each touched unit-test file, process creation
# in gate scripts only through scripts/bounded_run/, singular names
# (STD-12 R1) and shell style (STD-12 R2, R4, R5). The Rust layout rules
# rustfmt cannot check are standards-check's: its vendored STD-12 script.
structure:
	python3 -I .github/test_ci_docs.py
	python3 -I .github/test_ci_macos.py
	python3 scripts/check-test-children.py
	python3 scripts/check-unit-test-reasons.py
	python3 -I scripts/check-script-spawns.py
	./scripts/check-architecture-map.sh
	./scripts/check-dependency-direction.sh
	./scripts/check-test-modules.sh
	./scripts/check-terminal-guard.sh
	./scripts/check-singular-names.sh
	./scripts/check-source-style.sh
	sh scripts/check-private-task-ids.sh

# The constellation standards this repo adopted are vendored under
# docs/standards/ with the check.sh that verifies them. Without it this warns
# and passes; with STANDARDS_STRICT=1 (set in CI) it fails.
STANDARDS_HINT := Outside the constellation umbrella the standards are plain vendored files that docs/standards/check.sh only verifies; restore docs/standards/ from the copy this repository came from.
standards-check:
	@if [ -f docs/standards/check.sh ]; then \
		sh docs/standards/check.sh; \
	elif [ "$(STANDARDS_STRICT)" = "1" ]; then \
		echo "error: standards not vendored (no docs/standards/check.sh)." >&2; \
		echo "       $(STANDARDS_HINT)" >&2; \
		exit 1; \
	else \
		echo "warning: standards not vendored (no docs/standards/check.sh); skipping." >&2; \
		echo "         $(STANDARDS_HINT)" >&2; \
	fi

# Pre-handoff gate for agents: no compile, and every parity check CI runs
# that needs no build (STD-04 R12). Goldens need the binary, so they are
# their own target.
docs-check:
	python3 scripts/check-readme.py
	python3 scripts/check-install-docs.py
	python3 scripts/check-security-profile.py
	python3 scripts/check-doc-frontmatter.py
	python3 scripts/generate-feature-board.py --check
	python3 scripts/check-doc-links.py
	python3 scripts/check-doc-line-citations.py
	python3 scripts/generate-doc-index.py --check

# The skill's one source is skills/canon/; the plugin carries a byte-identical
# mirror (STD-11 R2), every manifest carries the workspace version, and each
# provider's MCP entry runs `canon mcp`.
plugin-check:
	python3 -I scripts/sync-plugin.py --check

plugin-sync:
	python3 -I scripts/sync-plugin.py

# Claude Code's own check of plugin/ as a Claude Code plugin. It needs the
# claude program, so it runs locally before a release and is no CI requirement;
# without the program it says so plainly and fails.
plugin-validate:
	@if ! command -v claude >/dev/null 2>&1; then \
		echo "error: claude is not on PATH; make plugin-validate needs Claude Code installed (it runs locally before a release, not in CI)." >&2; \
		exit 1; \
	fi; \
	claude plugin validate plugin

# Every shipped manifest (npm/package.json, plugin manifests, marketplace,
# plugin/.orbit-plugin/plugin.yaml) and workspace entry in Cargo.lock carries the
# exact [workspace.package].version from Cargo.toml (RELEASING.md).
release-version-check:
	python3 -I scripts/check-release-version.py

# install.sh embeds the one release signing public key committed as
# release-signing.pub (RELEASING.md, Release signing key).
release-key-check:
	sh scripts/check-installer-pubkey.sh

# The release publish and promotion scripts against a fake gh and scratch
# repositories (STD-16 R3 to R10). Needs bash, Git 2.38 or later, Python 3
# (python3), openssl, sha256sum or shasum, and standard Unix utilities.
release-test:
	bash scripts/test-release.sh

# The Orbit adapter (plugin/.orbit-plugin/, its README): the unit tests need python3,
# git and a compatible system ps for the native-child fixtures (README, Tests);
# orbit-plugin-test runs every tool against fixture repositories with
# the built canon and a fake orbit. The conformance goldens need an installed
# orbit, which CI does not have, so orbit-plugin-conformance stays local.
ORBIT_PLUGIN_TESTS := python3 -I -B -m unittest discover -s plugin/.orbit-plugin/tests
orbit-plugin-check:
	$(ORBIT_PLUGIN_TESTS) -p 'test_unit.py'

orbit-plugin-conformance:
	orbit plugin validate plugin
	PATH="$(CURDIR)/target/debug:$$PATH" orbit plugin test plugin --grant fs,orbit_tools,agent_tools

orbit-plugin-export:
	@[ -n "$(REV)" ] && [ -n "$(OUT)" ] || { echo "usage: make orbit-plugin-export REV=<commit> OUT=<dir>" >&2; exit 2; }
	python3 -I scripts/export-orbit-plugin.py --rev "$(REV)" --out "$(OUT)"

feature-board:
	python3 scripts/generate-feature-board.py

doc-index:
	python3 scripts/generate-doc-index.py

ci-fast: fmt-check structure standards-check docs-check plugin-check release-version-check release-key-check release-test orbit-plugin-check

ci-lint: clippy deny

msrv-version:
	@echo $(MSRV)

# Full pass. Keep aligned with .github/workflows/ci.yml. The gates run in
# order in a sub-make, so the closing line sees every skip they recorded.
ci:
	@mkdir -p target; : >$(SKIPPED_GATES)
	@$(MAKE) --no-print-directory ci-fast ci-lint test goldens orbit-plugin-test installer-test
	@if [ -s $(SKIPPED_GATES) ]; then \
		echo "ci: passed, but skipped for a missing tool: $$(sort -u $(SKIPPED_GATES) | paste -sd ';' - | sed 's/;/; /g')" >&2; \
	else \
		echo "ci: passed; no gate skipped for a missing tool" >&2; \
	fi

# Destructive with CONFIRM=1: force-removes selected worktrees and deletes
# selected branch refs at their inspected tips after saving recoverable work.
cleanup-branches:
ifeq ($(CONFIRM),1)
	./scripts/cleanup-branches.sh --confirm
else
	./scripts/cleanup-branches.sh
endif
