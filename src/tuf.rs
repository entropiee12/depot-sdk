// SPDX-License-Identifier: Apache-2.0

//! TUF 1.0-compatible repository metadata generation, signing, and root key rotation.
//!
//! Produces canonical JSON metadata files (`root.json`, `targets.json`,
//! `snapshot.json`, `timestamp.json`, plus versioned `<N>.root.json`) compatible
//! with the `tough` TUF client used by `libdepot`.

use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::RepoIndex;

/// TUF specification version emitted in metadata files.
pub const TUF_SPEC_VERSION: &str = "1.0.0";

/// Public representation of a TUF Ed25519 key object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufKey {
    pub keytype: String,
    pub scheme: String,
    pub keyval: TufKeyVal,
}

/// Public key material inside [`TufKey`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufKeyVal {
    pub public: String,
}

/// On-disk private signing key file (seed stored as hex; file mode `0600` on Unix).
///
/// Private key material is never printed to stdout/stderr or embedded in source.
#[derive(Clone, Deserialize, Serialize)]
pub struct SigningKeyFile {
    pub key_id: String,
    pub public_key_hex: String,
    seed_hex: String,
}

impl std::fmt::Debug for SigningKeyFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SigningKeyFile")
            .field("key_id", &self.key_id)
            .field("public_key_hex", &self.public_key_hex)
            .field("seed_hex", &"<redacted>")
            .finish()
    }
}

impl SigningKeyFile {
    /// Generate a fresh Ed25519 signing key using OS entropy.
    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        Self::from_signing_key(&signing_key)
    }

    /// Build a [`SigningKeyFile`] from an existing Ed25519 [`SigningKey`].
    pub fn from_signing_key(signing_key: &SigningKey) -> Self {
        let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
        let tuf_key = TufKey {
            keytype: "ed25519".to_string(),
            scheme: "ed25519".to_string(),
            keyval: TufKeyVal {
                public: public_key_hex.clone(),
            },
        };
        let key_id = compute_key_id(&tuf_key);
        let seed_hex = hex::encode(signing_key.to_bytes());
        Self {
            key_id,
            public_key_hex,
            seed_hex,
        }
    }

    /// Return the public [`TufKey`] descriptor for this signing key.
    pub fn tuf_key(&self) -> TufKey {
        TufKey {
            keytype: "ed25519".to_string(),
            scheme: "ed25519".to_string(),
            keyval: TufKeyVal {
                public: self.public_key_hex.clone(),
            },
        }
    }

    /// Return the `ed25519-dalek` [`SigningKey`].
    pub fn signing_key(&self) -> Result<SigningKey> {
        let bytes = hex::decode(&self.seed_hex).context("invalid hex in signing key seed")?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("signing key seed must be 32 bytes"))?;
        Ok(SigningKey::from_bytes(&arr))
    }

    /// Write this signing key to `path` with restrictive permissions (`0600` on Unix).
    pub fn write_to_file(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json).with_context(|| format!("failed to write {}", path.display()))?;
        #[cfg(unix)]
        {
            let mut perms = fs::metadata(path)?.permissions();
            perms.set_mode(0o600);
            fs::set_permissions(path, perms)
                .with_context(|| format!("failed to set mode 0600 on {}", path.display()))?;
        }
        Ok(())
    }

    /// Load a signing key file from disk.
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read signing key {}", path.display()))?;
        let key: Self = serde_json::from_str(&text)
            .with_context(|| format!("invalid signing key JSON in {}", path.display()))?;
        let expected_id = compute_key_id(&key.tuf_key());
        if key.key_id != expected_id {
            bail!(
                "signing key ID mismatch in {}: expected {expected_id}, found {}",
                path.display(),
                key.key_id
            );
        }
        Ok(key)
    }
}

/// TUF role descriptor mapping role name to authorized key IDs and threshold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufRoleKeys {
    pub keyids: Vec<String>,
    pub threshold: u64,
}

