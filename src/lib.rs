// SPDX-License-Identifier: Apache-2.0

//! `depot-sdk`: package and repository authoring tooling for the Depot ecosystem.
//!
//! This crate depends only on [`depot_format`] (`Apache-2.0`) and never on
//! `libdepot` (`GPL-3.0-or-later`).

pub mod tuf;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use depot_format::archive::{
    build_from_dir, validate_dpk_file, EntryKind, Limits, DEFAULT_ZSTD_LEVEL, DPK_EXTENSION,
    MANIFEST_FILE_NAME,
};
use depot_format::digest::sha256_file;
use depot_format::manifest::{
    Architecture, Compatibility, ConfigFile, Dependency, Manifest, Package, SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};

/// Crate version, as compiled.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Validate a relative path using `depot-format` rules (blocks traversal and absolute paths).
pub(crate) fn archive_rel_path_check(raw: &str) -> Result<String> {
    depot_format::archive::validate_and_normalize_path(raw)
        .map_err(|e| anyhow::anyhow!("invalid target path '{raw}': {e}"))
}

/// Options for scaffolding a new package directory via [`init_package`].
#[derive(Debug, Clone)]
pub struct InitOptions {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub license: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub architectures: Vec<Architecture>,
    pub android_min: Option<u32>,
    pub abi: Option<String>,
    pub optional_deps: Vec<String>,
    pub config_files: Vec<String>,
}

impl Default for InitOptions {
    fn default() -> Self {
        Self {
            id: "org.example.package".to_string(),
            name: "Example Package".to_string(),
            version: "0.1.0".to_string(),
            description: "Example Depot package.".to_string(),
            license: Some("Apache-2.0".to_string()),
            category: Some("utilities".to_string()),
            tags: vec!["example".to_string()],
            architectures: vec![Architecture::Arm64, Architecture::X86_64],
            android_min: Some(34),
            abi: None,
            optional_deps: Vec::new(),
            config_files: Vec::new(),
        }
    }
}

/// Output format for generated repository index metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexFormat {
    Json,
    Toml,
}

/// Options for generating a repository package index.
#[derive(Debug, Clone, Default)]
pub struct IndexOptions {
    pub repo_name: Option<String>,
    pub base_url: Option<String>,
}

/// Result of validating a package directory or `.dpk` archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckReport {
    pub path: String,
    pub kind: String,
    pub valid: bool,
    pub package_id: String,
    pub version: String,
    pub category: Option<String>,
    pub tags: Vec<String>,
    pub architectures: Vec<Architecture>,
    pub entry_count: Option<usize>,
    pub total_uncompressed_bytes: Option<u64>,
}

/// Result of building a deterministic `.dpk` archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackReport {
    pub output_path: String,
    pub package_id: String,
    pub version: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub entry_count: usize,
    pub total_uncompressed_bytes: u64,
}

/// Entry metadata included in [`InspectReport`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectEntry {
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub mode: String,
}

/// Result of inspecting a `.dpk` archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectReport {
    pub path: String,
    pub sha256: String,
    pub archive_size_bytes: u64,
    pub total_uncompressed_bytes: u64,
    pub manifest: Manifest,
    pub entries: Vec<InspectEntry>,
}

/// Repository index entry for a single `.dpk` package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexPackageEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub sha256: String,
    pub size_bytes: u64,
    pub total_uncompressed_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changelog: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub architectures: Vec<Architecture>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub android_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abi_version: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<Dependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub config_files: Vec<ConfigFile>,
}

/// Generated repository package index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoIndex {
    pub schema: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_name: Option<String>,
    pub packages: Vec<IndexPackageEntry>,
}

impl RepoIndex {
    /// Serialize the index as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("failed to serialize repo index as JSON")
    }

    /// Serialize the index as TOML.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).context("failed to serialize repo index as TOML")
    }
}

