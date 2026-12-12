"""B03 supplemental CSV oracle only. Product BLOCKED pending a reporting adapter.

The R3 consolidation seed rejects repeated invoice IDs. Its invoice/payment
pair overlaps, so it cannot serve as a successful concatenation fixture.
This synthetic variant groups distinct invoices by employee and reporting
month. These columns and the two-place amount format are fixture choices.
"""
import csv
from decimal import Decimal
from hashlib import sha256
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest

HEADER = "invoice_id,employee_id,reporting_month,start_month,amount\n"


def source_hashes(folder):
    return {p.name: sha256(p.read_bytes()).hexdigest() for p in folder.glob("*.csv")}


def oracle(folder):
    invoices = {}
    totals = {}
    errors = []
    for path in sorted(folder.glob("*.csv")):
        with path.open(encoding="utf-8-sig", newline="") as source:
            rows = csv.reader(source, strict=True)
            # A UTF-8 fixture's byte size bounds any decoded field. The parser
            # setting is shared, so restore it even on schema or syntax errors.
            previous = csv.field_size_limit()
            try:
                csv.field_size_limit(max(previous, path.stat().st_size))
                if next(rows, None) != HEADER.strip().split(","):
                    errors.append((path.name, 1, "schema"))
                    continue
                for row in rows:
                    location = (path.name, rows.line_num)
                    if len(row) != 5 or not all(row):
                        errors.append((*location, "missing or extra field"))
                        continue
                    invoice, employee, month, _, amount = row
                    if not re.fullmatch(r"[0-9]{4}-(0[1-9]|1[0-2])", month):
                        errors.append((*location, "reporting_month"))
                        continue
                    if not re.fullmatch(r"-?[0-9]{1,16}\.[0-9]{2}", amount):
                        errors.append((*location, "amount"))
                        continue
                    if invoice in invoices:
                        original, first = invoices[invoice]
                        reason = "duplicate" if original == row else "conflict"
                        errors.append((*location, reason, invoice, first))
                        continue
                    invoices[invoice] = (row, location)
                    key = (employee, month)
                    totals[key] = totals.get(key, Decimal(0)) + Decimal(amount)
            except csv.Error:
                errors.append((path.name, rows.line_num, "malformed CSV"))
            finally:
                csv.field_size_limit(previous)
    # No partial totals for a rejected batch, including the first conflicting row.
    if errors:
        return None, errors
    return [(employee, month, str(total)) for (employee, month), total in sorted(totals.items())], []


class B03CsvOracle(unittest.TestCase):
    def setUp(self):
        scratch = TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.folder = Path(scratch.name)

    def write(self, name, content):
        (self.folder / name).write_bytes(content.encode("utf-8"))

    def check_batch(self, expected, errors):
        before = source_hashes(self.folder)
        self.assertEqual(oracle(self.folder), (expected, errors))
        self.assertEqual(source_hashes(self.folder), before)

    def test_invoice_ids_across_python_csv_field_boundary(self):
        previous = csv.field_size_limit()
        self.addCleanup(csv.field_size_limit, previous)
        csv.field_size_limit(131072)
        for length in (131071, 131072, 131073):
            for unit, suffix in (("a", ""), ("Đ", ""), ("a", ',"'), ("😀", ',"')):
                with self.subTest(length=length, unit=unit, quoted=bool(suffix)):
                    # Count decoded characters, excluding CSV escaping and delimiters.
                    prefix = unit * (length - len(suffix) - 1) + suffix
                    with (self.folder / "report.csv").open("w", encoding="utf-8", newline="") as f:
                        f.write(HEADER)
                        writer = csv.writer(f)
                        for end in ("1", "2"):
                            writer.writerow([prefix + end, "0007", "2026-01", "09/2023", "1.00"])
                    self.check_batch([("0007", "2026-01", "2.00")], [])
                    self.assertEqual(csv.field_size_limit(), 131072)

        self.write("report.csv", HEADER + '"' + "Đ" * 131073 + '\nunfinished')
        self.check_batch(None, [("report.csv", 3, "malformed CSV")])
        self.assertEqual(csv.field_size_limit(), 131072)

    def test_exact_groups_across_files_and_months(self):
        self.write("z.csv", HEADER +
                   "003,0007,2026-02,09/2023,1.25\n"
                   "004,0007,2026-01,09/2023,0.02\n")
        self.write("á.csv", "\ufeff" + HEADER +
                   '"Đơn, 01",0007,2026-01,09/2023,9007199254740992.01\n'
                   "3,7,2026-02,09/2023,-1.00\n")
        self.write("ignored.txt", "invalid")
        self.check_batch([
            ("0007", "2026-01", "9007199254740992.03"),
            ("0007", "2026-02", "1.25"),
            ("7", "2026-02", "-1.00"),
        ], [])

    def test_duplicate_and_changed_invoice_report_both_locations(self):
        row = "001,0007,2026-01,09/2023,0.10\n"
        self.write("z.csv", HEADER + row + "001,0007,2026-01,09/2023,0.20\n")
        self.write("a.csv", HEADER + row)
        self.check_batch(None, [
            ("z.csv", 2, "duplicate", "001", ("a.csv", 2)),
            ("z.csv", 3, "conflict", "001", ("a.csv", 2)),
        ])

    def test_schema_and_row_errors_in_source_order(self):
        self.write("d.csv", '"unfinished')
        self.write("c.csv", HEADER + '"unfinished')
        self.write("b.csv", HEADER +
                   "001,0007,,09/2023,1.00\n"
                   "002,0007,2026-13,09/2023,1.00\n"
                   "003,0007,2026-01,09/2023,NaN\n"
                   "004,0007,2026-01,09/2023\n")
        self.write("a.csv", HEADER.replace("reporting_month,", ""))
        self.check_batch(None, [
            ("a.csv", 1, "schema"),
            ("b.csv", 2, "missing or extra field"),
            ("b.csv", 3, "reporting_month"),
            ("b.csv", 4, "amount"),
            ("b.csv", 5, "missing or extra field"),
            ("c.csv", 2, "malformed CSV"),
            ("d.csv", 1, "malformed CSV"),
        ])


if __name__ == "__main__":
    unittest.main()
