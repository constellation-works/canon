#!/usr/bin/env bash
# scripts/check-source-style.sh — the STD-12 shell style checks: R2 one-letter
# bindings, R4 a blank line before each function and R5 line width, on
# SHELL_SOURCES.
#
# The Rust layout checks are not here: docs/standards/check.sh runs the canon's
# vendored script for them. The checks, the files they read and their entry
# point are in scripts/check-source-style.py, which this runs in its `shell`
# mode.
set -euo pipefail
cd "$(dirname "$0")/.."
exec python3 -I scripts/check-source-style.py shell