/// TUF metadata file reference (`length`, `hashes`, `version`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufMetaFile {
    pub hashes: BTreeMap<String, String>,
    pub length: u64,
    pub version: u64,
}

/// TUF target file entry inside `targets.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufTargetEntry {
    pub hashes: BTreeMap<String, String>,
    pub length: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom: Option<serde_json::Value>,
}

/// Generic signed TUF metadata envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTuf<T> {
    pub signatures: Vec<TufSignature>,
    pub signed: T,
}

/// A single Ed25519 signature over the canonical JSON of `signed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TufSignature {
    pub keyid: String,
    pub sig: String,
}

/// Root metadata body (`root.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootBody {
    #[serde(rename = "_type")]
    pub role_type: String,
    pub consistent_snapshot: bool,
    pub expires: String,
    pub keys: BTreeMap<String, TufKey>,
    pub roles: BTreeMap<String, TufRoleKeys>,
    pub spec_version: String,
    pub version: u64,
}

/// Targets metadata body (`targets.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetsBody {
    #[serde(rename = "_type")]
    pub role_type: String,
    pub expires: String,
    pub spec_version: String,
    pub targets: BTreeMap<String, TufTargetEntry>,
    pub version: u64,
}

/// Snapshot metadata body (`snapshot.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotBody {
    #[serde(rename = "_type")]
    pub role_type: String,
    pub expires: String,
    pub meta: BTreeMap<String, TufMetaFile>,
    pub spec_version: String,
    pub version: u64,
}

/// Timestamp metadata body (`timestamp.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimestampBody {
    #[serde(rename = "_type")]
    pub role_type: String,
    pub expires: String,
    pub meta: BTreeMap<String, TufMetaFile>,
    pub spec_version: String,
    pub version: u64,
}

/// Options for signing a Depot repository into TUF metadata files.
#[derive(Debug, Clone)]
pub struct SignRepoOptions {
    pub metadata_dir: PathBuf,
    pub version: u64,
    pub expires_at: DateTime<Utc>,
    pub consistent_snapshot: bool,
    /// Optional previous root signing key(s) for root key rotation.
    /// When non-empty, `root.json` / `<version>.root.json` is signed by both
    /// the previous root keys and the current signing key so clients trusting
    /// the prior root can verify the rotation chain.
    pub previous_root_keys: Vec<SigningKeyFile>,
    /// Optional target path prefix inside `targets.json` (e.g. `"packages"`).
    pub target_prefix: Option<String>,
    /// Optional extra target files (relative target name -> raw bytes), e.g. `index.json`.
    pub extra_targets: BTreeMap<String, Vec<u8>>,
}

impl SignRepoOptions {
    /// Create options with standard expiration (`days` from now).
    pub fn with_expiry_days(metadata_dir: impl Into<PathBuf>, version: u64, days: i64) -> Self {
        Self {
            metadata_dir: metadata_dir.into(),
            version,
            expires_at: Utc::now() + Duration::days(days),
            consistent_snapshot: false,
            previous_root_keys: Vec::new(),
            target_prefix: None,
            extra_targets: BTreeMap::new(),
        }
    }
}

/// Output summary produced by [`sign_repository`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedRepoSummary {
    pub metadata_dir: String,
    pub version: u64,
    pub expires: String,
    pub root_key_id: String,
    pub targets_count: usize,
    pub files_written: Vec<String>,
}

/// Compute the canonical JSON bytes (sorted object keys, compact separators) for a serializable value.
pub fn canonical_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let val = serde_json::to_value(value).context("failed to convert value to JSON")?;
    let sorted = sort_json_value(val);
    serde_json::to_vec(&sorted).context("failed to serialize canonical JSON")
}

fn sort_json_value(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut sorted = serde_json::Map::new();
            let mut keys: Vec<String> = map.keys().cloned().collect();
            keys.sort();
            for k in keys {
                if let Some(v) = map.get(&k) {
                    sorted.insert(k, sort_json_value(v.clone()));
                }
            }
            serde_json::Value::Object(sorted)
        }
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.into_iter().map(sort_json_value).collect())
        }
        other => other,
    }
}

