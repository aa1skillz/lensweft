# Companion validation and limitations · 2026-12-10

Base reviewed: 854bed0bc482aff8966f233cdad951a370b370d8. R3 source archive hash verified against checkpoint. Original test-lab and product source untouched.

Portable validation in Linux Python 3.13.5:
- PASS: python fixtures.py self-test — deterministic regenerated inputs, 100 distinct HR IDs, leading zeros/month text, Decimal source totals, mismatch detection, invalid duplicate/nonfinite JSON rejection, existing output directory refused. This tests generator/comparator only.
- PASS: python generate_stress.py --out NEW_DIRECTORY — generated 100/500/2000 nodes, 100,000 data rows and 100,000 event rows, independently counted and byte-compared against original R3 generator output. Added no-clobber guard.
- Tested SHA-256 fixtures.py: 77b60d7bb3b44c2f80848db1617d6c6be6011cc6b974c449cf4109057110f047
- Tested SHA-256 generate_stress.py: e9d85ef602fc2a5a9c41f6f869fd94d7491083f72bb2cabb08e82b1320a1a06e

NOT TESTED: PowerShell collector runtime (no Windows/PowerShell in validation environment), all interactive W11, Office, product scenario executions, actual performance baselines and G2/G3/G4 gate acceptance. Before using collector evidence, smoke-test on an owned synthetic Studio process: correct and incorrect hash, normal 5s capture, target exit, existing output path and no process mutation. No automated scheduling or CI changes. Existing engineering CI may still run on this PR; unrelated green CI is not evidence of the collector or business workflows.

These are proposed independent QA assets, not acceptance or merge approval.
