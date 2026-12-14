#![cfg(any(target_os = "linux", windows))]

mod support;

use lensweft_reconciliation::payroll::{preflight, Error, Reason};
use std::fmt::Write;
use support::read_fixture;

const HEADER: &str = "employee_id,name,start_month,department,amount\n";
const MAX: &str = "792281625142643375935439503.35";

#[test]
fn supplemental_b01_keeps_exact_text_and_quarantines_both_duplicates() {
    let table = read_fixture(include_bytes!("../examples/b01/hr-edge.csv"));
    let report = preflight(&table).unwrap();
    assert_eq!(report.accepted.len(), 1);
    let employee = &report.accepted[0];
    assert_eq!(employee.row, 0);
    assert_eq!(employee.employee_id, "000201");
    assert_eq!(employee.name, "Hồ sơ, \"Mẫu\"");
    assert_eq!(employee.start_month, "01/2026");
    assert_eq!(employee.department, "HR");
    assert_eq!(employee.amount_text, "1250000.50");
    assert_eq!(report.accepted_total.to_string(), "1250000.50");
    assert_eq!(
        report
            .exceptions
            .iter()
            .map(|e| (e.row, e.reason))
            .collect::<Vec<_>>(),
        [
            (1, Reason::InvalidMonth),
            (2, Reason::InvalidAmount),
            (3, Reason::DuplicateKey),
            (4, Reason::DuplicateKey),
            (5, Reason::MissingKey)
        ]
    );
}

#[test]
fn reordered_columns_keep_source_indices_not_line_numbers_and_exact_signed_totals() {
    let table = read_fixture(
        b"amount,department,start_month,name,employee_id\r\n\
        10000000000000000.01,Z,12/2025,\"A\r\nB\",000008\r\n\
        5.1,a,02/2026,=1+2,000002\r\n\
        -10000000000000000,Z,01/2026,C,000003\r\n\
        -0.10,a,01/2026,D,000004\r\n",
    );
    let report = preflight(&table).unwrap();
    assert!(report.exceptions.is_empty());
    assert_eq!(table.rows()[0].end_line(), 3);
    assert_eq!(report.accepted[0].name, "A\r\nB");
    assert_eq!(report.accepted[1].row, 1);
    assert_eq!(report.accepted[1].name, "=1+2");
    assert_eq!(report.accepted[1].amount_text, "5.1");
    assert_eq!(report.accepted[1].amount.to_string(), "5.10");
    assert_eq!(report.accepted_total.to_string(), "5.01");
    assert_eq!(report.departments.len(), 2);
    for (dept, (name, total)) in report
        .departments
        .iter()
        .zip([("Z", "0.01"), ("a", "5.00")])
    {
        assert_eq!(dept.name, name);
        assert_eq!(dept.employees, 2);
        assert_eq!(dept.total.to_string(), total);
    }
}

#[test]
fn invalid_rows_cannot_rescue_a_duplicate_or_enter_any_total() {
    let csv = format!(
        "{HEADER}\
        000001,A,01/2026,HR,500\n\
        000002, ,01/2026,HR,100\n\
        000003,A,01/2026, ,100\n\
        000001,X,00/2026,IT,NaN\n\
        ０００００４,A,01/2026,HR,1\n\
        ../123,A,01/2026,HR,1\n\
        000005,A,01/0000,HR,1\n\
        000006,A,1/2026,HR,1\n\
        000007,A,01/20+6,HR,1\n\
        000008,A,01/2026,HR,1.001\n\
        000009,A,01/2026,HR,1e6\n"
    );
    let table = read_fixture(csv.as_bytes());
    let report = preflight(&table).unwrap();
    assert!(report.accepted.is_empty());
    assert!(report.departments.is_empty());
    assert_eq!(report.accepted_total.to_string(), "0.00");
    assert_eq!(
        report
            .exceptions
            .iter()
            .map(|e| e.reason)
            .collect::<Vec<_>>(),
        [
            Reason::DuplicateKey,
            Reason::MissingName,
            Reason::MissingDepartment,
            Reason::DuplicateKey,
            Reason::InvalidKey,
            Reason::InvalidKey,
            Reason::InvalidMonth,
            Reason::InvalidMonth,
            Reason::InvalidMonth,
            Reason::InvalidAmount,
            Reason::InvalidAmount
        ]
    );
}

#[test]
fn empty_input_is_distinct_from_a_malformed_schema() {
    let table = read_fixture(HEADER.as_bytes());
    let empty = preflight(&table).unwrap();
    assert!(empty.accepted.is_empty() && empty.exceptions.is_empty());
    assert_eq!(empty.accepted_total.to_string(), "0.00");
    for header in [
        "employee_id,name,start_month,department",
        "employee_id,name,start_month,department,Amount",
        "employee_id,name,start_month,department,amount,extra",
    ] {
        let table = read_fixture(header.as_bytes());
        assert!(matches!(preflight(&table), Err(Error::InvalidSchema)));
    }
}

#[test]
fn reject_unrepresentable_department_or_grand_total_without_rounding() {
    for rows in [
        format!("000001,A,01/2026,X,{MAX}\n000002,B,01/2026,Y,0.01\n"),
        format!("000001,A,01/2026,X,{MAX}\n000002,B,01/2026,X,0.01\n000003,C,01/2026,Y,-0.01\n"),
    ] {
        let table = read_fixture(format!("{HEADER}{rows}").as_bytes());
        assert!(matches!(preflight(&table), Err(Error::Overflow)));
    }
}

#[test]
fn compact_hundred_row_snapshot_fits_existing_csv_limit() {
    // Independent compact roster, not a split or truncated HR-100 source.
    let mut data = String::from(HEADER);
    for n in 1..=100 {
        writeln!(&mut data, "{n:06},A,01/2026,HR,{n}.01").unwrap();
    }
    assert!(data.len() <= 4096);
    let table = read_fixture(data.as_bytes());
    let report = preflight(&table).unwrap();
    assert_eq!(report.accepted.len(), 100);
    assert!(report.exceptions.is_empty());
    assert_eq!(report.accepted[0].employee_id, "000001");
    assert_eq!(report.accepted[99].employee_id, "000100");
    assert_eq!(report.departments.len(), 1);
    assert_eq!(report.departments[0].employees, 100);
    // 100 * 101 / 2 dollars plus 100 cents.
    assert_eq!(report.accepted_total.to_string(), "5051.00");
    assert_eq!(report.departments[0].total, report.accepted_total);
}
