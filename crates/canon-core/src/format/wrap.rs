//! The one-line-per-block rule of a canon's Markdown (docs/format.md §3):
//! each paragraph, list item and table row stays on one source line.
//!
//! Frontmatter, fenced code, HTML comments, nested list items and a
//! deliberate hard break (two trailing spaces or an odd trailing backslash)
//! are allowed. The rules follow the canon lint, so a canon that passed
//! it passes this.

/// The kind of block that spans more than one source line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// A paragraph.
    Paragraph,
    /// A list item.
    ListItem,
    /// A table row.
    TableRow,
}

impl Block {
    /// How a finding names the block.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::ListItem => "list item",
            Self::TableRow => "table row",
        }
    }
}

/// The state carried from one line to the next.
#[derive(Default)]
struct Scan {
    found: Vec<(usize, Block)>,
    previous: Option<Block>,
    start: usize,
    hard_break: bool,
    reported: bool,
    quote_depth: usize,
    list_indents: Vec<usize>,
}

impl Scan {
    /// Forget the open block.
    fn reset(&mut self) {
        self.previous = None;
        self.hard_break = false;
        self.reported = false;
    }

    /// Record the open block once, as spanning more than one line.
    fn report(&mut self) {
        if !self.reported {
            if let Some(kind) = self.previous {
                self.found.push((self.start, kind));
            }
            self.reported = true;
        }
    }

    /// Open a block of `kind` at `line_number`.
    fn open(&mut self, kind: Block, line_number: usize, hard_break: bool) {
        self.previous = Some(kind);
        self.start = line_number;
        self.hard_break = hard_break;
        self.reported = false;
    }
}

/// Each block of `text` that spans more than one source line, as its first
/// line number (from 1) and its kind.
#[must_use]
pub fn wrapped(text: &str) -> Vec<(usize, Block)> {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut index = 0;
    if lines.first() == Some(&"---")
        && let Some(close) = lines.iter().skip(1).position(|line| *line == "---")
    {
        index = close + 2;
    }
    let mut scan = Scan::default();
    let mut fence: Option<(char, usize)> = None;
    let mut in_comment = false;
    while index < lines.len() {
        let line_number = index + 1;
        let line = lines[index];
        index += 1;
        if let Some((fence_char, fence_len)) = fence {
            if closes_fence(line, fence_char, fence_len) {
                fence = None;
                scan.reset();
            }
            continue;
        }
        if in_comment {
            if line.contains("-->") {
                in_comment = false;
                scan.reset();
            }
            continue;
        }
        let (depth, inner) = unquote(line);
        let next = lines.get(index).copied();
        if depth == 0
            && scan.quote_depth > 0
            && !inner.trim().is_empty()
            && matches!(scan.previous, Some(Block::Paragraph | Block::ListItem))
            && !opens_block(inner, next, &scan)
        {
            if !scan.hard_break {
                scan.report();
            }
            scan.hard_break = has_hard_break(line);
            continue;
        }
        if depth != scan.quote_depth {
            scan.reset();
            scan.list_indents.clear();
        }
        scan.quote_depth = depth;
        if inner.trim().is_empty() {
            scan.reset();
            continue;
        }
        if let Some(opened) = opens_fence(inner) {
            fence = Some(opened);
            scan.reset();
            continue;
        }
        let trimmed = inner.trim_start();
        if let Some(after) = trimmed.strip_prefix("<!--") {
            in_comment = !after.contains("-->");
            scan.reset();
            continue;
        }
        if is_heading(inner) || is_rule(inner) {
            scan.reset();
            scan.list_indents.clear();
            continue;
        }
        if trimmed.starts_with('|') {
            scan.open(Block::TableRow, line_number, false);
            scan.list_indents.clear();
            continue;
        }
        if let Some(indent) = list_marker(inner, &scan) {
            scan.list_indents.retain(|known| *known <= indent);
            if !scan.list_indents.contains(&indent) {
                scan.list_indents.push(indent);
            }
            scan.open(Block::ListItem, line_number, has_hard_break(inner));
            continue;
        }
        match scan.previous {
            Some(Block::Paragraph | Block::ListItem) if scan.hard_break => {
                scan.hard_break = has_hard_break(inner);
            }
            Some(_) => {
                scan.report();
                scan.hard_break = has_hard_break(inner);
            }
            None => {
                let indent = inner.len() - inner.trim_start_matches([' ', '\t']).len();
                scan.list_indents.retain(|known| *known < indent);
                scan.open(Block::Paragraph, line_number, has_hard_break(inner));
            }
        }
    }
    scan.found
}

/// Whether a line opens a block that ends a preceding blockquote paragraph
/// or list item instead of lazily continuing it.
fn opens_block(inner: &str, next: Option<&str>, scan: &Scan) -> bool {
    let trimmed = inner.trim_start();
    opens_fence(inner).is_some()
        || trimmed.starts_with("<!--")
        || is_heading(inner)
        || is_rule(inner)
        || opens_table(inner, next)
        || list_marker(inner, scan).is_some()
}

/// Whether `header` and `next` open an unquoted GFM pipe table: both lines
/// start with at most three spaces and a `|`, `next` is a delimiter row, and
/// both rows have the same positive number of cells.
fn opens_table(header: &str, next: Option<&str>) -> bool {
    let Some(next) = next else {
        return false;
    };
    let (Some(header_cells), Some(delimiter_cells)) =
        (table_row_cells(header), delimiter_row_cells(next))
    else {
        return false;
    };
    header_cells > 0 && header_cells == delimiter_cells
}

/// The cell count of an unquoted pipe-led table row, or `None` if `line`
/// does not start with at most three spaces and a `|`.
fn table_row_cells(line: &str) -> Option<usize> {
    Some(table_row_cell_list(line)?.len())
}

