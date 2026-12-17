# Lensweft

Lensweft is a Windows-first visual automation workbench for business operations. Its v1 target combines a native Rust/GPUI workflow designer, deterministic local execution and recoverable Work Queues. One workflow model powers Steps and both Flowchart orientations.

Development starts with a synthetic employee-record processor. If the target application saves a record just before the runner crashes, recovery must establish what happened before another Save can be authorized.

## Where to start

- Contributors and agents: [AGENTS.md](AGENTS.md), then the [documentation map](docs/governance/README.md).
- Current state and holds: [engineering checkpoint](docs/checkpoint.md).
- Architecture, crates and Studio modules: [architecture](docs/architecture/ARCHITECTURE.md); Action contract: [Action Factory](docs/architecture/ACTION_FACTORY.md); UI: [Studio UI](docs/architecture/STUDIO_UI.md).
- Build, test and CI: [build and test guide](docs/guides/BUILD_TEST.md). Studio specifics: [studio/README.md](studio/README.md).
- Recovering with only this repository: [recovery guide](docs/operations/RECOVERY.md).

Optional agent and build tooling: see [developer toolchain](devtools/README.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE) and [SECURITY.md](SECURITY.md); contributions: [CONTRIBUTING.md](CONTRIBUTING.md).
