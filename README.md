# depot-sdk

Developer tooling for authoring Depot packages and repositories.

`depot-sdk` provides a library and CLI for scaffolding package directories,
normalizing and validating manifests and `.dpk` archives, building deterministic
`.dpk` packages, inspecting archives, generating repository indexes, and
signing/verifying local TUF 1.0 repository metadata.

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
cargo test --workspace --locked
```

## Usage

See the concise [authoring guide](docs/authoring.md) and the sample package in
[`fixtures/sample-app/`](fixtures/sample-app/).

```sh
depot-sdk init my-pkg --id org.example.my-pkg --category utilities --arch arm64
depot-sdk check my-pkg
depot-sdk pack my-pkg --out dist/packages/my-pkg-0.1.0.dpk
depot-sdk inspect dist/packages/my-pkg-0.1.0.dpk
depot-sdk index dist/packages --format json --out dist/index.json
depot-sdk keygen --out repo.key.json
depot-sdk sign-repo dist/packages --metadata-dir dist/metadata --target-prefix packages --key repo.key.json
depot-sdk verify-repo dist/metadata --targets-dir dist
```

## License

- Source code: [Apache License, Version 2.0](LICENSE) (`SPDX-License-Identifier: Apache-2.0`)
- Documentation: [Creative Commons Attribution-ShareAlike 4.0 International](https://creativecommons.org/licenses/by-sa/4.0/) (`CC-BY-SA-4.0`)