/// Compute the TUF key ID (`SHA-256(canonical_json(key))`, lowercase hex).
pub fn compute_key_id(key: &TufKey) -> String {
    let bytes = canonical_json_bytes(key).unwrap_or_default();
    sha256_hex(&bytes)
}

/// Compute lowercase hex SHA-256 digest of bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn format_rfc3339_secs(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn sign_envelope<T: Serialize>(body: T, signers: &[&SigningKeyFile]) -> Result<Vec<u8>> {
    let canonical = canonical_json_bytes(&body)?;
    let mut seen = BTreeMap::new();
    for signer in signers {
        if seen.contains_key(&signer.key_id) {
            continue;
        }
        let sk = signer.signing_key()?;
        let sig = sk.sign(&canonical);
        seen.insert(
            signer.key_id.clone(),
            TufSignature {
                keyid: signer.key_id.clone(),
                sig: hex::encode(sig.to_bytes()),
            },
        );
    }
    let envelope = SignedTuf {
        signatures: seen.into_values().collect(),
        signed: body,
    };
    canonical_json_bytes(&envelope)
}

fn meta_file_entry(bytes: &[u8], version: u64) -> TufMetaFile {
    let mut hashes = BTreeMap::new();
    hashes.insert("sha256".to_string(), sha256_hex(bytes));
    TufMetaFile {
        hashes,
        length: bytes.len() as u64,
        version,
    }
}

