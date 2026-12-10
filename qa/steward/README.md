# Lensweft independent QA companion · P1

Documentation, synthetic fixtures and operator-side measurement only. No changes to the application, dependency graph, existing test-lab or CI. Source: original R3 archive SHA-256 7cf6a39fba449d1e3649fe24f39b2a82c8c58dc815078e8f5ee94e8a49a2a512 (verified). Preserve PRODUCT_FREEZE, quality/GATES.md, quality/PERFORMANCE.md and product/BUSINESS_FLOWS.md. R2 reliability and R3 UX precedence. This companion supplements, not replaces, the existing Windows lab and canonical fixtures.

- [Performance protocol](PERFORMANCE.md): instrument the first Studio build and future workers; sample process counters without writing to or stopping the target.
- [Windows 11 operator guide](WINDOWS11.md): real native acceptance with versioned evidence.
- [Business scenario matrix](BUSINESS.md): B01–B11 source-derived coverage and explicit supplemental variants.
- [Evidence record](EVIDENCE.md): portable tests and remaining work.

## Quick start

On an engineering machine with Python 3 (stdlib only), from the repository root:

    python qa/steward/fixtures.py self-test
    python qa/steward/fixtures.py generate scratch/business-p1
    python qa/steward/generate_stress.py --out scratch/stress-p1

Use new output directories; generation refuses existing directories. Do not commit generated large datasets or real data. The stress generator is the original R3 generator with a no-clobber directory guard. No product test is implied by generation.

On Windows, use a verified development artifact in a scratch directory; no compiler required for the PowerShell measurement or manual cases. Follow WINDOWS11.md first. Never run test workflows against real ERP, HR, accounting data or personal accounts. Raw ETW and local logs may reveal private details; sanitize and review before sharing.

Owner provides interactive lab availability; Astra owns implementation and integration; steward supplies independent evidence. PR #5/#12 and issues #1/#2/#13 remain their respective acceptance records. No new release gate or timing promise is introduced.