/// Scaffold a package directory containing a validated `depot.toml`.
pub fn init_package(dir: &Path, opts: &InitOptions) -> Result<PathBuf> {
    let manifest_path = dir.join(MANIFEST_FILE_NAME);
    if manifest_path.exists() {
        bail!("{} already exists", manifest_path.display());
    }

    let dependencies = opts
        .optional_deps
        .iter()
        .map(|dep_id| Dependency {
            id: dep_id.clone(),
            version: Some("^0.1.0".to_string()),
            optional: true,
            abi: None,
            reason: Some("Optional dependency".to_string()),
        })
        .collect();

    let config_files = opts
        .config_files
        .iter()
        .map(|path| ConfigFile {
            path: path.clone(),
            preserve: true,
            description: Some("Package configuration file".to_string()),
        })
        .collect();

    let mut manifest = Manifest {
        schema: SCHEMA_VERSION,
        package: Package {
            id: opts.id.clone(),
            name: opts.name.clone(),
            version: opts.version.clone(),
            description: opts.description.clone(),
            license: opts.license.clone(),
            category: opts.category.clone(),
            tags: opts.tags.clone(),
            homepage: None,
            icon: None,
            screenshots: Vec::new(),
            changelog: None,
            authors: Vec::new(),
            abi: opts.abi.clone(),
        },
        compatibility: Compatibility {
            android_min: opts.android_min,
            architectures: opts.architectures.clone(),
            root_required: false,
            abi_version: None,
        },
        dependencies,
        provides: Vec::new(),
        conflicts: Vec::new(),
        replaces: Vec::new(),
        config_files,
        hooks: None,
    };

    manifest.normalize();
    manifest
        .validate()
        .context("generated manifest failed validation")?;

    fs::create_dir_all(dir)
        .with_context(|| format!("failed to create directory {}", dir.display()))?;

    let toml_text = manifest
        .to_toml_string()
        .context("failed to render depot.toml")?;
    fs::write(&manifest_path, toml_text)
        .with_context(|| format!("failed to write {}", manifest_path.display()))?;

    // Create placeholder files for declared config_files so the package can be packed immediately.
    for cfg in &manifest.config_files {
        let cfg_path = dir.join(&cfg.path);
        if !cfg_path.exists() {
            if let Some(parent) = cfg_path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
            fs::write(&cfg_path, "# Default configuration\n")
                .with_context(|| format!("failed to write {}", cfg_path.display()))?;
        }
    }

    Ok(manifest_path)
}

/// Validate a package directory (containing `depot.toml`) or a `.dpk` archive.
pub fn check_path(path: &Path) -> Result<CheckReport> {
    if !path.exists() {
        bail!("path does not exist: {}", path.display());
    }

    if path.is_dir() {
        let manifest_path = path.join(MANIFEST_FILE_NAME);
        if !manifest_path.is_file() {
            bail!(
                "directory {} does not contain {MANIFEST_FILE_NAME}",
                path.display()
            );
        }
        let text = fs::read_to_string(&manifest_path)
            .with_context(|| format!("failed to read {}", manifest_path.display()))?;
        let mut manifest = Manifest::parse(&text)
            .with_context(|| format!("invalid manifest {}", manifest_path.display()))?;
        manifest.normalize();
        manifest.validate().with_context(|| {
            format!(
                "normalized manifest failed validation: {}",
                manifest_path.display()
            )
        })?;

        return Ok(CheckReport {
            path: path.display().to_string(),
            kind: "directory".to_string(),
            valid: true,
            package_id: manifest.package.id,
            version: manifest.package.version,
            category: manifest.package.category,
            tags: manifest.package.tags,
            architectures: manifest.compatibility.architectures,
            entry_count: None,
            total_uncompressed_bytes: None,
        });
    }

    let inspection = validate_dpk_file(path, Limits::default())
        .with_context(|| format!("invalid .dpk archive {}", path.display()))?;

    Ok(CheckReport {
        path: path.display().to_string(),
        kind: "dpk".to_string(),
        valid: true,
        package_id: inspection.manifest.package.id,
        version: inspection.manifest.package.version,
        category: inspection.manifest.package.category,
        tags: inspection.manifest.package.tags,
        architectures: inspection.manifest.compatibility.architectures,
        entry_count: Some(inspection.entries.len()),
        total_uncompressed_bytes: Some(inspection.total_uncompressed_bytes),
    })
}

