# Read-only inspection candidate

The standalone fixture uses the Studio workspace, official GPUI, the existing
HeroGPUI preparation and the same theme and locale tokens. Studio has no route
to the fixture. There is no file picker, grant, run, result writer or history.

## Reproduce

From `studio/` use Python 3.12+, Git and the pinned toolchain. Stage HeroGPUI
as in [the Hero instructions](../hero/README.md), then prepare Kit before Cargo
reads the workspace. For a connected setup use `python3 -I kit/prepare.py --fetch`
followed by `cargo fetch --locked`. With a populated registry and local Kit mirror
containing the pinned commit, use the following offline checks.

```sh
python3 -I kit/prepare.py "$KIT_MIRROR"
python3 -I kit/test_prepare.py "$KIT_MIRROR"
cargo fetch --locked --offline
cargo fmt --all -- --check
cargo test --locked --offline --bin lensweft-inspection inspection::
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
cargo build --locked --offline --bin lensweft-studio --bin lensweft-inspection
cargo-about generate --locked --offline --fail about.hbs -o THIRD-PARTY.txt
cargo tree --locked --offline --target x86_64-pc-windows-msvc -e normal -i gpui
cargo run --locked --offline --bin lensweft-inspection
```

The four Apache-2.0 source packages come from
[Longbridge e4017e99](https://github.com/longbridge/gpui-kit/tree/e4017e99e9bf629be9122f70dd29906b9c702b71).
The three-file patch removes folder interpolation from literal asset paths and
enumerates the existing language variants under their original feature guards.
Recheck variant parity on any pin change. The preparation script materializes
the macro crate's Apache license link, checks the patched file tree, then
sets the component manifest's workspace path explicitly for Cargo's registry
override. It checks the separate Lucide 1.43.0 ISC and Feather MIT supplement.
A modified existing tree fails preparation. Keep any local edits separately
before moving that directory aside and preparing a fresh copy.

Only the component's `gpui-pre` feature is requested. At this revision the
feature selects official `gpui =0.3.0` and propagates to base and assets.
`gpui-pre-macros` is a proc macro. No Kit umbrella or driver is used.

## Inspection contract

Use Up/Down or click to select a row. Click a visible header or use Ctrl+1
through Ctrl+3 to sort. F5 reverses the synthetic input order. F6 switches
EN/VI, F7 switches theme and F8 switches 30/36 DIP rows. Ctrl+C writes the
selected row as TSV in display order. The first two fixture columns permit
copy, the third permits display only and the last is masked. Missing permissions
deny both operations. Only painted cells fully inside the clip qualify. Empty
selection, missing rows and revocation leave the clipboard unchanged. Text uses
bounded, quoted inspection literals with escaped controls. This is a display
copy, unsuitable for lossless export.

The sample retains at most eight rows, four columns and 64 source characters
per string. Supply unique stable IDs within one originating scope. Replacing
the sample drops prior values and resets ordering. Selection survives by ID
only. Reject invalid input by refreshing with `None`. Drop the view on scope
change. Do not derive permissions or IDs from headers, text or sorted indices.

Production wiring awaits the reviewed #103 and CSV bridge base, a trusted
coordinator, per-snapshot display and copy policy, and stable row identity.
The bridge's display mask alone cannot grant Copy. Kit initialization and key
handling are confined to the fixture. Check focus, Hero shortcuts, IME, UIA,
DPI and clipboard on an approved interactive Windows 11 build before adoption.

## Editor follow-up

1. Keep the same pin and runtime. Try only the JavaScript and Python tree-sitter
   features, with the JSON grammar. Repeat the offline, license, graph and MSVC
   checks, including C grammar builds.
2. Wrap one draft buffer. Keep Expression on Lensweft's typed model and
   diagnostics. Prove cancel, one-command Apply/Undo, EN/VI labels and Hero
   shortcut isolation without running scripts.
3. Check IME commit/cancel and Undo grouping, accessibility, large-file typing,
   size and RSS before deciding the highlighting limit.
