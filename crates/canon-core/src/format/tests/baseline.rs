//! `canon.baseline`: its entries, malformed lines and repeated keys.

use crate::format::baseline::{Entry, Fault, parse, render, totals};

#[test]
fn each_line_is_a_rule_a_count_and_a_path() {
    let (entries, faults) = parse(
        "STD-12 §R1\t1\tsrc/a.rs\nSTD-12 §R13\t4\tsrc/b c.rs\nSTD-12 §R14\t4294967296\tsrc/c.rs\n",
    );

    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[1].rule, "STD-12 §R13");
    assert_eq!(entries[1].count, "4");
    assert_eq!(entries[1].path, "src/b c.rs");
    assert_eq!(entries[1].line, 2);
    assert_eq!(entries[2].count, "4294967296");
}

#[test]
fn a_rules_total_sums_its_paths_in_the_files_order() {
    let (entries, faults) = parse(
        "STD-09 §R2\t1\ta.rs\nSTD-12 §R13\t4\ta.rs\nSTD-12 §R13\t3\tb.rs\nSTD-12 §R1\t2\ta.rs\n\
         STD-12 §R2\t18446744073709551615\ta.rs\nSTD-12 §R2\t1\tb.rs\n",
    );

    assert!(faults.is_empty(), "{faults:?}");
    let found: Vec<(String, u64)> = totals(&entries)
        .into_iter()
        .map(|total| (total.rule, total.count))
        .collect();
    assert_eq!(
        found,
        [
            ("STD-09 §R2".to_owned(), 1),
            ("STD-12 §R1".to_owned(), 2),
            ("STD-12 §R2".to_owned(), u64::MAX),
            ("STD-12 §R13".to_owned(), 7),
        ]
    );
    assert!(totals(&[]).is_empty());
}

#[test]
fn a_line_that_is_not_three_fields_with_a_positive_count_is_malformed() {
    let text = [
        "",
        "STD-12 §R1 1 src/a.rs",
        "STD-12 §R1\t0\tsrc/a.rs",
        "STD-12 §R1\t01\tsrc/a.rs",
        "STD-12 §R1\t-1\tsrc/a.rs",
        "STD-12@2 §R1\t1\tsrc/a.rs",
        "STD-12 §R01\t1\tsrc/a.rs",
        "STD-1 §R1\t1\tsrc/a.rs",
        "STD-12\t1\tsrc/a.rs",
        "STD-12 §R1\t1\t",
        "STD-12 §R1\t1\tsrc/a.rs\textra",
    ]
    .join("\n");
    let (entries, faults) = parse(&text);

    assert!(entries.is_empty(), "{entries:?}");
    let lines: Vec<usize> = faults
        .iter()
        .map(|fault| match fault {
            Fault::Malformed { line, .. } => *line,
            Fault::Duplicate { .. } => 0,
        })
        .collect();
    assert_eq!(lines, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
}

#[test]
fn a_carriage_return_is_not_a_line_ending_so_a_crlf_line_is_malformed() {
    let (entries, faults) = parse("STD-12 §R1\t1\tsrc/a.rs\r\nSTD-12 §R2\t1\tsrc/b.rs\n");

    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].line, 2);
    assert_eq!(entries[0].path, "src/b.rs");
    assert!(
        matches!(faults.as_slice(), [Fault::Malformed { line: 1, .. }]),
        "{faults:?}"
    );
}

#[test]
fn a_final_line_ending_in_a_carriage_return_without_a_newline_is_malformed() {
    let (entries, faults) = parse("STD-12 §R1\t1\tsrc/a.rs\r");

    assert!(entries.is_empty(), "{entries:?}");
    assert!(
        matches!(faults.as_slice(), [Fault::Malformed { line: 1, .. }]),
        "{faults:?}"
    );
}

#[test]
fn a_repeated_rule_and_path_is_a_duplicate_that_keeps_the_first() {
    let (entries, faults) = parse("STD-12 §R1\t1\ta\nSTD-12 §R1\t2\tb\nSTD-12 §R1\t3\ta\n");

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].count, "1");
    assert_eq!(
        faults,
        [Fault::Duplicate {
            line: 3,
            first: 1,
            rule: "STD-12 §R1".to_owned(),
            path: "a".to_owned(),
        }]
    );
}

#[test]
fn a_rendered_baseline_is_sorted_by_standard_rule_number_and_path_and_reads_back() {
    let entry = |rule: &str, count: &str, path: &str| Entry {
        line: 0,
        rule: rule.to_owned(),
        count: count.to_owned(),
        path: path.to_owned(),
    };
    let text = render(&[
        entry("STD-12 §R13", "4", "src/a.rs"),
        entry("STD-12 §R2", "1", "src/b.rs"),
        entry("STD-02 §R5", "10", "src/z.rs"),
        entry("STD-12 §R2", "3", "src/a.rs"),
    ]);

    assert_eq!(
        text,
        "STD-02 §R5\t10\tsrc/z.rs\nSTD-12 §R2\t3\tsrc/a.rs\nSTD-12 §R2\t1\tsrc/b.rs\n\
         STD-12 §R13\t4\tsrc/a.rs\n"
    );
    let (entries, faults) = parse(&text);
    assert!(faults.is_empty(), "{faults:?}");
    assert_eq!(entries.len(), 4);
    assert_eq!(render(&[]), "");
}