/// Build a deterministic, validated `.dpk` archive from a package directory.
pub fn pack_package(src_dir: &Path, out_path: &Path, compression_level: i32) -> Result<PackReport> {
    if !src_dir.is_dir() {
        bail!("source path is not a directory: {}", src_dir.display());
    }

    // Validate the manifest before archiving.
    let manifest_path = src_dir.join(MANIFEST_FILE_NAME);
    if !manifest_path.is_file() {
        bail!(
            "directory {} does not contain {MANIFEST_FILE_NAME}",
            src_dir.display()
        );
    }
    let manifest_text = fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;
    let mut manifest = Manifest::parse(&manifest_text)
        .with_context(|| format!("invalid manifest {}", manifest_path.display()))?;
    manifest.normalize();
    manifest.validate().with_context(|| {
        format!(
            "normalized manifest failed validation: {}",
            manifest_path.display()
        )
    })?;

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create output dir {}", parent.display()))?;
        }
    }

    let sha256 = build_from_dir(src_dir, out_path, compression_level).with_context(|| {
        format!(
            "failed to pack {} into {}",
            src_dir.display(),
            out_path.display()
        )
    })?;

    // Re-validate the produced archive so callers only get verified artifacts.
    let inspection = validate_dpk_file(out_path, Limits::default())
        .with_context(|| format!("produced archive failed validation: {}", out_path.display()))?;
    let size_bytes = fs::metadata(out_path)
        .with_context(|| format!("failed to stat {}", out_path.display()))?
        .len();

    Ok(PackReport {
        output_path: out_path.display().to_string(),
        package_id: inspection.manifest.package.id,
        version: inspection.manifest.package.version,
        sha256,
        size_bytes,
        entry_count: inspection.entries.len(),
        total_uncompressed_bytes: inspection.total_uncompressed_bytes,
    })
}

/// Build a deterministic `.dpk` using [`DEFAULT_ZSTD_LEVEL`].
pub fn pack_package_default(src_dir: &Path, out_path: &Path) -> Result<PackReport> {
    pack_package(src_dir, out_path, DEFAULT_ZSTD_LEVEL)
}

/// Inspect a `.dpk` archive and return its validated manifest, digest, and file listing.
pub fn inspect_package(dpk_path: &Path) -> Result<InspectReport> {
    let inspection = validate_dpk_file(dpk_path, Limits::default())
        .with_context(|| format!("failed to inspect {}", dpk_path.display()))?;
    let sha256 =
        sha256_file(dpk_path).with_context(|| format!("failed to hash {}", dpk_path.display()))?;
    let archive_size_bytes = fs::metadata(dpk_path)
        .with_context(|| format!("failed to stat {}", dpk_path.display()))?
        .len();

    let entries = inspection
        .entries
        .into_iter()
        .map(|e| InspectEntry {
            path: e.path,
            kind: match e.kind {
                EntryKind::File => "file".to_string(),
                EntryKind::Directory => "dir".to_string(),
            },
            size: e.size,
            mode: format!("{:04o}", e.mode),
        })
        .collect();

    Ok(InspectReport {
        path: dpk_path.display().to_string(),
        sha256,
        archive_size_bytes,
        total_uncompressed_bytes: inspection.total_uncompressed_bytes,
        manifest: inspection.manifest,
        entries,
    })
}

/// Generate deterministic repository index metadata for all `.dpk` files in `dir`.
pub fn generate_repo_index(dir: &Path, opts: &IndexOptions) -> Result<RepoIndex> {
    if !dir.is_dir() {
        bail!("index source is not a directory: {}", dir.display());
    }

    let mut dpk_files = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("failed to read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some(DPK_EXTENSION) {
            dpk_files.push(path);
        }
    }
    dpk_files.sort();

    let mut packages = Vec::with_capacity(dpk_files.len());
    for path in dpk_files {
        let inspection = validate_dpk_file(&path, Limits::default())
            .with_context(|| format!("failed to validate {}", path.display()))?;
        let sha256 =
            sha256_file(&path).with_context(|| format!("failed to hash {}", path.display()))?;
        let size_bytes = fs::metadata(&path)
            .with_context(|| format!("failed to stat {}", path.display()))?
            .len();
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("non-UTF-8 package filename")?
            .to_string();
        let url = opts
            .base_url
            .as_deref()
            .map(|base| format!("{}/{}", base.trim_end_matches('/'), filename));

        let m = inspection.manifest;
        packages.push(IndexPackageEntry {
            id: m.package.id,
            name: m.package.name,
            version: m.package.version,
            description: m.package.description,
            filename,
            url,
            sha256,
            size_bytes,
            total_uncompressed_bytes: inspection.total_uncompressed_bytes,
            license: m.package.license,
            category: m.package.category,
            tags: m.package.tags,
            icon: m.package.icon,
            screenshots: m.package.screenshots,
            changelog: m.package.changelog,
            architectures: m.compatibility.architectures,
            android_min: m.compatibility.android_min,
            abi: m.package.abi,
            abi_version: m.compatibility.abi_version,
            dependencies: m.dependencies,
            config_files: m.config_files,
        });
    }

    // Deterministic ordering by (id, version, filename).
    packages
        .sort_by(|a, b| (&a.id, &a.version, &a.filename).cmp(&(&b.id, &b.version, &b.filename)));

    Ok(RepoIndex {
        schema: SCHEMA_VERSION,
        repo_name: opts.repo_name.clone(),
        packages,
    })
}
