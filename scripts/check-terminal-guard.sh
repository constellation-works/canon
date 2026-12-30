#!/usr/bin/env bash
# scripts/check-terminal-guard.sh — STD-01 R12/R17 and STD-02 R15.
#
# clippy::disallowed_methods in clippy.toml rejects calls to stdout, stderr
# and IsTerminal::is_terminal. This guard covers spellings that lint cannot
# resolve as calls: imports of the stream functions and terminal/format
# variable names, whose values are only visible as string literals.
set -euo pipefail
cd "$(dirname "$0")/.."

# A workspace with no crate yet has nothing to check.
if [[ ! -d crates ]]; then
  echo "terminal-guard: no crates yet; nothing to check"
  exit 0
fi

command -v python3 >/dev/null 2>&1 || {
  echo "terminal-guard: cannot run: python3 not found" >&2
  exit 2
}

OUTPUT_DIR=crates/canon/src/output

exec python3 -I -c '
import os, re, sys

# `python3 -I` leaves scripts/ off sys.path, so add it for the package, and
# write no bytecode cache into the repository.
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.abspath("scripts"))

from source_style.lexer import lex

output_dir = os.path.normpath(sys.argv[1])
pattern = re.compile(
    r"\"NO_COLOR\"|\"CLICOLOR_FORCE\"|\"TERM\"|\"COLUMNS\"|CANON_FORMAT"
)
token_re = re.compile(r"::|[A-Za-z_][A-Za-z0-9_]*|[{}(),;*]")

def views(text):
    """The source without comments, and the same with literal contents blanked too.

    Both keep every line and column. Import scanning reads the second, so sample
    code inside a string is not an import; the variable names are in the first.
    """
    lines, literals = lex(text)
    code = [list(line.code_text) for line in lines]
    for start, end in literals:
        for line, chars in zip(lines, code):
            low = max(start, line.start) - line.start
            high = min(end, line.start + len(line.text)) - line.start
            if low < high:
                chars[low:high] = line.text[low:high]
    named = ["".join(chars) for chars in code]
    return named, [line.code_text for line in lines]

def imported_stdio_lines(cleaned):
    """Line numbers of `use` statements importing `io::stdout` or `io::stderr`."""
    tokens = []
    for match in token_re.finditer(cleaned):
        lineno = cleaned.count("\n", 0, match.start()) + 1
        tokens.append((match.group(0), lineno))
    length = len(tokens)
    bad_lines = set()

    def parse_tree(prefix, pos):
        segs = list(prefix)
        while pos < length:
            tok, lineno = tokens[pos]
            if tok == "{":
                pos += 1
                # A semicolon ends the statement, even inside an unclosed group.
                while pos < length and tokens[pos][0] not in ("}", ";"):
                    pos = parse_tree(segs, pos)
                    if pos < length and tokens[pos][0] == ",":
                        pos += 1
                if pos < length and tokens[pos][0] == "}":
                    pos += 1
                return pos
            if tok == "::":
                pos += 1
                continue
            if tok == "*":
                return pos + 1
            if tok == "as":
                pos += 1
                if pos < length and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", tokens[pos][0]):
                    pos += 1
                return pos
            if tok in (",", "}", ";"):
                return pos
            if tok == "self" and segs:
                pos += 1
                if pos < length and tokens[pos][0] == "as":
                    pos += 2
                return pos
            segs.append(tok)
            if len(segs) >= 2 and segs[-2] == "io" and segs[-1] in ("stdout", "stderr"):
                bad_lines.add(lineno)
            pos += 1
            if pos < length and tokens[pos][0] != "::":
                if tokens[pos][0] == "as":
                    pos += 1
                    if pos < length and re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", tokens[pos][0]):
                        pos += 1
                return pos
        return pos

    index = 0
    while index < length:
        if tokens[index][0] == "use":
            index = parse_tree([], index + 1)
            if index < length and tokens[index][0] == ";":
                index += 1
        else:
            index += 1
    return bad_lines

hits = []
for dirpath, dirnames, filenames in os.walk("crates"):
    dirnames[:] = [dirname for dirname in sorted(dirnames) if dirname != "tests"]
    norm_dir = os.path.normpath(dirpath)
    if norm_dir == output_dir or norm_dir.startswith(output_dir + os.sep):
        continue
    for filename in sorted(filenames):
        if not filename.endswith(".rs"):
            continue
        path = os.path.join(dirpath, filename)
        raw_text = open(path, encoding="utf-8").read()
        raw_lines = raw_text.split("\n")
        named_lines, code_lines = views(raw_text)
        matched_lines = set(imported_stdio_lines("\n".join(code_lines)))
        for idx, line in enumerate(named_lines, 1):
            if pattern.search(line):
                matched_lines.add(idx)
        for lineno in sorted(matched_lines):
            hits.append(f"{path}:{lineno}:{raw_lines[lineno - 1]}")

if hits:
    for hit in hits:
        print(hit, file=sys.stderr)
    print(
        f"terminal-guard: terminal state and std streams belong to {output_dir} only",
        file=sys.stderr,
    )
    sys.exit(1)
print("terminal-guard: ok")
' "$OUTPUT_DIR"
