# Business Scenario Library · R3 coverage and supplemental inputs

All scenarios are synthetic and map to the original product/BUSINESS_FLOWS.md; original B01–B11 IDs and expected outcomes remain authoritative. The archive already contains canonical CSV/golden fixtures, Office workbook/DOCX templates, loopback local_site.py, and reliability/scenarios/employees-1000.csv. Use these as the primary fixtures. This companion adds explicit input/expected-output variants without renaming, replacing or dropping originals.

| R3 ID | Original outcome | Additional proof / input |
| --- | --- | --- |
| B01 | HR Excel to A4 PDF, 100 records | Generated hr-100.csv and edge variant; exact text IDs/months/decimal, Vietnamese Unicode and BOM; licensed Excel template copy, correct cells, PDF names/pages/visual layout, source hashes, locked file policy. |
| B02 | Invoice reconciliation | Generated invoices/payments edge variant with tolerance and duplicate groups; exact decimal totals, matched and exception report. |
| B03 | Consolidate reports | Canonical XLSX/CSV inputs; sorted enumeration, explicit schema, malformed/missing columns, groups/sums, source hashes and exact output rows. |
| B04 | Desktop entry | Existing #1 WinForms durable fixture and canonical 1,000 employees; verified receipts, kill after save, no blind retry, quiescence, reconciliation. Vary amounts in a separate extension, not as an undocumented change to canonical data. |
| B05 | Web report | Original loopback fixture; delayed DOM, iframe, shadow, download bytes, duplicate controls; isolated browser context, no real account. |
| B06 | Document organizer | Scratch directory with Unicode, collisions and safe reparse-point test; preview and verify hash/count; no destructive move without explicit approval. |
| B07 | API to report | Original loopback mock; two pages, 429 Retry-After, timeout, 401/503, exact ID/amount strings, redaction. No real external calls. |
| B08 | Recurring operation | Synthetic pinned published revision/profile, Studio closed, missed occurrence/restart, dedup; draft edits do not change pinned revision. |
| B09 | Word/PDF | Original DOCX placeholder and Office fixture; actual Word COM export and PDF merge/split; locked/protected negative cases and source hashes. |
| B10 | Script extension | Synthetic record normalization and declared rule; typed I/O, explicit permissions/trust, timeout and missing runtime; no sandbox claim. |
| B11 | Legacy target | Original custom-drawn fixture; unique image match at supported DPI/theme, ambiguous targets pause; verify target before click. No OCR. |

## Generate and compare B01/B02 variants

    python qa/steward/fixtures.py generate scratch/business-p1
    python qa/steward/fixtures.py check scratch/business-p1/hr-100.expected.json scratch/actual-hr.json

Generate creates 7 files. Use the actual product workflow/adapter to produce the outputs; an independent QA adapter may normalize the observed output into the documented JSON contract. Never use expected JSON as actual output. Compare actual PDF filenames/content/page count, source hashes, data fidelity and exceptions separately; manifest equality alone cannot certify COM/PDF/layout.

B01 clean: 100 distinct six-digit IDs; amount and month strings; one PDF per employee ID, stable input order, no exceptions. B01 edge: supplemental policy rejects the entire duplicate-key group before effects (no arbitrary first wins); row numbers 1-based excluding header. Reject invalid month, NaN amount and missing key. The expected output is one PDF and five exception rows. This policy applies to this variant only, not a silent change to R3's canonical first-wins golden fixture. Locked file cases and real Office rendering remain manual/native.

B02 edge: unique invoice ID, signed Decimal invoice minus payment, inclusive tolerance 0.01, duplicate groups refused before pairing. Sort matches and exceptions by invoice ID. Source totals include every input row (including duplicates and orphans), separate from accepted match totals. Expected three matches, five exception IDs and net -28.97. Do not arbitrarily pair duplicate records. Preserve decimal strings and all exception categories; no float conversion. Original canonical baseline (INV-1042/1043/1044) remains separate.

The comparator is strict JSON structural/type/value equality (object key order ignored, list order significant), max 8 MiB, duplicate JSON keys/nonfinite constants rejected. It reports match/mismatch; it does not execute Lensweft, prove PDF content, or certify business semantics. Use known input and inspect actual outputs. Keep all real customer data out of repository/evidence.

## When a scenario is ready

Record test ID, artifact, environment, fixture hash, expected/observed, source before/after hash, exact command, output/reconciliation evidence and limitations. Add a negative test for the failure boundary. B03–B11 additional cases here are specifications, not newly implemented adapters or successful end-to-end tests. Promote exact source fixtures only as required by their engineering tasks.
