# Third-party provenance

Nothing below is vendored into this repository. Skills are fetched by commit SHA into gitignored directories; binaries are fetched or built into the per-user tools root. Pins are in `toolchain.lock`.

| Component | Source and pin | License evidence | Status |
| --- | --- | --- | --- |
| BeautifulRust skills | github.com/morganlinton/BeautifulRust, tag v1.5.0, `40db61c6fee84bd121cf288755f0e2f22a50e995` | `LICENSE` file (MIT) in the repository | Installed copies carry `UPSTREAM-LICENSE`. Redistribution would also need its copyright line and this notice kept. |
| Rust Skills (5 skills) | github.com/actionbook/rust-skills, `5c40d3ad785193231b7d0dbfb8e1eb447e5edd94` | `license: MIT` in `.claude-plugin/plugin.json` and `metadata.json`, MIT badge and License section in the README. No `LICENSE` file at that commit or in any commit that touches the path; GitHub reports no license. No upstream issue on the subject was found. | Unresolved; this setup does not grant license permission. Files are never committed or redistributed. Installed copies carry `UPSTREAM-NOTICE` with source and commit. Before redistributing, ask the upstream maintainers to add the MIT text and copyright holder, or obtain written confirmation. |
| rust-analyzer-mcp 0.4.0 | crates.io, github.com/zeenix/rust-analyzer-mcp | MIT (`LICENSE` in repository) | Built locally with `cargo install --locked`. |
| cratesio-mcp 0.7.0 | github.com/joshrotenberg/cratesio-mcp release assets, sha256 pinned | MIT OR Apache-2.0 (both files ship in the archive) | Binary only, not redistributed. |
| Kache 2.5.1 | github.com/kunobi-ninja/kache release assets, sha256 pinned | Apache-2.0 | Binary only, not redistributed. Release archives also ship `.asc` signatures, which `bootstrap.sh` does not check. |

No clarification was requested from any upstream: that would be an outward-facing action outside this assignment.
