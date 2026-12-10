"""Supplementary synthetic B01/B02 inputs and strict output comparator. No product execution."""
import argparse
import csv
import json
from pathlib import Path
import tempfile

MAX_BYTES = 8 * 1024 * 1024


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def write_csv(path, header, rows, bom=False):
    with path.open("x", newline="", encoding="utf-8-sig" if bom else "utf-8") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(header)
        writer.writerows(rows)


def generate(out):
    out.mkdir(parents=True, exist_ok=False)
    hr_header = ["employee_id", "name", "start_month", "department", "amount"]
    hr = []
    for i in range(1, 101):
        cents = 100000 + i * 137
        hr.append([f"{i:06d}", f"Nh\u00e2n vi\u00ean {i:03d}", f"{(i - 1) % 12 + 1:02d}/2026",
                   ["Finance", "HR", "Operations"][(i - 1) % 3], f"{cents // 100}.{cents % 100:02d}"])
    def manifest(rows):
        return [{**dict(zip(hr_header, row)), "pdf_name": row[0] + ".pdf"} for row in rows]
    write_csv(out / "hr-100.csv", hr_header, hr, bom=True)
    write_json(out / "hr-100.expected.json", {"outputs": manifest(hr), "exceptions": []})
    edge = [
        ["000201", 'H\u1ed3 s\u01a1, "M\u1eabu"', "01/2026", "HR", "1250000.50"],
        ["000202", "Invalid month", "13/2026", "HR", "1.00"],
        ["000203", "Invalid amount", "01/2026", "HR", "NaN"],
        ["000204", "Duplicate A", "01/2026", "HR", "1.00"],
        ["000204", "Duplicate B", "01/2026", "HR", "2.00"],
        ["", "Missing key", "01/2026", "HR", "1.00"],
    ]
    write_csv(out / "hr-edge.csv", hr_header, edge, bom=True)
    write_json(out / "hr-edge.expected.json", {"outputs": manifest(edge[:1]), "exceptions": [
        {"row": 2, "reason": "invalid_month"}, {"row": 3, "reason": "invalid_amount"},
        {"row": 4, "reason": "duplicate_key"}, {"row": 5, "reason": "duplicate_key"},
        {"row": 6, "reason": "missing_key"}]})
    header = ["invoice_id", "amount"]
    invoices = [("I01", "10.00"), ("I02", "20.00"), ("I03", "30.00"), ("I04", "40.00"),
                ("I04", "41.00"), ("I05", "50.00"), ("I06", "60.00"), ("I07", "70.00")]
    payments = [("I01", "10.00"), ("I02", "19.99"), ("I03", "29.98"), ("I04", "40.00"),
                ("I05", "50.00"), ("I05", "50.00"), ("I07", "70.00"), ("I08", "80.00")]
    write_csv(out / "invoices-edge.csv", header, invoices)
    write_csv(out / "payments-edge.csv", header, payments)
    write_json(out / "reconciliation-edge.expected.json", {
        "matched": ["I01", "I02", "I07"], "exceptions": [
            {"invoice_id": "I03", "reason": "difference", "difference": "0.02"},
            {"invoice_id": "I04", "reason": "duplicate_invoice"},
            {"invoice_id": "I05", "reason": "duplicate_payment"},
            {"invoice_id": "I06", "reason": "missing_payment"},
            {"invoice_id": "I08", "reason": "orphan_payment"}],
        "invoice_total": "321.00", "payment_total": "349.97", "net_difference": "-28.97"})


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON key")
        result[key] = value
    return result


def reject_constant(value):
    raise ValueError("nonfinite JSON value")


def read_json(path):
    with path.open("rb") as file:
        data = file.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise ValueError("JSON exceeds fixture limit")
    return json.loads(data.decode("utf-8-sig"), object_pairs_hook=unique_object, parse_constant=reject_constant)


def compare(expected, actual):
    # Strict type/value comparison; lists must be in specified order.
    canonical = lambda value: json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False)
    return canonical(read_json(expected)) == canonical(read_json(actual))


def self_test():
    from decimal import Decimal
    with tempfile.TemporaryDirectory() as tmp:
        a, b = Path(tmp) / "a", Path(tmp) / "b"
        generate(a)
        generate(b)
        assert sorted(p.name for p in a.iterdir()) == sorted(p.name for p in b.iterdir())
        assert all(p.read_bytes() == (b / p.name).read_bytes() for p in a.iterdir())
        with (a / "hr-100.csv").open(encoding="utf-8-sig", newline="") as file:
            rows = list(csv.DictReader(file))
        assert len(rows) == len({r["employee_id"] for r in rows}) == 100
        assert rows[0]["employee_id"] == "000001" and rows[0]["start_month"] == "01/2026"
        assert rows[-1]["amount"] == "1137.00"
        for name, total in [("invoices-edge.csv", "321.00"), ("payments-edge.csv", "349.97")]:
            with (a / name).open(encoding="utf-8", newline="") as file:
                assert sum(Decimal(row["amount"]) for row in csv.DictReader(file)) == Decimal(total)
        expected = a / "hr-edge.expected.json"
        actual = Path(tmp) / "actual.json"
        actual.write_bytes(expected.read_bytes())
        assert compare(expected, actual)
        wrong = read_json(expected)
        wrong["outputs"][0]["employee_id"] = 201
        write_json(actual, wrong)
        assert not compare(expected, actual)
        for malformed in ['{"a":1,"a":2}', '{"a":NaN}']:
            actual.write_text(malformed, encoding="utf-8")
            try:
                compare(expected, actual)
            except ValueError:
                pass
            else:
                raise AssertionError("invalid JSON accepted")
        try:
            generate(a)
        except FileExistsError:
            pass
        else:
            raise AssertionError("existing destination accepted")
    print("PASS fixture determinism, counts, Decimal totals, strict comparison and no-clobber; product NOT TESTED")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    gen = sub.add_parser("generate")
    gen.add_argument("out", type=Path)
    check = sub.add_parser("check")
    check.add_argument("expected", type=Path)
    check.add_argument("actual", type=Path)
    sub.add_parser("self-test")
    args = parser.parse_args()
    try:
        if args.command == "generate":
            generate(args.out)
            print("Generated synthetic inputs and expected manifests; product NOT TESTED")
        elif args.command == "check":
            if not compare(args.expected, args.actual):
                print("FAIL normalized output mismatch")
                return 1
            print("PASS normalized output comparison only; native behavior not certified")
        else:
            self_test()
    except (OSError, ValueError) as error:
        print(f"FAIL {type(error).__name__}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
