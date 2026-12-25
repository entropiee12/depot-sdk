# Distribution manifest fixtures

Reference `depot.toml` manifests for the Depot ecosystem distribution model:

- `depot/depot.toml` (`org.depot.app`) — declares a versioned `org.depot.libdepot` runtime dependency (`abi = "1"`). Does **not** bundle `libdepot`.
- `depot-cli/depot.toml` (`org.depot.cli`) — declares a versioned `org.depot.libdepot` runtime dependency (`abi = "1"`). Does **not** bundle `libdepot`.
- `libdepot/depot.toml` (`org.depot.libdepot`) — independently distributed native shared library exporting `abi = "1"`.

Validate all fixtures with:

```sh
depot-sdk check fixtures/distribution/depot
depot-sdk check fixtures/distribution/depot-cli
depot-sdk check fixtures/distribution/libdepot
```