/// Generate and sign TUF 1.0 repository metadata (`<v>.root.json`, `root.json`,
/// `targets.json`, `snapshot.json`, `timestamp.json`) for `index`.
pub fn sign_repository(
    index: &RepoIndex,
    signing_key: &SigningKeyFile,
    opts: &SignRepoOptions,
) -> Result<SignedRepoSummary> {
    if opts.version == 0 {
        bail!("TUF metadata version must be >= 1");
    }

    fs::create_dir_all(&opts.metadata_dir).with_context(|| {
        format!(
            "failed to create metadata dir {}",
            opts.metadata_dir.display()
        )
    })?;

    let expires = format_rfc3339_secs(opts.expires_at);

    // 1. Root metadata (supports key rotation by including both new key and any previous keys in signers).
    let mut keys = BTreeMap::new();
    keys.insert(signing_key.key_id.clone(), signing_key.tuf_key());
    let role_keys = TufRoleKeys {
        keyids: vec![signing_key.key_id.clone()],
        threshold: 1,
    };
    let mut roles = BTreeMap::new();
    for role in ["root", "snapshot", "targets", "timestamp"] {
        roles.insert(role.to_string(), role_keys.clone());
    }
    let root_body = RootBody {
        role_type: "root".to_string(),
        consistent_snapshot: opts.consistent_snapshot,
        expires: expires.clone(),
        keys,
        roles,
        spec_version: TUF_SPEC_VERSION.to_string(),
        version: opts.version,
    };
    let mut root_signers: Vec<&SigningKeyFile> = vec![signing_key];
    for prev in &opts.previous_root_keys {
        root_signers.push(prev);
    }
    let root_bytes = sign_envelope(root_body, &root_signers)?;

    // 2. Targets metadata
    let mut targets = BTreeMap::new();
    for pkg in &index.packages {
        let mut hashes = BTreeMap::new();
        hashes.insert("sha256".to_string(), pkg.sha256.clone());
        let custom = serde_json::json!({
            "id": pkg.id,
            "version": pkg.version,
            "category": pkg.category,
            "tags": pkg.tags,
            "icon": pkg.icon,
            "screenshots": pkg.screenshots,
            "changelog": pkg.changelog,
            "abi": pkg.abi,
            "abi_version": pkg.abi_version,
            "architectures": pkg.architectures,
        });
        let target_name = match opts.target_prefix.as_deref() {
            Some(prefix) if !prefix.is_empty() => {
                format!("{}/{}", prefix.trim_end_matches('/'), pkg.filename)
            }
            _ => pkg.filename.clone(),
        };
        targets.insert(
            target_name,
            TufTargetEntry {
                hashes,
                length: pkg.size_bytes,
                custom: Some(custom),
            },
        );
    }
    for (target_name, data) in &opts.extra_targets {
        let mut hashes = BTreeMap::new();
        hashes.insert("sha256".to_string(), sha256_hex(data));
        targets.insert(
            target_name.clone(),
            TufTargetEntry {
                hashes,
                length: data.len() as u64,
                custom: None,
            },
        );
    }
    let targets_count = targets.len();
    let targets_body = TargetsBody {
        role_type: "targets".to_string(),
        expires: expires.clone(),
        spec_version: TUF_SPEC_VERSION.to_string(),
        targets,
        version: opts.version,
    };
    let targets_bytes = sign_envelope(targets_body, &[signing_key])?;

    // 3. Snapshot metadata
    let mut snapshot_meta = BTreeMap::new();
    snapshot_meta.insert(
        "targets.json".to_string(),
        meta_file_entry(&targets_bytes, opts.version),
    );
    let snapshot_body = SnapshotBody {
        role_type: "snapshot".to_string(),
        expires: expires.clone(),
        meta: snapshot_meta,
        spec_version: TUF_SPEC_VERSION.to_string(),
        version: opts.version,
    };
    let snapshot_bytes = sign_envelope(snapshot_body, &[signing_key])?;

    // 4. Timestamp metadata
    let mut timestamp_meta = BTreeMap::new();
    timestamp_meta.insert(
        "snapshot.json".to_string(),
        meta_file_entry(&snapshot_bytes, opts.version),
    );
    let timestamp_body = TimestampBody {
        role_type: "timestamp".to_string(),
        expires: expires.clone(),
        meta: timestamp_meta,
        spec_version: TUF_SPEC_VERSION.to_string(),
        version: opts.version,
    };
    let timestamp_bytes = sign_envelope(timestamp_body, &[signing_key])?;

    // Persist metadata files
    let versioned_root_name = format!("{}.root.json", opts.version);
    let writes: Vec<(&str, &[u8])> = vec![
        (&versioned_root_name, &root_bytes),
        ("root.json", &root_bytes),
        ("targets.json", &targets_bytes),
        ("snapshot.json", &snapshot_bytes),
        ("timestamp.json", &timestamp_bytes),
    ];
    let mut files_written = Vec::with_capacity(writes.len());
    for (name, bytes) in writes {
        let out_path = opts.metadata_dir.join(name);
        fs::write(&out_path, bytes)
            .with_context(|| format!("failed to write {}", out_path.display()))?;
        files_written.push(out_path.display().to_string());
    }

    Ok(SignedRepoSummary {
        metadata_dir: opts.metadata_dir.display().to_string(),
        version: opts.version,
        expires,
        root_key_id: signing_key.key_id.clone(),
        targets_count,
        files_written,
    })
}

/// Options for verifying a local TUF 1.0 repository directory via [`verify_repository`].
#[derive(Debug, Clone)]
pub struct VerifyRepoOptions {
    /// Directory containing TUF metadata (`1.root.json`, `targets.json`, `snapshot.json`, `timestamp.json`).
    pub metadata_dir: PathBuf,
    /// Optional repository root directory containing target files (defaults to parent of `metadata_dir`).
    pub targets_dir: Option<PathBuf>,
    /// Optional explicit trusted `1.root.json` path (defaults to `<metadata_dir>/1.root.json`).
    pub trusted_root: Option<PathBuf>,
    /// When `true`, skip verifying target files on disk (metadata chain only).
    pub metadata_only: bool,
    /// Reference timestamp used for expiration checks (defaults to `Utc::now()`).
    pub now: DateTime<Utc>,
}

