//! A certification ledger: its rows, and the faults of a header, a row, an order and a repeat.

use crate::format::ledger::{Fault, Outcome, parse};

const EXAMPLE: &str = "# canon certified 1 STD-12\n\
crates/app/src/note/list.rs\t3b18e512dba79e4c8300dd08aeb37f8e728b8dad\t9\tclean\t2026-12-09\tclaude-fable-5-2\n\
crates/app/src/note/mod.rs\t9d1dcfdaf1a6857c5f83dc27019c7600e1ffaff8\t7\topen:R24,R25\t2026-12-02\tcodex\n";

#[test]
fn a_row_of_six_well_formed_fields_is_accepted() {
    let (rows, faults) = parse("STD-12", EXAMPLE);

    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].line, 2);
    assert_eq!(rows[0].path, "crates/app/src/note/list.rs");
    assert_eq!(rows[0].version, "9");
    assert_eq!(rows[0].outcome, Outcome::Clean);
    assert_eq!(rows[0].reader, "claude-fable-5-2");
    assert_eq!(
        rows[1].outcome,
        Outcome::Open(vec!["R24".to_owned(), "R25".to_owned()])
    );
}

#[test]
fn a_row_that_is_not_six_well_formed_fields_is_refused() {
    let blob = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";
    let rows = [
        String::new(),
        "a.rs\tclean".to_owned(),
        format!("a.rs\t{blob}\t9\tclean\t2026-12-09"),
        format!("a.rs\t{blob}\t9\tclean\t2026-12-09\tcodex\textra"),
        format!("\t{blob}\t9\tclean\t2026-12-09\tcodex"),
        format!("/a.rs\t{blob}\t9\tclean\t2026-12-09\tcodex"),
        format!("src//a.rs\t{blob}\t9\tclean\t2026-12-09\tcodex"),
        format!("src/../a.rs\t{blob}\t9\tclean\t2026-12-09\tcodex"),
        "a.rs\t3B18E512DBA79E4C8300DD08AEB37F8E728B8DAD\t9\tclean\t2026-12-09\tcodex".to_owned(),
        "a.rs\t3b18e5\t9\tclean\t2026-12-09\tcodex".to_owned(),
        format!("a.rs\t{blob}\t0\tclean\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t09\tclean\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\tdirty\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\topen:\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\topen:R24,\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\topen:24\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\topen:R0\t2026-12-09\tcodex"),
        format!("a.rs\t{blob}\t9\tclean\t2026-12-9\tcodex"),
        format!("a.rs\t{blob}\t9\tclean\t2026-12-09\t"),
        format!("a.rs\t{blob}\t9\tclean\t2026-12-09\tcodex\r"),
    ];
    let text = format!("# canon certified 1 STD-12\n{}\n", rows.join("\n"));
    let (found, faults) = parse("STD-12", &text);

    assert!(found.is_empty(), "{found:?}");
    let lines: Vec<usize> = faults
        .iter()
        .filter_map(|fault| match fault {
            Fault::Malformed { line, .. } => Some(*line),
            Fault::Header { .. } | Fault::Unordered { .. } | Fault::Duplicate { .. } => None,
        })
        .collect();
    assert_eq!(lines, (2..2 + rows.len()).collect::<Vec<_>>());
}

#[test]
fn a_first_line_that_is_not_the_format_line_for_the_standard_is_a_header_fault() {
    let rows = EXAMPLE.split_once('\n').unwrap().1;
    for first in [
        "",
        "# canon certified 1 STD-13",
        "# canon certified 2 STD-12",
        "STD-12",
    ] {
        let (found, faults) = parse("STD-12", &format!("{first}\n{rows}"));

        assert_eq!(found.len(), 2, "{first:?}");
        assert!(
            matches!(faults.as_slice(), [Fault::Header { .. }]),
            "{first:?}: {faults:?}"
        );
    }
    let (_, faults) = parse("STD-12", "");
    assert!(
        matches!(faults.as_slice(), [Fault::Header { .. }]),
        "{faults:?}"
    );
}

#[test]
fn rows_out_of_path_order_and_a_repeated_path_are_faults_that_name_the_line() {
    let (first, second) =
        EXAMPLE
            .lines()
            .skip(1)
            .fold((String::new(), String::new()), |pair, row| {
                if pair.0.is_empty() {
                    (row.to_owned(), pair.1)
                } else {
                    (pair.0, row.to_owned())
                }
            });
    let swapped = format!("# canon certified 1 STD-12\n{second}\n{first}\n");
    let (rows, faults) = parse("STD-12", &swapped);

    assert_eq!(rows.len(), 2);
    assert!(
        matches!(faults.as_slice(), [Fault::Unordered { line: 3, .. }]),
        "{faults:?}"
    );

    let repeated = format!("# canon certified 1 STD-12\n{first}\n{second}\n{first}\n");
    let (rows, faults) = parse("STD-12", &repeated);

    assert_eq!(rows.len(), 2);
    assert_eq!(
        faults,
        [Fault::Duplicate {
            line: 4,
            first: 2,
            path: "crates/app/src/note/list.rs".to_owned(),
        }]
    );
}
