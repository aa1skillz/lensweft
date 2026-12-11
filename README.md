# Lensweft

Lensweft is a Windows-first visual automation workbench for business operations. Its v1 target combines a native Rust/GPUI workflow designer, deterministic local execution and recoverable Work Queues. One workflow model powers Steps and both Flowchart orientations.

Development starts with a synthetic employee-record processor. If the target application saves a record just before the runner crashes, recovery must establish what happened before another Save can be authorized.

See [engineering checkpoint](docs/checkpoint.md) for current evidence and the next integration tests.

Optional agent and build tooling: see [developer toolchain](devtools/README.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE) and [SECURITY.md](SECURITY.md); contributions: [CONTRIBUTING.md](CONTRIBUTING.md).
