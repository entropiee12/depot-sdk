# AGENTS.md — depot-sdk

- Share logic with depot-cli through libdepot; never fork implementations.
- The SDK's public API is a compatibility surface: avoid breaking changes without a major version bump.
- Deterministic output is a hard requirement for package creation.
