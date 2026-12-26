# Package & Repository Authoring Guide

Concise end-to-end workflow for authoring, validating, packing, signing, and
verifying Depot packages (`.dpk`) and local repositories using `depot-sdk`.

## 1. Scaffold or start from the sample package

```sh
depot-sdk init my-pkg \
  --id org.example.my-pkg \
  --name "My Package" \
  --pkg-version 0.1.0 \
  --category utilities \
  --tag cli \
  --arch arm64 --arch x86_64 \
  --config-file etc/my-pkg.conf
```

Or inspect the ready-to-pack fixture in [`fixtures/sample-app/`](../fixtures/sample-app/).

## 2. Validate and pack deterministically

`depot-sdk` normalizes and validates `depot.toml` before building a
deterministic PAX TAR + Zstandard `.dpk` archive:

```sh
depot-sdk check my-pkg
depot-sdk pack my-pkg --out dist/packages/org.example.my-pkg-0.1.0.dpk
depot-sdk inspect dist/packages/org.example.my-pkg-0.1.0.dpk
```

Building the same directory twice produces the exact same SHA-256 digest.

## 3. Generate a repository index and sign TUF 1.0 metadata

Keep signing keys outside git. `depot-sdk keygen` creates an Ed25519 key file
with mode `0600` on Unix:

```sh
depot-sdk keygen --out ~/.config/depot/repo.key.json
depot-sdk index dist/packages --format json --out dist/index.json

DEPOT_SIGNING_KEY=~/.config/depot/repo.key.json \
  depot-sdk sign-repo dist/packages \
    --metadata-dir dist/metadata \
    --target-prefix packages \
    --meta-version 1 \
    --expires-days 30
```

To rotate root keys, pass `--prev-root-key <old.key.json>` with an incremented
`--meta-version`. The new `<N>.root.json` is signed by both old and new keys.

## 4. Verify the staged repository locally

```sh
depot-sdk verify-repo dist/metadata --targets-dir dist
```

Or run the reproducible local-only staging helper (never publishes publicly):

```sh
./scripts/stage-local-repo.sh fixtures/sample-app ./local-repo
```

## Notes

- `depot-sdk` is licensed under `Apache-2.0` and depends only on
  `depot-format` (`Apache-2.0`). It has zero dependency on `libdepot`.
- Ordinary packages stay simple and conventional: no build-from-source mandate,
  no Nix flakes, and no compulsory content-addressed store.
- Lifecycle hooks are deferred in schema v1 and rejected during validation.
