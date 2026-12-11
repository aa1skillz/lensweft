# Contributing to Lensweft

Thanks for your interest. Lensweft is pre-release and scope is set by the
owner, so please open an issue to discuss a change before sending a large pull
request.

## Before you start

- Read [AGENTS.md](AGENTS.md) for engineering rules and
  [docs/checkpoint.md](docs/checkpoint.md) for current status and next proofs.
- Reliability invariants (durable intent, fencing, independent verification,
  unknown-effect reconciliation, bounded waits, independent stop) must not be
  traded for speed or green CI.

## Pull requests

- One focused change per PR, from a topic branch. Never force-push to bypass
  conflicts.
- Run the targeted checks for what you changed, then the CI checks. Report the
  exact commit, command and observed result; PASS, FAIL, BLOCKED and
  NOT TESTED are distinct.
- Use synthetic or redacted evidence only. No credentials, real business
  records, private conversations, account identifiers or quota figures.
- Do not modify files under `docs/audits/evidence/`: they are hash-pinned.

## Security

Report vulnerabilities privately. See [SECURITY.md](SECURITY.md).

## Contact

General questions that do not fit an issue: <admin@lensweft.com>.

## License

By contributing you agree that your contribution is licensed under the
[Apache License 2.0](LICENSE), as provided in section 5 of that license.
