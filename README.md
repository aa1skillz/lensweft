<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/lensweft-on-dark.svg">
    <img alt="Lensweft" src="docs/brand/lensweft-on-light.svg" width="280">
  </picture>
</p>

<p align="center">
  <b>Build a workflow, run it on your own computer, and see what every step did.</b>
</p>

<p align="center">
  <a href="#what-it-does-today">What it does</a> ·
  <a href="#try-it">Try it</a> ·
  <a href="#how-it-is-built">How it is built</a> ·
  <a href="#status">Status</a> ·
  <a href="#documentation">Documentation</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/studio-dark.png">
  <img alt="Lensweft Studio after a run: the workflow as a flowchart, a check on every step that ran, and the steps and log below it" src="docs/images/studio-light.png">
</picture>

Lensweft is a desktop workbench for automation on Windows 11, written in Rust with [GPUI](https://www.gpui.rs). You put steps together on a canvas or in a list, run them, and read the result in the same window. Everything stays on your computer: no account and no cloud.

It is **in development**. There is no release yet, and the builds are for trying out.

## What it does today

- **One workflow, two views.** Flowchart and Steps show the same document. Every edit is one Undo, whichever view it came from.
- **Steps for everyday files.** Read CSV and Excel, filter, sort, group and join tables, and work with text, numbers, dates and JSON. Conditions and loops can hold other steps.
- **A run you can follow.** The step at work is marked on the canvas. When a run fails, you see which step it was and why.
- **Your files stay yours.** Confirm each file or folder the built-in steps request for a run. You can also save a result table as CSV.
- **Read-only web requests.** On Windows, Send HTTP request uses HTTPS GET. Review the server, path and saved connection for each run. Pass the response text to later steps, including Parse JSON.
- **Python runs with your permissions.** On Windows, choose a base 64-bit CPython 3.11 or later and review the Python steps before each run. Python code can read or change files, use the network and start other programs. Stop cannot undo those effects.
- **Nothing is guessed.** Lensweft checks the whole workflow before the first step. A file whose columns do not match is refused, and the message names the missing column.

## Try it

**On Windows 11 x64.** Take `lensweft-studio-dev-windows-x64` from a green run of the [nightly workflow](https://github.com/aa1skillz/lensweft/actions/workflows/nightly.yml). GitHub asks you to sign in for this download and keeps it for 14 days. Unpack it and start `lensweft-studio.exe`. The build is not signed, so Windows may warn you. The [Studio guide](studio/README.md) shows how to check the file and goes through the first steps.

**From source.** The core and Studio are two workspaces, each with its own pinned Rust version. Follow the [build and test guide](docs/guides/BUILD_TEST.md). Linux is enough for the core and for the headless Studio tests.

**First run.** Studio starts on **Home**. Choose a template, for example **Clean up an order code**, and press **Run**. The [samples](studio/samples) hold more workflows; open one with **Ctrl+O**.

## How it is built

```mermaid
flowchart LR
    subgraph STUDIO["Studio, one window"]
        direction TB
        A["Flowchart and Steps"] --> B["One typed workflow"]
        B --> C["Run and results"]
    end
    subgraph CORE["Core crates"]
        direction TB
        D["Catalog and editor<br/>actions, types, edits"]
        E["Runtime<br/>checks, limits, file consent"]
        F["Queue, journal, reconciliation<br/>recovery after a crash"]
    end
    B --- D
    C --- E
    C -. "planned" .- F
```

- **Catalog and editor** know every action, its fields and its types. Studio changes a workflow only through their commands.
- **Runtime** checks the whole workflow before the first step and runs it with fixed limits for time, size and memory. **Stop** is always within reach.
- **Queue, journal and reconciliation** are for work that must survive a crash: they record the intent first and check the outcome afterwards. They have their own tests. Workflow runs in Studio do not use them yet.

[Architecture and crate boundaries](docs/architecture/ARCHITECTURE.md) · [Design rules of Studio](docs/architecture/STUDIO_UI.md) · [Action Factory](docs/architecture/ACTION_FACTORY.md) · [Work queue](crates/lensweft-queue/README.md)

## Status

| | |
| --- | --- |
| **Works** | Editing with Undo and Redo, variables, forms for the actions that run, runs on your own files, results and CSV export |
| **Being built** | A new interface for every screen, a list of earlier runs, sorting and filtering by number and date |
| **Planned** | Schedules, work queues in Studio, actions that change other programs, a signed release |
| **Not tested** | Screen readers, input methods, display scaling and high contrast on a real Windows 11 desktop |

The [checkpoint](docs/checkpoint.md) says what `main` holds and which gates are open. The [roadmap](docs/governance/ROADMAP.md) and the [quality gates](docs/governance/QUALITY_GATES.md) say what a release needs.

## Documentation

- **Use it:** [Studio guide](studio/README.md) · [Action recipes](docs/guides/ACTION_RECIPES.md)
- **Build it:** [Build and test](docs/guides/BUILD_TEST.md) · [Studio components](docs/guides/STUDIO_COMPONENTS.md) · [All documents](docs/governance/README.md)
- **Take part:** [Contributing](CONTRIBUTING.md) · [Report a security problem](SECURITY.md)

## Licence

[Apache 2.0](LICENSE). [NOTICE](NOTICE) names the work of others that Lensweft uses, and [BRAND.md](studio/BRAND.md) says where the logo comes from.
