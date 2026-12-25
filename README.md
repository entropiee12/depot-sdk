# depot-sdk

Developer tooling for authoring Depot packages and repositories.

`depot-sdk` provides a library and CLI for scaffolding package directories,
validating manifests and `.dpk` archives, building deterministic `.dpk`
packages, inspecting archive contents, and generating repository index metadata.

`depot-sdk` is licensed under `Apache-2.0` and depends only on
[`depot-format`](https://github.com/entropiee12/depot-format) (`Apache-2.0`).
It has no dependency on `libdepot` (`GPL-3.0-or-later`).

## Related repositories

- [`depot`](https://github.com/entropiee12/depot) — Android application (`GPL-3.0-or-later`)
- [`libdepot`](https://github.com/entropiee12/libdepot) — Core package-management engine (`GPL-3.0-or-later`)
- [`depot-cli`](https://github.com/entropiee12/depot-cli) — Command-line frontend (`GPL-3.0-or-later`)
- [`depot-sdk`](https://github.com/entropiee12/depot-sdk) — Package and repository authoring tooling (`Apache-2.0`)
- [`depot-format`](https://github.com/entropiee12/depot-format) — Shared archive, manifest, and format library (`Apache-2.0`)
- [`depot-spec`](https://github.com/entropiee12/depot-spec) — Public specifications (`CC BY-SA 4.0`)

## Build and test

```sh
cargo build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Usage

```sh
# Scaffold a new package directory with a valid depot.toml
depot-sdk init my-pkg --version 0.1.0 --category utilities --arch arm64

# Validate a package directory or .dpk archive
depot-sdk check my-pkg
depot-sdk check my-pkg-0.1.0-arm64.dpk

# Build a deterministic .dpk archive and print its SHA-256 digest
depot-sdk pack my-pkg --out dist/my-pkg-0.1.0-arm64.dpk

# Inspect metadata and file listing from a .dpk archive
depot-sdk inspect dist/my-pkg-0.1.0-arm64.dpk

# Generate repository index metadata (JSON or TOML)
depot-sdk index dist --format json --out dist/index.json
```

## License

- Source code: [Apache License, Version 2.0](LICENSE) (`SPDX-License-Identifier: Apache-2.0`)
- Documentation: [Creative Commons Attribution-ShareAlike 4.0 International](https://creativecommons.org/licenses/by-sa/4.0/) (`CC-BY-SA-4.0`)