impl VerifyRepoOptions {
    /// Create default verification options for a metadata directory.
    pub fn new(metadata_dir: impl Into<PathBuf>) -> Self {
        Self {
            metadata_dir: metadata_dir.into(),
            targets_dir: None,
            trusted_root: None,
            metadata_only: false,
            now: Utc::now(),
        }
    }
}

/// Summary returned by [`verify_repository`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyRepoReport {
    pub valid: bool,
    pub metadata_dir: String,
    pub root_version: u64,
    pub root_chain_length: usize,
    pub timestamp_version: u64,
    pub snapshot_version: u64,
    pub targets_version: u64,
    pub targets_verified: usize,
}

fn verify_role_signatures<T: Serialize>(
    envelope: &SignedTuf<T>,
    role: &str,
    keys: &BTreeMap<String, TufKey>,
    role_keys: &TufRoleKeys,
) -> Result<()> {
    if role_keys.threshold == 0 {
        bail!("role '{role}' has invalid threshold 0");
    }
    let canonical = canonical_json_bytes(&envelope.signed)?;
    let mut valid_keyids = std::collections::BTreeSet::new();
    for sig in &envelope.signatures {
        if !role_keys.keyids.contains(&sig.keyid) {
            continue;
        }
        let Some(tuf_key) = keys.get(&sig.keyid) else {
            continue;
        };
        if tuf_key.keytype != "ed25519" || tuf_key.scheme != "ed25519" {
            continue;
        }
        let expected_id = compute_key_id(tuf_key);
        if expected_id != sig.keyid {
            continue;
        }
        let pk_bytes: [u8; 32] = hex::decode(&tuf_key.keyval.public)
            .with_context(|| format!("invalid public key hex for keyid {}", sig.keyid))?
            .try_into()
            .map_err(|_| anyhow::anyhow!("public key must be 32 bytes for keyid {}", sig.keyid))?;
        let sig_bytes: [u8; 64] = hex::decode(&sig.sig)
            .with_context(|| format!("invalid signature hex for keyid {}", sig.keyid))?
            .try_into()
            .map_err(|_| anyhow::anyhow!("signature must be 64 bytes for keyid {}", sig.keyid))?;
        let verifying_key = VerifyingKey::from_bytes(&pk_bytes)
            .with_context(|| format!("invalid Ed25519 public key for keyid {}", sig.keyid))?;
        let signature = Signature::from_bytes(&sig_bytes);
        if verifying_key.verify(&canonical, &signature).is_ok() {
            valid_keyids.insert(sig.keyid.clone());
        }
    }
    if (valid_keyids.len() as u64) < role_keys.threshold {
        bail!(
            "signature verification failed for role '{role}': {} valid signature(s), threshold {}",
            valid_keyids.len(),
            role_keys.threshold
        );
    }
    Ok(())
}

fn check_not_expired(role: &str, expires_str: &str, now: DateTime<Utc>) -> Result<()> {
    let expires = DateTime::parse_from_rfc3339(expires_str)
        .with_context(|| format!("invalid RFC-3339 expiry '{expires_str}' in role '{role}'"))?
        .with_timezone(&Utc);
    if expires <= now {
        bail!("role '{role}' metadata expired at {expires_str}");
    }
    Ok(())
}

fn verify_meta_hash_and_length(name: &str, bytes: &[u8], expected: &TufMetaFile) -> Result<()> {
    if bytes.len() as u64 != expected.length {
        bail!(
            "length mismatch for {name}: expected {} bytes, got {} bytes",
            expected.length,
            bytes.len()
        );
    }
    let Some(expected_sha) = expected.hashes.get("sha256") else {
        bail!("missing sha256 hash entry for {name}");
    };
    let actual_sha = sha256_hex(bytes);
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        bail!("sha256 mismatch for {name}: expected {expected_sha}, got {actual_sha}");
    }
    Ok(())
}

