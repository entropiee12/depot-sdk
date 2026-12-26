// SPDX-License-Identifier: Apache-2.0

//! `depot-sdk` command-line tool for authoring Depot packages and repositories.

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use depot_format::archive::DEFAULT_ZSTD_LEVEL;
use depot_format::manifest::Architecture;
use depot_sdk::tuf::{
    sign_repository, verify_repository, SignRepoOptions, SigningKeyFile, VerifyRepoOptions,
};
use depot_sdk::{
    check_path, generate_repo_index, init_package, inspect_package, pack_package, IndexFormat,
    IndexOptions, InitOptions,
};

#[derive(Parser)]
#[command(
    name = "depot-sdk",
    version,
    about = "Developer tooling for authoring Depot packages and repositories"
)]
struct Cli {
    /// Emit machine-readable JSON output where supported.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum ArchArg {
    Arm64,
    X86_64,
}

impl From<ArchArg> for Architecture {
    fn from(value: ArchArg) -> Self {
        match value {
            ArchArg::Arm64 => Self::Arm64,
            ArchArg::X86_64 => Self::X86_64,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum FormatArg {
    Json,
    Toml,
}

impl From<FormatArg> for IndexFormat {
    fn from(value: FormatArg) -> Self {
        match value {
            FormatArg::Json => Self::Json,
            FormatArg::Toml => Self::Toml,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Scaffold a package directory with a valid depot.toml manifest.
    Init {
        /// Target package directory to create or populate.
        dir: PathBuf,
        /// Reverse-DNS package ID (e.g. org.example.app).
        #[arg(long, default_value = "org.example.package")]
        id: String,
        /// Human-readable package name.
        #[arg(long, default_value = "Example Package")]
        name: String,
        /// SemVer package version.
        #[arg(long = "pkg-version", default_value = "0.1.0")]
        version: String,
        /// Short package description.
        #[arg(long, default_value = "Example Depot package.")]
        description: String,
        /// SPDX license expression.
        #[arg(long)]
        license: Option<String>,
        /// Single primary category.
        #[arg(long)]
        category: Option<String>,
        /// Searchable tag (repeatable).
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// Target architecture (repeatable).
        #[arg(long = "arch", value_enum)]
        architectures: Vec<ArchArg>,
        /// Minimum Android API level.
        #[arg(long)]
        android_min: Option<u32>,
        /// Optional ABI identifier provided by this package.
        #[arg(long)]
        abi: Option<String>,
        /// Optional dependency package ID (repeatable).
        #[arg(long = "optional-dep")]
        optional_deps: Vec<String>,
        /// Configuration file path to preserve across upgrades (repeatable).
        #[arg(long = "config-file")]
        config_files: Vec<String>,
    },
    /// Validate a package directory or .dpk archive.
    #[command(alias = "validate")]
    Check {
        /// Path to a package directory or .dpk file.
        path: PathBuf,
    },
    /// Build a deterministic, validated .dpk archive and output its SHA-256 digest.
    #[command(alias = "build")]
    Pack {
        /// Source package directory containing depot.toml.
        dir: PathBuf,
        /// Output .dpk path.
        #[arg(short, long)]
        out: PathBuf,
        /// Zstandard compression level (1..=22).
        #[arg(long, default_value_t = DEFAULT_ZSTD_LEVEL)]
        level: i32,
    },
    /// Display metadata and file listing from a .dpk archive.
    Inspect {
        /// Path to the .dpk archive.
        path: PathBuf,
    },
    /// Generate repository package index metadata (JSON or TOML).
    #[command(alias = "repo-index")]
    Index {
        /// Directory containing .dpk archives.
        dir: PathBuf,
        /// Index output format.
        #[arg(long, value_enum, default_value_t = FormatArg::Json)]
        format: FormatArg,
        /// Optional output file path (defaults to stdout).
        #[arg(short, long)]
        out: Option<PathBuf>,
        /// Optional repository display name.
        #[arg(long)]
        repo_name: Option<String>,
        /// Optional base URL prefix for package entries.
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Generate a new Ed25519 signing key file (mode 0600 on Unix) for TUF repository signing.
    Keygen {
        /// Destination path for the generated private key JSON file.
        #[arg(short, long)]
        out: PathBuf,
    },
    /// Generate and sign TUF 1.0 repository metadata (root, targets, snapshot, timestamp).
    #[command(alias = "repo-sign")]
    SignRepo {
        /// Directory containing .dpk archives to include in targets metadata.
        dir: PathBuf,
        /// Output directory for TUF metadata JSON files.
        #[arg(long)]
        metadata_dir: PathBuf,
        /// Path to the Ed25519 signing key file (or set DEPOT_SIGNING_KEY).
        #[arg(long, env = "DEPOT_SIGNING_KEY")]
        key: PathBuf,
        /// Previous root signing key file for root key rotation (repeatable).
        #[arg(long = "prev-root-key")]
        prev_root_keys: Vec<PathBuf>,
        /// Metadata version number (>= 1).
        #[arg(long, default_value_t = 1)]
        meta_version: u64,
        /// Number of days until metadata expiration.
        #[arg(long, default_value_t = 30)]
        expires_days: i64,
        /// Optional target path prefix inside targets.json (e.g. "packages").
        #[arg(long)]
        target_prefix: Option<String>,
        /// Optional repository display name embedded in index.json.
        #[arg(long)]
        repo_name: Option<String>,
    },
    /// Verify a local TUF 1.0 repository (root chain, Ed25519 signatures, expiry, target digests).
    #[command(alias = "repo-verify")]
    VerifyRepo {
        /// Directory containing TUF metadata JSON files (1.root.json, targets.json, snapshot.json, timestamp.json).
        metadata_dir: PathBuf,
        /// Optional repository directory containing target files (defaults to parent of metadata_dir).
        #[arg(long)]
        targets_dir: Option<PathBuf>,
        /// Optional explicit trusted 1.root.json path.
        #[arg(long)]
        trusted_root: Option<PathBuf>,
        /// Skip verifying target files on disk (verify metadata chain only).
        #[arg(long)]
        metadata_only: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json {
                let payload = serde_json::json!({ "error": format!("{err:#}") });
                eprintln!("{payload}");
            } else {
                eprintln!("error: {err:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Commands::Init {
            dir,
            id,
            name,
            version,
            description,
            license,
            category,
            tags,
            architectures,
            android_min,
            abi,
            optional_deps,
            config_files,
        } => {
            let arches = if architectures.is_empty() {
                vec![Architecture::Arm64, Architecture::X86_64]
            } else {
                architectures.into_iter().map(Into::into).collect()
            };
            let opts = InitOptions {
                id,
                name,
                version,
                description,
                license: license.or_else(|| Some("Apache-2.0".to_string())),
                category: category.or_else(|| Some("utilities".to_string())),
                tags,
                architectures: arches,
                android_min,
                abi,
                optional_deps,
                config_files,
            };
            let manifest_path = init_package(&dir, &opts)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "manifest": manifest_path.display().to_string(),
                        "package_id": opts.id,
                        "version": opts.version,
                    })
                );
            } else {
                println!("Initialized {}", manifest_path.display());
            }
            Ok(())
        }
        Commands::Check { path } => {
            let report = check_path(&path)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "OK: {} ({}) {} {}",
                    report.path, report.kind, report.package_id, report.version
                );
            }
            Ok(())
        }
        Commands::Pack { dir, out, level } => {
            if !(1..=22).contains(&level) {
                bail!("compression level must be between 1 and 22");
            }
            let report = pack_package(&dir, &out, level)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!("Packed: {}", report.output_path);
                println!("Package: {} {}", report.package_id, report.version);
                println!("Size: {} bytes", report.size_bytes);
                println!("Entries: {}", report.entry_count);
                println!("SHA-256: {}", report.sha256);
            }
            Ok(())
        }
        Commands::Inspect { path } => {
            let report = inspect_package(&path)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                let p = &report.manifest.package;
                println!("Package: {} ({}) v{}", p.name, p.id, p.version);
                println!("Description: {}", p.description);
                if let Some(cat) = &p.category {
                    println!("Category: {cat}");
                }
                if !p.tags.is_empty() {
                    println!("Tags: {}", p.tags.join(", "));
                }
                if let Some(abi) = &p.abi {
                    println!("ABI: {abi}");
                }
                println!("Archive size: {} bytes", report.archive_size_bytes);
                println!("Uncompressed: {} bytes", report.total_uncompressed_bytes);
                println!("SHA-256: {}", report.sha256);
                println!("Entries ({}):", report.entries.len());
                for entry in &report.entries {
                    println!(
                        "  {} {:>4} {:>8} {}",
                        entry.mode, entry.kind, entry.size, entry.path
                    );
                }
            }
            Ok(())
        }
        Commands::Index {
            dir,
            format,
            out,
            repo_name,
            base_url,
        } => {
            let index = generate_repo_index(
                &dir,
                &IndexOptions {
                    repo_name,
                    base_url,
                },
            )?;
            let rendered = match IndexFormat::from(format) {
                IndexFormat::Json => index.to_json_pretty()?,
                IndexFormat::Toml => index.to_toml_string()?,
            };
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent)
                            .with_context(|| format!("failed to create {}", parent.display()))?;
                    }
                }
                fs::write(&out_path, &rendered)
                    .with_context(|| format!("failed to write {}", out_path.display()))?;
                if cli.json {
                    println!(
                        "{}",
                        serde_json::json!({
                            "output": out_path.display().to_string(),
                            "packages": index.packages.len(),
                        })
                    );
                } else {
                    println!(
                        "Wrote index ({} packages) to {}",
                        index.packages.len(),
                        out_path.display()
                    );
                }
            } else {
                println!("{rendered}");
            }
            Ok(())
        }
        Commands::Keygen { out } => {
            let key = SigningKeyFile::generate();
            key.write_to_file(&out)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "key_file": out.display().to_string(),
                        "key_id": key.key_id,
                        "public_key_hex": key.public_key_hex,
                    })
                );
            } else {
                println!("Generated signing key: {}", out.display());
                println!("Key ID: {}", key.key_id);
                println!("Public key: {}", key.public_key_hex);
            }
            Ok(())
        }
        Commands::SignRepo {
            dir,
            metadata_dir,
            key,
            prev_root_keys,
            meta_version,
            expires_days,
            target_prefix,
            repo_name,
        } => {
            let signing_key = SigningKeyFile::load_from_file(&key)?;
            let mut prev_keys = Vec::with_capacity(prev_root_keys.len());
            for prev_path in prev_root_keys {
                prev_keys.push(SigningKeyFile::load_from_file(&prev_path)?);
            }
            let index = generate_repo_index(
                &dir,
                &IndexOptions {
                    repo_name,
                    base_url: None,
                },
            )?;
            let mut opts =
                SignRepoOptions::with_expiry_days(metadata_dir, meta_version, expires_days);
            opts.previous_root_keys = prev_keys;
            opts.target_prefix = target_prefix;
            let summary = sign_repository(&index, &signing_key, &opts)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "Signed TUF metadata v{} ({} targets) in {}",
                    summary.version, summary.targets_count, summary.metadata_dir
                );
                println!("Root key ID: {}", summary.root_key_id);
                println!("Expires: {}", summary.expires);
            }
            Ok(())
        }
        Commands::VerifyRepo {
            metadata_dir,
            targets_dir,
            trusted_root,
            metadata_only,
        } => {
            let mut opts = VerifyRepoOptions::new(metadata_dir);
            opts.targets_dir = targets_dir;
            opts.trusted_root = trusted_root;
            opts.metadata_only = metadata_only;
            let report = verify_repository(&opts)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "OK: verified TUF repo at {} (root v{}, chain {}, timestamp v{}, snapshot v{}, targets v{}, {} target file(s))",
                    report.metadata_dir,
                    report.root_version,
                    report.root_chain_length,
                    report.timestamp_version,
                    report.snapshot_version,
                    report.targets_version,
                    report.targets_verified
                );
            }
            Ok(())
        }
    }
}
