<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/traverse-horizontal-colour-on-dark.svg">
    <img alt="Lensweft" src="docs/brand/traverse-horizontal-colour-on-light.svg" width="240">
  </picture>
</p>

# Automation, engineered for reliability.

Design visually. Execute deterministically. Recover with confidence.

`Rust` · `GPUI` · `Windows` · `Apache 2.0`

[Get started](#get-started) · [Architecture](#architecture) · [Project status](#project-status) · [Documentation](#documentation)

Lensweft is a local-first visual automation workbench for Windows, currently in development. It brings typed workflow authoring, deterministic execution design and recoverable Work Queues into one project.

## Design, execution and recovery

- **Native Rust/GPUI Studio.** Edit one typed workflow in Steps or either Flowchart orientation, with local drafts and Undo for supported edits.
- **Action Factory.** Versioned metadata drives supported authoring forms, with typed inputs and outputs and explicit field bindings.
- **Deterministic execution design.** Run contracts bind work to a pinned revision and explicit inputs. The core includes bounded primitives and scoped adapters.
- **Recoverable Work Queues.** Durable intent, leases and independent receipt verification support reconciliation when an external effect is uncertain.

## Architecture

Studio and the typed editor share the authoring model. The dashed connection marks the planned handoff from a Studio draft to general execution.

```mermaid
flowchart TB
    subgraph AUTHOR["Authoring"]
        direction LR
        A["Action Factory"] --> B["Native Studio"]
        B --> C["Typed workflow draft"]
    end

    subgraph CORE["Execution and recovery"]
        direction LR
        D["Runtime<br/>Pinned revision and grants"] --> E["Work Queue + Journal<br/>Leases, fences and durable intent"]
        E --> F["Reconciliation<br/>Verify receipt or quarantine"]
    end

    AUTHOR -. Planned handoff .-> CORE
```

[Architecture and crate boundaries](docs/architecture/ARCHITECTURE.md) · [Action Factory contract](docs/architecture/ACTION_FACTORY.md) · [Queue implementation](crates/lensweft-queue/README.md)

## Get started

- **Try Studio.** See the [Studio guide](studio/README.md) for the unsigned Windows x64 development artifact and the [Text repair sample](studio/samples/repair-text.lwflow).
- **Build from source.** Follow the [build and test guide](docs/guides/BUILD_TEST.md) for the pinned Core and Studio workspaces.

## Project status

| Stage | Scope |
| --- | --- |
| **Implemented** | Native Studio authoring, typed workflow model and supported Action Factory forms. Core crates implement queue, journal and reconciliation mechanisms. |
| **Experimental** | Bounded draft simulation, scoped Runtime adapters and synthetic recovery proofs. |
| **In progress** | Studio V2.2 R3 and broader authoring coverage. General production execution and release qualification are planned. |

Development artifacts are for evaluation. The [roadmap](docs/governance/ROADMAP.md), [quality gates](docs/governance/QUALITY_GATES.md) and [engineering checkpoint](docs/checkpoint.md) track implementation scope, evidence and open holds.

## Documentation

- [Documentation map](docs/governance/README.md) · [Studio UI](docs/architecture/STUDIO_UI.md) · [Runtime](crates/lensweft-runtime/README.md) · [Recovery](docs/operations/RECOVERY.md)
- [Contributing](CONTRIBUTING.md) · [Security reporting](SECURITY.md)

Lensweft source code is licensed under [Apache 2.0](LICENSE). See [NOTICE](NOTICE) for attribution.
