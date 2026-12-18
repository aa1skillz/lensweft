# Lensweft V2.2 r3 L-5 core producer handback

Standalone dependency-free Rust measure/place/route for the structured presentation AST. No workspace registration, document schema, UI, persistence, Runtime, pinned-node router, metrics or Smart state changes.

Frozen inputs:
- r3 source ZIP sha256 93a668207ce0e10ceb2384045e2f8d7025cb367fcee6a4c438e126bb509b887b
- JS oracle sha256 dcb0155659dc6d945aee2afaea235625f4a5b7098c3dcfdb2e772b2526522f0f
- Synthetic fixture generator sha256 abf73f510670dfc4efac3cf5c48f1a949fedbca7bd2fbca0247fe01e1d84c641

Read-only author checks: pinned rustfmt parser and standalone Python parser passed. Independently exercised the untouched JS on 36 configurations; that is not Rust parity or a native result. To run the Rust verdict, use:
python3 qa/verify.py /absolute/pinned/rustc src/lib.rs /absolute/authenticated/L0/fixtures

This performs two local unit tests and exact structure comparison against all 288 frozen L0 outputs; it does not regenerate, modify or weaken goldens. Runtime, leaf label, and validation semantics are outside this presentation-only module. Presentation projection must supply canonical stable IDs and validated inputs before any future native adoption.
