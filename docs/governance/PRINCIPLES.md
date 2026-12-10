# Engineering principles

1. Correctness over speed; local-first, explicit user authority. No AI/OCR in v1. No unnecessary runtimes at Studio startup.
2. One typed workflow model and validated command path; view orientation is presentation; preview is not mutation; one committed semantic drag = one undo. Revision and stable IDs preserved. Draft vs published version separate; historical runs immutable.
3. Intent before external effect; fenced ownership; independent verification; unknown effects require reconciliation, not blind retry. Restore quarantine; no generic exactly-once guarantee. Stop independent of Studio and blocking workers; no promise to undo sent input.
4. Bound deadlines, resources and output; verify target readiness/identity/focus; fail closed; no security bypass or secret disclosure. Protect user-owned processes/data.
5. R3 governs UX; seven destinations, grouped action library, Canvas Layout menu, contextual docks, consistent commands, native accessible keyboard/IME/DPI. No outdated R2 toolbar or visual clutter as final baseline. Reuse reviewed tokens and icons.
6. Measure performance on reference hosts, not just CI. Prefer minimal dependencies backed by evidence. Explicit ADR for material decisions. Avoid hidden stubs and speculative rewrites.
7. Durable repository records over chat history. One owner per task, isolated branches, exact revision evidence, no merge on stale checks. Public synthetic/redacted evidence only.
