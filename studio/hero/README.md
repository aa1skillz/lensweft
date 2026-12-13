# Studio action search · local review build

The Add action search field uses the [HeroGPUI 0.16.0 source](https://github.com/Porabuild/HeroGPUI/tree/190e40aa2122cc341b4e72848d3dc6a244f8c95a) through `src/ui`. The message form and property editor retain Studio's draft input. Studio owns the catalog, shortcuts, language, theme tokens and workflow history.

The generated upstream `AGENTS.md` is third-party package data. Follow Lensweft’s own repository guidance.

## Reproduce

Run commands from `studio/` with Git, Python 3.12+ and a populated Cargo cache. The existing nested toolchain pins Rust 1.100.0 here. Root commands use 1.99.1. Invoking Cargo from the root with only `--manifest-path` can select the wrong toolchain. Check `rustup show active-toolchain` in each directory. Run preparation **before Cargo** on a clean checkout and again to verify an existing tree. Pass the official [crates.io archive](https://crates.io/api/v1/crates/herogpui-components/0.16.0/download) as a local file. The script has no network step. Set `KIT_MIRROR` to the local Git mirror containing the [pinned Kit commit](../kit/README.md#reproduce). Both path overrides must be prepared before Cargo reads the workspace.

```sh
export CARGO_NET_OFFLINE=true
python3 -I hero/prepare.py "$CARGO_ARCHIVE"
python3 -IB hero/test_prepare.py "$CARGO_ARCHIVE"
python3 -I kit/prepare.py "$KIT_MIRROR"
cargo fetch --locked --offline
cargo fmt --all -- --check
cargo check --locked --offline --all-targets
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
cargo build --locked --offline
cargo-about generate --locked --offline --fail about.hbs -o THIRD-PARTY.txt
```

The candidate Windows workflow stages the pinned archive before the cache action can read Cargo metadata. Only setup needs network access for source, tools and `cargo fetch --locked`. The build, tests and notices then use offline mode. The cache is optional. A missing archive, bad digest, missing notices or mismatched prepared tree fails preparation. The hosted workflow and Windows package still need review and execution.

The path override is confined to this workspace. Cargo omits the registry checksum for a path dependency. The script checks the archive SHA-256 and the resulting Input source against the pins in `prepare.py`, verifies the supplemental notices and refuses a changed tree. Only the patch is tracked. It exposes an optional accessibility ID on the actual TextInput and a read-only composition flag so Studio can guard Enter and Escape. Remove the override when an audited upstream version supports both. For rollback, drop the dependent workflow and test changes, then revert the Hero integration including lock and notices. When keeping the palette on the original Studio, use its original picker assertion. The ignored source is then unused.

## Distribution

Retain the cargo-about 0.9.3 report with the build. Core and theme use Apache-2.0. Components declare Apache-2.0 AND ISC AND MIT. The supplement in `about.hbs` includes the upstream NOTICE for the HeroUI v3 port, the modification notice and the complete lucide-static 1.31.0 ISC and Feather MIT license with the upstream list. Preserve LICENSE, NOTICE and assets/lucide/LICENSE with any distributed source. The package contains 245 Lucide SVGs and 36 inline component SVGs. Studio registers only its own R3.1 asset source. This field uses no Hero icon.

## Bounded interactive Windows 11 x64 check

Use an approved isolated desktop, synthetic sample and the reviewed build SHA. Compare with the base on the same machine. Record DPI, build, theme and input method. Do not start an automation run.

1. Focus a canvas insertion slot. Press Ctrl+K, search for Insert and press Enter. Confirm the action picker keeps the same slot. Ctrl+K again must leave focus in the picker. Escape restores the slot. Repeat with A. In UIA Raw View under the Studio process, find exactly one Edit with AutomationId `lensweft.action-picker.search`. Compare it with GetFocusedElement using CompareElements. Check keyboard focus, bounds and Name “Search actions”. A matching wrapper fails.
2. Type log, Ctrl+A, Tab twice, Enter, Shift+Tab twice. Expect the same focused field and ID, Name “Tìm kiếm hành động”, retained text and selection. Switch back. Verify unchanged document, canvas selection, scroll and history. Escape returns to the invoker.
3. Use a Vietnamese IME that reports marked text. Verify composition, caret, commit and cancel. During composition Enter must not advance and Escape must not dismiss the picker. In a pending property edit, Ctrl+K must preserve focus, marked text and the draft. Verify Undo via the command palette restores one insertion exactly once. Check clipboard and Narrator. Confirm a view-only result cannot insert. Configure Log message, enter a synthetic value, switch views and Undo once. Confirm draft protection during a pending edit.
4. Repeat at 100%, 150% and 200% in both themes. Check 32 DIP field, focus ring, clipping, native caption, Snap and window close. Record any mismatch and keep adoption pending until native review.
