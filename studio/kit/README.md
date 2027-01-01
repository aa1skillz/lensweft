# Inspection and authoring candidates

Studio and the standalone fixtures use the Studio workspace, official GPUI
and the same theme and locale tokens. Studio never launches
either fixture. The opt-in [invoice demo](../README.md#try-the-invoice-demo) uses both components on embedded data and draft Log text. The [Linux CSV test harness](../README.md#csv-test-step-proof-on-linux) uses inspection for a separately authorized read.

## Reproduce

From `studio/` use Python 3.12+, Git and the pinned toolchain.
Prepare Kit before Cargo reads the workspace. For a connected setup use `python3 -I kit/prepare.py --fetch`
followed by `cargo fetch --locked`. With a populated registry and local Kit mirror
containing the pinned commit, use the following offline checks.

```sh
python3 -I kit/prepare.py "$KIT_MIRROR"
python3 -I kit/test_prepare.py "$KIT_MIRROR"
cargo fetch --locked --offline
cargo fmt --all -- --check
cargo test --locked --offline --bin lensweft-inspection inspection::
cargo test --locked --offline --bin lensweft-authoring code_editor::
cargo test --locked --offline
cargo clippy --locked --offline --all-targets -- -D warnings
cargo build --locked --offline
cargo-about generate --locked --offline --fail about.hbs -o THIRD-PARTY.txt
cargo tree --locked --offline --target x86_64-pc-windows-msvc -e normal -i gpui
cargo run --locked --offline --bin lensweft-inspection
cargo run --locked --offline --bin lensweft-authoring
```

The four Apache-2.0 source packages come from
[Longbridge v1.2.0](https://github.com/longbridge/gpui-kit/tree/418ca9386eed10fc33e1d2bf778fb987180366b5).
The license patch removes `enum-iterator` (0BSD, outside the Studio license allowlist)
and enumerates the existing language variants under their original feature
guards. The staging test checks variant parity. The menu accessibility patch lets
Studio expose single-choice options as radio menu items. The preparation script
materializes the macro crate's Apache license link, checks the patched file tree, then
sets the component manifest's workspace path explicitly for Cargo's registry
override. It checks the separate Lucide 1.43.0 ISC and Feather MIT supplement.
A modified existing tree fails preparation. Keep any local edits separately
before moving that directory aside and preparing a fresh copy.

The component requests `gpui-pre`, `tree-sitter-javascript` and
`tree-sitter-python`. The latter two select the tree-sitter backend with its
built-in JSON grammar. The first selects official `gpui =0.3.0` and propagates to base and assets.
`gpui-pre-macros` is a proc macro. Kit's optional `bundled` icon data is off.
Studio supplies its own assets.

## Studio controls

KIT-2 uses Kit's single-line input, popup menu and scrollbar on the normal
Studio path. Studio owns localized labels, typed commands, history and return
focus. Its search handlers read `InputState::is_composing()` before using a
query or dismissing an active editor. Stock menu navigation and typeahead
operate on the localized choice labels.

For native validation, use a reviewed Windows 11 x64 build and synthetic data.
Record the tested SHA, theme, input method and DPI. At 100%, 150% and 200%,
check the same controls in both themes, including keyboard-only focus rings,
scrollbars, and unclipped text. In UIA Raw View compare the focused Edit to
`lensweft.action-picker.search` and `lensweft.debugger.draft-search` at their
respective screens. Repeat in English and Vietnamese. With an IME reporting
marked text, Enter and Escape must leave the editor and the pending workflow
operation intact. After composing, verify the intended command and one Undo
through the Studio UI. Check typeahead, arrows, Home/End, Enter, Escape and
return focus in the family menus and table choosers.

## Inspection contract

Use Up/Down or click to select a row. Click a visible header or use Ctrl+1
through Ctrl+3 to sort. In the inspection table, Ctrl+0 restores the supplied
row order and keeps the selected row by stable ID. F5 reverses the synthetic input order. F6 switches
EN/VI, F7 switches theme and F8 switches 30/36 DIP rows. Ctrl+C writes the
selected row as TSV in display order. The first two fixture columns permit
copy, the third permits display only and the last is masked. Missing permissions
deny both operations. Only painted cells fully inside the clip qualify. Empty
selection, missing rows and revocation leave the clipboard unchanged. Text uses
bounded, quoted inspection literals with escaped controls. This is a display
copy, unsuitable for lossless export.

In Studio, **Ctrl+K** searches commands in English or Vietnamese. An exact
command label, ID, or displayed shortcut ranks ahead of broader matches.
Search for **Appearance** or **Giao diện** to open the existing settings.

The sample retains at most eight rows, four columns and 64 source characters
per string. Supply unique stable IDs within one originating scope. Replacing
the sample drops prior values and resets ordering. Selection survives by ID
only. Reject invalid input by refreshing with `None`. Drop the view on scope
change. Do not derive permissions or IDs from headers, text or sorted indices.

The Linux test harness initializes Kit and supplies only Hidden or Display from the
independent test-step display decision. Source record end lines distinguish
duplicates within a snapshot. Each request owns a new view. The standalone
fixture's Copy policy is unavailable to CSV results. Check focus, Studio
shortcuts, IME, UIA, DPI and clipboard on an approved interactive Windows
11 build before production adoption.

## Authoring contract

Open JavaScript, Python, JSON or Expression with Ctrl+1 through Ctrl+4 or a
click. Opening creates one field. Apply with Ctrl+Enter or cancel with Escape.
Enter inserts a newline in code. Undo stays local while editing. F6 through
F8 change the same presentation options as the inspection fixture. They keep
the buffer and selection. Finish IME composition before applying or closing.
The Kit search panel and context menu are disabled because their strings
cannot follow Studio's per-window EN/VI setting.

Apply returns source to the synthetic form. JSON syntax is checked with
serde_json and original text is retained. Expression accepts a nonblank line
without tabs. No script or expression is evaluated. A source draft cannot
stand in for a ScriptRef, typed JSON binding or resolved expression. Those
domain inputs are unavailable at this base. Keep the form separate until
their contracts exist. The owner must recheck document, revision, selection
and field type before issuing a single supported command. The history test
uses a Text message containing JSON only.

Candidate limits are UTF-8 byte counts. Open and Apply reject code above
1 MiB or 20,000 lines and Expression above 4 KiB. Paste consumes one synchronous
clipboard snapshot. Missing or empty text, read-only state and active
composition leave the buffer alone. Each cursor gets the same literal text,
including line breaks in code. All replacements share one Undo step. Code edits
can temporarily exceed the limit so they remain undoable. Highlighting
switches off above 128 KiB and back on after shrinking the source. Review
these thresholds on Windows before production use.

Verify the C grammars on MSVC. Interactive Windows 11 checks still include
Telex/VNI commit, cancellation and Undo grouping, keyboard focus, Studio
shortcuts, accessibility, DPI, long lines, typing latency and memory.
