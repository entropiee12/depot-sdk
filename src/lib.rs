//! depot-sdk: package and repository authoring tooling.
//!
//! Nothing here is implemented yet. The SDK will share its engine with
//! `depot-cli` via `depot-core`; this crate exists so the public API surface
//! can be designed deliberately rather than extracted later.

/// Crate version, as compiled.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
