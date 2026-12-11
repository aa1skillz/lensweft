# Developer-toolchain integration evidence

Integration base: `268d8bb4b8d6584df5e51d89ee40422776e4c623`. The PR records the
exact tested head. Reuses `33a081c`, `3314719` and `6196a76` without modifying their
original checkout. No product code, Cargo dependencies, CI gates or global
agent configuration changed. Environment: Linux aarch64, Rust 1.99.1.

| Command | Expected / observed |
| --- | --- |
| `bash -n devtools/bootstrap.sh devtools/common.sh devtools/kcargo devtools/mcp.sh` | PASS: syntax accepted. |
| `shellcheck -x -P devtools devtools/bootstrap.sh devtools/common.sh devtools/kcargo devtools/mcp.sh` | PASS: no findings. |
| `python3 devtools/test-bootstrap.py` | PASS: four offline tests (including four platform/tool URL subcases); check mode creates no tools root, corrupt archive and failed download stop before extraction; x86_64 release URLs retain the architecture underscore. |
| `devtools/bootstrap.sh --sync-skills` | PASS: offline copies of eight pinned skills in each agent directory. |
| `devtools/bootstrap.sh` then `devtools/bootstrap.sh --check` | PASS: reused existing pinned binaries/cache and rust-analyzer components; all pins satisfied. No downloads or rebuilds required. |
| `python3 devtools/probe-mcp.py` | PASS: stdio initialize/list/call; ra-core 0.4.0 exposes 11 tools and returns EditorSession symbols; cratesio 0.7.0 exposes 29 tools and returns public gpui metadata. |
| `devtools/kcargo test --workspace --locked` | PASS: 49 tests, zero failures, through the opt-in wrapper. |

Review fixes: archive download, digest and extraction errors now propagate even
inside command substitution; check mode does not create the tools directory;
missing toolchain drift now makes install return nonzero. Private environment
and account details were removed before publication. Full prior commits are
not incorporated into public branch history because they contained those details.

Limits: this is an installed-tools integration check, not a fresh-machine install
or performance benchmark. Existing binary bytes and skill contents are not
rehashed by `--check`. macOS, Windows bootstrap, interactive client trust and
client auto-discovery, Studio analysis and native Windows 11/Office acceptance
were NOT TESTED here. No paid agent session was started. Rust Skills license
clarification remains unresolved as recorded in THIRD_PARTY.md; this change
makes no new licensing decision. An independent review remains for the parent.

Independent integration review found that global underscore replacement generated nonexistent x86-64 release URLs. The conversion now preserves x86_64, checked against both upstream release asset lists for Linux and macOS. Four offline tests and Shellcheck PASS after the fix. Actual x86_64 fresh installation remains NOT TESTED on this aarch64 host.