/// Verify a local TUF 1.0 repository directory:
/// 1. Loads and self-verifies the trusted root (`1.root.json` or explicit override).
/// 2. Walks sequential root rotations (`2.root.json`, `3.root.json`, ...), verifying
///    each new root with BOTH the previous root keys and the new root keys.
/// 3. Verifies `timestamp.json`, `snapshot.json`, and `targets.json` Ed25519 signatures,
///    expiration timestamps, metadata versions, lengths, and SHA-256 hashes.
/// 4. Unless `metadata_only` is set, verifies every target file's exact byte length and
///    SHA-256 digest on disk.
pub fn verify_repository(opts: &VerifyRepoOptions) -> Result<VerifyRepoReport> {
    let meta_dir = &opts.metadata_dir;
    if !meta_dir.is_dir() {
        bail!("metadata directory does not exist: {}", meta_dir.display());
    }

    // 1. Load initial trusted root.
    let initial_root_path = opts
        .trusted_root
        .clone()
        .unwrap_or_else(|| meta_dir.join("1.root.json"));
    let initial_root_bytes = fs::read(&initial_root_path).with_context(|| {
        format!(
            "failed to read trusted root {}",
            initial_root_path.display()
        )
    })?;
    let mut current_root: SignedTuf<RootBody> = serde_json::from_slice(&initial_root_bytes)
        .with_context(|| format!("invalid root JSON in {}", initial_root_path.display()))?;
    if current_root.signed.role_type != "root" {
        bail!(
            "invalid _type in {}: expected 'root'",
            initial_root_path.display()
        );
    }
    let init_role = current_root
        .signed
        .roles
        .get("root")
        .context("trusted root missing 'root' role")?;
    verify_role_signatures(&current_root, "root", &current_root.signed.keys, init_role)?;

    // 2. Follow sequential root rotation chain (<N>.root.json).
    let mut chain_length = 1usize;
    loop {
        let next_ver = current_root.signed.version + 1;
        let next_path = meta_dir.join(format!("{next_ver}.root.json"));
        if !next_path.is_file() {
            break;
        }
        let next_bytes = fs::read(&next_path)
            .with_context(|| format!("failed to read {}", next_path.display()))?;
        let next_root: SignedTuf<RootBody> = serde_json::from_slice(&next_bytes)
            .with_context(|| format!("invalid root JSON in {}", next_path.display()))?;
        if next_root.signed.role_type != "root" {
            bail!("invalid _type in {}: expected 'root'", next_path.display());
        }
        if next_root.signed.version != next_ver {
            bail!(
                "root version mismatch in {}: expected {next_ver}, got {}",
                next_path.display(),
                next_root.signed.version
            );
        }
        let prev_role = current_root
            .signed
            .roles
            .get("root")
            .context("previous root missing 'root' role")?;
        verify_role_signatures(
            &next_root,
            "root(prev)",
            &current_root.signed.keys,
            prev_role,
        )?;
        let new_role = next_root
            .signed
            .roles
            .get("root")
            .context("rotated root missing 'root' role")?;
        verify_role_signatures(&next_root, "root(new)", &next_root.signed.keys, new_role)?;
        current_root = next_root;
        chain_length += 1;
    }

    // Check final root expiration.
    check_not_expired("root", &current_root.signed.expires, opts.now)?;

    let root_keys = &current_root.signed.keys;
    let ts_role = current_root
        .signed
        .roles
        .get("timestamp")
        .context("root missing 'timestamp' role")?;
    let snap_role = current_root
        .signed
        .roles
        .get("snapshot")
        .context("root missing 'snapshot' role")?;
    let tgt_role = current_root
        .signed
        .roles
        .get("targets")
        .context("root missing 'targets' role")?;

    // 3. Verify timestamp.json
    let ts_bytes =
        fs::read(meta_dir.join("timestamp.json")).context("failed to read timestamp.json")?;
    let timestamp: SignedTuf<TimestampBody> =
        serde_json::from_slice(&ts_bytes).context("invalid JSON in timestamp.json")?;
    if timestamp.signed.role_type != "timestamp" {
        bail!("invalid _type in timestamp.json: expected 'timestamp'");
    }
    verify_role_signatures(&timestamp, "timestamp", root_keys, ts_role)?;
    check_not_expired("timestamp", &timestamp.signed.expires, opts.now)?;

    // 4. Verify snapshot.json
    let snap_meta = timestamp
        .signed
        .meta
        .get("snapshot.json")
        .context("timestamp.json missing meta entry for snapshot.json")?;
    let snap_bytes =
        fs::read(meta_dir.join("snapshot.json")).context("failed to read snapshot.json")?;
    verify_meta_hash_and_length("snapshot.json", &snap_bytes, snap_meta)?;
    let snapshot: SignedTuf<SnapshotBody> =
        serde_json::from_slice(&snap_bytes).context("invalid JSON in snapshot.json")?;
    if snapshot.signed.role_type != "snapshot" {
        bail!("invalid _type in snapshot.json: expected 'snapshot'");
    }
    if snapshot.signed.version != snap_meta.version {
        bail!(
            "snapshot.json version mismatch: timestamp expects {}, found {}",
            snap_meta.version,
            snapshot.signed.version
        );
    }
    verify_role_signatures(&snapshot, "snapshot", root_keys, snap_role)?;
    check_not_expired("snapshot", &snapshot.signed.expires, opts.now)?;

    // 5. Verify targets.json
    let tgt_meta = snapshot
        .signed
        .meta
        .get("targets.json")
        .context("snapshot.json missing meta entry for targets.json")?;
    let tgt_bytes =
        fs::read(meta_dir.join("targets.json")).context("failed to read targets.json")?;
    verify_meta_hash_and_length("targets.json", &tgt_bytes, tgt_meta)?;
    let targets: SignedTuf<TargetsBody> =
        serde_json::from_slice(&tgt_bytes).context("invalid JSON in targets.json")?;
    if targets.signed.role_type != "targets" {
        bail!("invalid _type in targets.json: expected 'targets'");
    }
    if targets.signed.version != tgt_meta.version {
        bail!(
            "targets.json version mismatch: snapshot expects {}, found {}",
            tgt_meta.version,
            targets.signed.version
        );
    }
    verify_role_signatures(&targets, "targets", root_keys, tgt_role)?;
    check_not_expired("targets", &targets.signed.expires, opts.now)?;

    // 6. Verify target files on disk (unless metadata_only).
    let mut targets_verified = 0usize;
    if !opts.metadata_only {
        let base_dir = opts
            .targets_dir
            .clone()
            .or_else(|| meta_dir.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        for (rel_path, entry) in &targets.signed.targets {
            let safe_rel = crate::archive_rel_path_check(rel_path)?;
            let target_path = base_dir.join(safe_rel);
            let data = fs::read(&target_path)
                .with_context(|| format!("failed to read target {}", target_path.display()))?;
            if data.len() as u64 != entry.length {
                bail!(
                    "target length mismatch for {rel_path}: expected {} bytes, got {} bytes",
                    entry.length,
                    data.len()
                );
            }
            let Some(expected_sha) = entry.hashes.get("sha256") else {
                bail!("missing sha256 hash for target {rel_path}");
            };
            let actual_sha = sha256_hex(&data);
            if !actual_sha.eq_ignore_ascii_case(expected_sha) {
                bail!("target sha256 mismatch for {rel_path}: expected {expected_sha}, got {actual_sha}");
            }
            targets_verified += 1;
        }
    }

    Ok(VerifyRepoReport {
        valid: true,
        metadata_dir: meta_dir.display().to_string(),
        root_version: current_root.signed.version,
        root_chain_length: chain_length,
        timestamp_version: timestamp.signed.version,
        snapshot_version: snapshot.signed.version,
        targets_version: targets.signed.version,
        targets_verified,
    })
}