/// The cell count of an unquoted pipe-led GFM delimiter row, or `None` if
/// `line` is not one.
fn delimiter_row_cells(line: &str) -> Option<usize> {
    let cells = table_row_cell_list(line)?;
    cells
        .iter()
        .copied()
        .all(is_delimiter_cell)
        .then_some(cells.len())
}

/// The cells of an unquoted pipe-led table row, or `None` if `line` does
/// not start with at most three spaces and a `|`. A bare `|` has no cells,
/// while `||` has one empty cell; both leave an empty body once the
/// optional trailing pipe is stripped, so the split alone cannot tell
/// them apart.
fn table_row_cell_list(line: &str) -> Option<Vec<&str>> {
    let (body, stripped_trailing) = table_row_body(line)?;
    if body.is_empty() {
        return Some(if stripped_trailing {
            vec![""]
        } else {
            Vec::new()
        });
    }
    Some(split_table_cells(body))
}

/// The content of a pipe-led table row between its leading `|` and optional
/// unescaped trailing `|`, and whether such a trailing pipe was stripped,
/// when indented at most three spaces.
fn table_row_body(line: &str) -> Option<(&str, bool)> {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    if spaces > 3 {
        return None;
    }
    let rest = line[spaces..]
        .strip_prefix('|')?
        .trim_end_matches([' ', '\t']);
    let stripped = rest.strip_suffix('|').filter(|before| !is_escaped(before));
    let body = stripped.unwrap_or(rest);
    Some((body, stripped.is_some()))
}

/// Split a table row body on unescaped `|` characters.
fn split_table_cells(body: &str) -> Vec<&str> {
    if body.is_empty() {
        return Vec::new();
    }
    let mut cells = Vec::new();
    let mut start = 0;
    let mut backslashes = 0;
    for (index, byte) in body.bytes().enumerate() {
        if byte == b'\\' {
            backslashes += 1;
            continue;
        }
        if byte == b'|' && backslashes % 2 == 0 {
            cells.push(&body[start..index]);
            start = index + 1;
        }
        backslashes = 0;
    }
    cells.push(&body[start..]);
    cells
}

/// Whether a cell in a GFM table delimiter row holds only optional colons
/// around one or more hyphens (and surrounding spaces or tabs).
fn is_delimiter_cell(cell: &str) -> bool {
    let trimmed = cell.trim_matches([' ', '\t']);
    let inner = trimmed.strip_prefix(':').unwrap_or(trimmed);
    let inner = inner.strip_suffix(':').unwrap_or(inner);
    !inner.is_empty() && inner.bytes().all(|byte| byte == b'-')
}

/// Whether the character immediately after `prefix` is escaped by an odd
/// run of trailing backslashes.
fn is_escaped(prefix: &str) -> bool {
    let backslashes = prefix.len() - prefix.trim_end_matches('\\').len();
    backslashes % 2 == 1
}

/// The block-quote depth of a line and its text inside the quotes.
fn unquote(line: &str) -> (usize, &str) {
    let mut depth = 0;
    let mut inner = line;
    loop {
        let spaces = inner.len() - inner.trim_start_matches(' ').len();
        let Some(rest) = (spaces <= 3)
            .then(|| inner[spaces..].strip_prefix('>'))
            .flatten()
        else {
            return (depth, inner);
        };
        depth += 1;
        inner = rest.strip_prefix(' ').unwrap_or(rest);
    }
}

/// The fence a line opens: three or more backticks or tildes, an info
/// string with no backtick after backticks.
fn opens_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let fence_char = trimmed
        .chars()
        .next()
        .filter(|character| matches!(character, '`' | '~'))?;
    let length = trimmed.len() - trimmed.trim_start_matches(fence_char).len();
    let info = &trimmed[length..];
    (length >= 3 && !(fence_char == '`' && info.contains('`'))).then_some((fence_char, length))
}

/// Whether a line closes a fence of `fence_char` at least `length` long.
fn closes_fence(line: &str, fence_char: char, length: usize) -> bool {
    let trimmed = line.trim_start();
    let run = trimmed.len() - trimmed.trim_start_matches(fence_char).len();
    run >= length && trimmed[run..].trim().is_empty()
}

/// Whether a line is an ATX heading.
fn is_heading(line: &str) -> bool {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    if spaces > 3 {
        return false;
    }
    let rest = &line[spaces..];
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    (1..=6).contains(&hashes)
        && rest[hashes..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}

/// Whether a line is a thematic break: three or more of one of `*`, `-`
/// or `_`, spaces allowed between them.
fn is_rule(line: &str) -> bool {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    let marks: Vec<char> = line[spaces..]
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    spaces <= 3
        && marks.len() >= 3
        && matches!(marks[0], '*' | '-' | '_')
        && marks.iter().all(|mark| *mark == marks[0])
}

/// The indent of a list item's marker, when the line starts one.
fn list_marker(line: &str, scan: &Scan) -> Option<usize> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    let after_space = |marker_len: usize| rest[marker_len..].starts_with([' ', '\t']);
    if rest.starts_with(['-', '*', '+']) && after_space(1) {
        return Some(indent);
    }
    let digits = rest.len()
        - rest
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    let ordered = (1..=9).contains(&digits)
        && rest[digits..].starts_with(['.', ')'])
        && after_space(digits + 1);
    if !ordered {
        return None;
    }
    let starts_at_one = &rest[..digits] == "1";
    let admitted = scan.previous != Some(Block::Paragraph)
        || scan.list_indents.contains(&indent)
        || starts_at_one;
    admitted.then_some(indent)
}

/// Whether a line ends in a hard break: two spaces, or an odd run of
/// backslashes.
fn has_hard_break(line: &str) -> bool {
    line.ends_with("  ") || is_escaped(line)
}
