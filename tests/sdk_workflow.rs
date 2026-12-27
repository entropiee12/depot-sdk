// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use depot_format::manifest::Architecture;
use depot_sdk::{
    check_path, generate_repo_index, init_package, inspect_package, pack_package_default,
    IndexOptions, InitOptions,
};
use tempfile::tempdir;

#[test]
fn init_check_pack_inspect_and_index_workflow() {
    let tmp = tempdir().unwrap();
    let pkg_dir = tmp.path().join("hello-pkg");
    let dist_dir = tmp.path().join("dist");
    let dpk_a = dist_dir.join("org.example.hello-1.2.3-arm64.dpk");
    let dpk_b = tmp.path().join("rebuild.dpk");

    // 1. init
    let manifest_path = init_package(
        &pkg_dir,
        &InitOptions {
            id: "org.example.hello".to_string(),
            name: "Hello".to_string(),
            version: "1.2.3".to_string(),
            description: "Hello world package".to_string(),
            license: Some("Apache-2.0".to_string()),
            category: Some("utilities".to_string()),
            tags: vec!["cli".to_string(), "demo".to_string()],
            architectures: vec![Architecture::Arm64, Architecture::X86_64],
            android_min: Some(34),
            abi: Some("1".to_string()),
            optional_deps: vec!["org.example.extras".to_string()],
            config_files: vec!["etc/hello.toml".to_string()],
        },
    )
    .unwrap();
    assert!(manifest_path.is_file());
    assert!(pkg_dir.join("etc/hello.toml").is_file());

    // Add a payload file.
    fs::create_dir_all(pkg_dir.join("bin")).unwrap();
    fs::write(pkg_dir.join("bin/hello"), b"#!/bin/sh\necho hi\n").unwrap();

    // 2. check directory
    let dir_check = check_path(&pkg_dir).unwrap();
    assert!(dir_check.valid);
    assert_eq!(dir_check.kind, "directory");
    assert_eq!(dir_check.package_id, "org.example.hello");
    assert_eq!(dir_check.category.as_deref(), Some("utilities"));

    // 3. pack (twice, verifying determinism)
    let packed_a = pack_package_default(&pkg_dir, &dpk_a).unwrap();
    let packed_b = pack_package_default(&pkg_dir, &dpk_b).unwrap();
    assert_eq!(packed_a.sha256, packed_b.sha256);
    assert_eq!(packed_a.size_bytes, packed_b.size_bytes);
    assert_eq!(packed_a.package_id, "org.example.hello");
    assert!(packed_a.size_bytes > 0);

    // 4. check .dpk
    let dpk_check = check_path(&dpk_a).unwrap();
    assert!(dpk_check.valid);
    assert_eq!(dpk_check.kind, "dpk");
    assert!(dpk_check.entry_count.unwrap() >= 3);

    // 5. inspect .dpk
    let inspection = inspect_package(&dpk_a).unwrap();
    assert_eq!(inspection.sha256, packed_a.sha256);
    assert_eq!(inspection.manifest.package.id, "org.example.hello");
    assert_eq!(inspection.manifest.package.abi.as_deref(), Some("1"));
    assert_eq!(inspection.manifest.dependencies.len(), 1);
    assert!(inspection.manifest.dependencies[0].optional);
    assert_eq!(inspection.manifest.config_files.len(), 1);
    assert!(inspection.manifest.config_files[0].preserve);
    assert!(inspection.entries.iter().any(|e| e.path == "depot.toml"));
    assert!(inspection.entries.iter().any(|e| e.path == "bin/hello"));

    // 6. repo index (JSON + TOML)
    let index = generate_repo_index(
        &dist_dir,
        &IndexOptions {
            repo_name: Some("test-repo".to_string()),
            base_url: Some("https://example.org/packages".to_string()),
        },
    )
    .unwrap();
    assert_eq!(index.packages.len(), 1);
    let entry = &index.packages[0];
    assert_eq!(entry.id, "org.example.hello");
    assert_eq!(entry.version, "1.2.3");
    assert_eq!(entry.sha256, packed_a.sha256);
    assert_eq!(entry.size_bytes, packed_a.size_bytes);
    assert_eq!(entry.category.as_deref(), Some("utilities"));
    assert_eq!(entry.tags, vec!["cli", "demo"]);
    assert_eq!(entry.abi.as_deref(), Some("1"));
    assert_eq!(
        entry.url.as_deref(),
        Some("https://example.org/packages/org.example.hello-1.2.3-arm64.dpk")
    );

    let json = index.to_json_pretty().unwrap();
    assert!(json.contains("\"org.example.hello\""));
    let toml_text = index.to_toml_string().unwrap();
    assert!(toml_text.contains("org.example.hello"));
}

#[test]
fn check_rejects_missing_manifest() {
    let tmp = tempdir().unwrap();
    let err = check_path(tmp.path()).unwrap_err();
    assert!(format!("{err:#}").contains("depot.toml"));
}

#[test]
fn init_refuses_to_overwrite_existing_manifest() {
    let tmp = tempdir().unwrap();
    let opts = InitOptions::default();
    init_package(tmp.path(), &opts).unwrap();
    let err = init_package(tmp.path(), &opts).unwrap_err();
    assert!(format!("{err:#}").contains("already exists"));
}

#[test]
fn cli_end_to_end_smoke() {
    let bin = env!("CARGO_BIN_EXE_depot-sdk");
    let tmp = tempdir().unwrap();
    let pkg = tmp.path().join("pkg");
    let out = tmp.path().join("repo/pkg.dpk");

    let status = Command::new(bin)
        .args([
            "init",
            pkg.to_str().unwrap(),
            "--id",
            "org.example.cli",
            "--name",
            "CLI Demo",
            "--pkg-version",
            "0.2.0",
            "--category",
            "tools",
            "--tag",
            "smoke",
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bin)
        .args(["validate", pkg.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(status.success());

    let status = Command::new(bin)
        .args([
            "build",
            pkg.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ])
        .status()
        .unwrap();
    assert!(status.success());

    let inspect_out = Command::new(bin)
        .args(["--json", "inspect", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(inspect_out.status.success());
    let stdout = String::from_utf8(inspect_out.stdout).unwrap();
    assert!(stdout.contains("org.example.cli"));

    let index_out = Command::new(bin)
        .args([
            "repo-index",
            tmp.path().join("repo").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(index_out.status.success());
    let idx_stdout = String::from_utf8(index_out.stdout).unwrap();
    assert!(idx_stdout.contains("org.example.cli"));
}

#[test]
fn tuf_keygen_sign_and_root_rotation() {
    use depot_sdk::tuf::{
        canonical_json_bytes, sign_repository, SignRepoOptions, SignedTuf, SigningKeyFile,
    };
    use ed25519_dalek::{Signature, Verifier};

    let tmp = tempdir().unwrap();
    let pkg_dir = tmp.path().join("pkg");
    let repo_pkgs = tmp.path().join("packages");
    let meta_dir = tmp.path().join("metadata");
    let key1_path = tmp.path().join("root1.key.json");
    let key2_path = tmp.path().join("root2.key.json");

    init_package(&pkg_dir, &InitOptions::default()).unwrap();
    pack_package_default(&pkg_dir, &repo_pkgs.join("org.example.package-0.1.0.dpk")).unwrap();
    let index = generate_repo_index(&repo_pkgs, &IndexOptions::default()).unwrap();

    // Generate v1 key and persist securely
    let key1 = SigningKeyFile::generate();
    key1.write_to_file(&key1_path).unwrap();
    let loaded_key1 = SigningKeyFile::load_from_file(&key1_path).unwrap();
    assert_eq!(key1.key_id, loaded_key1.key_id);
    assert!(!format!("{loaded_key1:?}").contains("seed_hex\": \""));

    // Sign v1 metadata
    let mut opts_v1 = SignRepoOptions::with_expiry_days(&meta_dir, 1, 30);
    opts_v1.target_prefix = Some("packages".to_string());
    let summary_v1 = sign_repository(&index, &loaded_key1, &opts_v1).unwrap();
    assert_eq!(summary_v1.version, 1);
    assert_eq!(summary_v1.targets_count, 1);
    for name in [
        "1.root.json",
        "root.json",
        "targets.json",
        "snapshot.json",
        "timestamp.json",
    ] {
        assert!(meta_dir.join(name).is_file(), "missing {name}");
    }

    // Verify targets.json includes prefixed target path and valid Ed25519 signature
    let targets_raw = fs::read_to_string(meta_dir.join("targets.json")).unwrap();
    let targets_env: SignedTuf<serde_json::Value> = serde_json::from_str(&targets_raw).unwrap();
    assert!(targets_env.signed["targets"]["packages/org.example.package-0.1.0.dpk"].is_object());
    let canonical = canonical_json_bytes(&targets_env.signed).unwrap();
    let sig_bytes: [u8; 64] = hex::decode(&targets_env.signatures[0].sig)
        .unwrap()
        .try_into()
        .unwrap();
    loaded_key1
        .signing_key()
        .unwrap()
        .verifying_key()
        .verify(&canonical, &Signature::from_bytes(&sig_bytes))
        .unwrap();

    // Rotate to key2 (v2.root.json must carry signatures from BOTH key1 and key2)
    let key2 = SigningKeyFile::generate();
    key2.write_to_file(&key2_path).unwrap();
    let mut opts_v2 = SignRepoOptions::with_expiry_days(&meta_dir, 2, 30);
    opts_v2.previous_root_keys = vec![loaded_key1.clone()];
    opts_v2.target_prefix = Some("packages".to_string());
    sign_repository(&index, &key2, &opts_v2).unwrap();

    let root_v2_raw = fs::read_to_string(meta_dir.join("2.root.json")).unwrap();
    let root_v2: SignedTuf<serde_json::Value> = serde_json::from_str(&root_v2_raw).unwrap();
    assert_eq!(root_v2.signatures.len(), 2);
    let sig_ids: Vec<&str> = root_v2
        .signatures
        .iter()
        .map(|s| s.keyid.as_str())
        .collect();
    assert!(sig_ids.contains(&loaded_key1.key_id.as_str()));
    assert!(sig_ids.contains(&key2.key_id.as_str()));

    // Verify CLI keygen + sign-repo using DEPOT_SIGNING_KEY env var
    let bin = env!("CARGO_BIN_EXE_depot-sdk");
    let cli_key = tmp.path().join("cli.key.json");
    let cli_meta = tmp.path().join("cli-meta");
    let status = Command::new(bin)
        .args(["keygen", "--out", cli_key.to_str().unwrap()])
        .status()
        .unwrap();
    assert!(status.success());
    let status = Command::new(bin)
        .env("DEPOT_SIGNING_KEY", &cli_key)
        .args([
            "sign-repo",
            repo_pkgs.to_str().unwrap(),
            "--metadata-dir",
            cli_meta.to_str().unwrap(),
            "--target-prefix",
            "packages",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(cli_meta.join("1.root.json").is_file());
    assert!(cli_meta.join("timestamp.json").is_file());
}

#[test]
fn distribution_manifest_fixtures_are_valid() {
    use std::path::Path;

    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/distribution");
    for name in ["depot", "depot-cli", "libdepot"] {
        let dir = base.join(name);
        let report = check_path(&dir).unwrap_or_else(|e| panic!("fixture {name} invalid: {e:#}"));
        assert!(report.valid);
        assert_eq!(report.kind, "directory");
    }

    // Confirm depot.dpk and depot-cli.dpk declare explicit runtime dependency on libdepot with ABI constraint.
    for client in ["depot", "depot-cli"] {
        let text = fs::read_to_string(base.join(client).join("depot.toml")).unwrap();
        let manifest = depot_format::manifest::Manifest::parse(&text).unwrap();
        let dep = manifest
            .dependencies
            .iter()
            .find(|d| d.id == "org.depot.libdepot")
            .unwrap_or_else(|| panic!("{client} must depend on org.depot.libdepot"));
        assert!(!dep.optional);
        assert_eq!(dep.abi.as_deref(), Some("1"));
        assert!(dep.version.is_some());
    }
}

#[test]
fn stress_pack_and_index_100_packages_deterministically() {
    let tmp = tempdir().unwrap();
    let repo_a = tmp.path().join("repo-a");
    let repo_b = tmp.path().join("repo-b");

    for i in 0..100u32 {
        let pkg_dir = tmp.path().join(format!("pkg-{i:03}"));
        let id = format!("org.example.stress{i:03}");
        let version = format!("1.{}.0", i % 10);
        init_package(
            &pkg_dir,
            &InitOptions {
                id: id.clone(),
                name: format!("Stress Pkg {i}"),
                version: version.clone(),
                description: format!("Deterministic stress fixture {i}"),
                license: Some("Apache-2.0".to_string()),
                category: Some("utilities".to_string()),
                tags: vec!["stress".to_string(), format!("batch-{}", i / 25)],
                architectures: vec![Architecture::Arm64, Architecture::X86_64],
                android_min: Some(34),
                abi: None,
                optional_deps: Vec::new(),
                config_files: Vec::new(),
            },
        )
        .unwrap();
        fs::create_dir_all(pkg_dir.join("bin")).unwrap();
        fs::write(pkg_dir.join("bin/app"), format!("payload-{i}\n")).unwrap();

        let filename = format!("{id}-{version}.dpk");
        let a = pack_package_default(&pkg_dir, &repo_a.join(&filename)).unwrap();
        let b = pack_package_default(&pkg_dir, &repo_b.join(&filename)).unwrap();
        assert_eq!(a.sha256, b.sha256, "non-deterministic pack for {id}");
        assert_eq!(a.size_bytes, b.size_bytes);
    }

    let idx_a = generate_repo_index(&repo_a, &IndexOptions::default()).unwrap();
    let idx_b = generate_repo_index(&repo_b, &IndexOptions::default()).unwrap();
    assert_eq!(idx_a.packages.len(), 100);
    assert_eq!(
        idx_a.to_json_pretty().unwrap(),
        idx_b.to_json_pretty().unwrap()
    );
}

#[test]
fn verify_repo_valid_rotation_tampered_target_and_bad_sig() {
    use depot_sdk::tuf::{
        sign_repository, verify_repository, SignRepoOptions, SigningKeyFile, VerifyRepoOptions,
    };

    let tmp = tempdir().unwrap();
    let pkg_dir = tmp.path().join("pkg");
    let repo_dir = tmp.path().join("repo");
    let repo_pkgs = repo_dir.join("packages");
    let meta_dir = repo_dir.join("metadata");
    let dpk_path = repo_pkgs.join("org.example.package-0.1.0.dpk");

    init_package(&pkg_dir, &InitOptions::default()).unwrap();
    pack_package_default(&pkg_dir, &dpk_path).unwrap();
    let index = generate_repo_index(&repo_pkgs, &IndexOptions::default()).unwrap();

    // Sign v1 with key1 and rotate to key2 in v2.
    let key1 = SigningKeyFile::generate();
    let key2 = SigningKeyFile::generate();
    let mut opts_v1 = SignRepoOptions::with_expiry_days(&meta_dir, 1, 30);
    opts_v1.target_prefix = Some("packages".to_string());
    sign_repository(&index, &key1, &opts_v1).unwrap();

    let mut opts_v2 = SignRepoOptions::with_expiry_days(&meta_dir, 2, 30);
    opts_v2.previous_root_keys = vec![key1];
    opts_v2.target_prefix = Some("packages".to_string());
    sign_repository(&index, &key2, &opts_v2).unwrap();

    // 1. Valid rotated repo passes both library and CLI (--json).
    let report = verify_repository(&VerifyRepoOptions::new(&meta_dir)).unwrap();
    assert!(report.valid);
    assert_eq!(report.root_version, 2);
    assert_eq!(report.root_chain_length, 2);
    assert_eq!(report.targets_verified, 1);

    let bin = env!("CARGO_BIN_EXE_depot-sdk");
    let out = Command::new(bin)
        .args(["--json", "verify-repo", meta_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["valid"], true);
    assert_eq!(parsed["root_version"], 2);
    assert_eq!(parsed["targets_verified"], 1);

    // 2. Tampered target file is rejected with non-zero exit.
    let orig_dpk = fs::read(&dpk_path).unwrap();
    fs::write(&dpk_path, b"corrupted-target-bytes").unwrap();
    let err = verify_repository(&VerifyRepoOptions::new(&meta_dir)).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("length mismatch") || msg.contains("sha256 mismatch"));
    let bad_target_out = Command::new(bin)
        .args(["verify-repo", meta_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!bad_target_out.status.success());
    fs::write(&dpk_path, orig_dpk).unwrap();

    // 3. Invalid signature in targets.json is rejected.
    let targets_path = meta_dir.join("targets.json");
    let orig_targets = fs::read_to_string(&targets_path).unwrap();
    let tampered_targets = orig_targets.replacen("0.1.0", "9.9.9", 1);
    fs::write(&targets_path, tampered_targets).unwrap();
    let bad_sig_out = Command::new(bin)
        .args(["verify-repo", meta_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!bad_sig_out.status.success());
    fs::write(&targets_path, orig_targets).unwrap();
}

#[test]
fn manifest_normalization_deterministic_and_idempotent() {
    use depot_format::manifest::Manifest;

    let tmp = tempdir().unwrap();
    let dir_a = tmp.path().join("pkg-a");
    let dir_b = tmp.path().join("pkg-b");

    // Different input orders for tags, architectures, and config_files must yield identical depot.toml.
    init_package(
        &dir_a,
        &InitOptions {
            id: "org.example.norm".to_string(),
            name: "Norm".to_string(),
            version: "1.0.0".to_string(),
            description: "Normalized manifest test".to_string(),
            license: Some("Apache-2.0".to_string()),
            category: Some("utilities".to_string()),
            tags: vec!["zeta".to_string(), "alpha".to_string(), "beta".to_string()],
            architectures: vec![Architecture::X86_64, Architecture::Arm64],
            android_min: Some(34),
            abi: None,
            optional_deps: Vec::new(),
            config_files: vec!["etc/z.conf".to_string(), "etc/a.conf".to_string()],
        },
    )
    .unwrap();

    init_package(
        &dir_b,
        &InitOptions {
            id: "org.example.norm".to_string(),
            name: "Norm".to_string(),
            version: "1.0.0".to_string(),
            description: "Normalized manifest test".to_string(),
            license: Some("Apache-2.0".to_string()),
            category: Some("utilities".to_string()),
            tags: vec![
                "beta".to_string(),
                "zeta".to_string(),
                "alpha".to_string(),
                "alpha".to_string(),
            ],
            architectures: vec![Architecture::Arm64, Architecture::X86_64],
            android_min: Some(34),
            abi: None,
            optional_deps: Vec::new(),
            config_files: vec!["etc/a.conf".to_string(), "etc/z.conf".to_string()],
        },
    )
    .unwrap();

    let toml_a = fs::read_to_string(dir_a.join("depot.toml")).unwrap();
    let toml_b = fs::read_to_string(dir_b.join("depot.toml")).unwrap();
    assert_eq!(
        toml_a, toml_b,
        "normalized manifests must match byte-for-byte"
    );

    // Idempotency check
    let mut parsed = Manifest::parse(&toml_a).unwrap();
    let once = parsed.clone().normalized();
    parsed.normalize();
    parsed.normalize();
    assert_eq!(once, parsed);
    assert!(parsed.validate().is_ok());

    // check_path returns normalized ordering even for an unordered manifest on disk
    let report = check_path(&dir_a).unwrap();
    assert_eq!(report.tags, vec!["alpha", "beta", "zeta"]);
    assert_eq!(
        report.architectures,
        vec![Architecture::Arm64, Architecture::X86_64]
    );

    // pack_package_default still validates and refuses invalid manifests
    let bad_dir = tmp.path().join("bad");
    fs::create_dir_all(&bad_dir).unwrap();
    fs::write(
        bad_dir.join("depot.toml"),
        "schema = 1\n[package]\nid = \"BAD\"\nname = \"Bad\"\nversion = \"not-semver\"\ndescription = \"x\"\n",
    )
    .unwrap();
    assert!(pack_package_default(&bad_dir, &tmp.path().join("bad.dpk")).is_err());
}

#[test]
fn sample_app_fixture_and_stage_local_repo_script() {
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sample_dir = root.join("fixtures/sample-app");
    let script = root.join("scripts/stage-local-repo.sh");
    let bin = env!("CARGO_BIN_EXE_depot-sdk");
    let tmp = tempdir().unwrap();
    let repo_dir = tmp.path().join("staged-repo");

    let out = Command::new("sh")
        .env("DEPOT_SDK_BIN", bin)
        .args([
            script.to_str().unwrap(),
            sample_dir.to_str().unwrap(),
            repo_dir.to_str().unwrap(),
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(repo_dir.join("index.json").is_file());
    assert!(repo_dir.join("packages/sample-app.dpk").is_file());
    assert!(repo_dir.join("metadata/1.root.json").is_file());
    assert!(repo_dir.join("metadata/timestamp.json").is_file());

    // Confirm rich metadata (icon, screenshots, changelog) flows into index.json.
    let idx_text = fs::read_to_string(repo_dir.join("index.json")).unwrap();
    let idx: serde_json::Value = serde_json::from_str(&idx_text).unwrap();
    let pkg = &idx["packages"][0];
    assert_eq!(pkg["icon"], "https://example.org/hello-depot/icon.png");
    assert_eq!(
        pkg["screenshots"][0],
        "https://example.org/hello-depot/screen-1.png"
    );
    assert_eq!(pkg["changelog"], "1.0.0: Initial sample package release.");
}

#[test]
fn wave4_multi_version_catalog_pack_sign_and_verify() {
    use std::path::Path;

    use depot_sdk::tuf::{
        sign_repository, verify_repository, SignRepoOptions, SigningKeyFile, VerifyRepoOptions,
    };

    let catalog_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/catalog");
    let entries = [
        "notes-1.0.0",
        "notes-2.0.0",
        "libtext-1.0.0",
        "libtext-2.0.0",
        "alt-editor-1.0.0",
    ];

    let tmp = tempdir().unwrap();
    let pkgs_a = tmp.path().join("repo-a/packages");
    let pkgs_b = tmp.path().join("repo-b/packages");
    let meta_a = tmp.path().join("repo-a/metadata");

    for name in entries {
        let dir = catalog_root.join(name);
        let check = check_path(&dir).unwrap_or_else(|e| panic!("{name} invalid: {e:#}"));
        assert!(check.valid);
        let out_a = pkgs_a.join(format!("{name}.dpk"));
        let out_b = pkgs_b.join(format!("{name}.dpk"));
        let a = pack_package_default(&dir, &out_a).unwrap();
        let b = pack_package_default(&dir, &out_b).unwrap();
        assert_eq!(a.sha256, b.sha256, "non-deterministic pack for {name}");
    }

    let index = generate_repo_index(&pkgs_a, &IndexOptions::default()).unwrap();
    assert_eq!(index.packages.len(), 5);

    // Rich metadata preserved for multi-version entries.
    let notes_v2 = index
        .packages
        .iter()
        .find(|p| p.id == "org.example.notes" && p.version == "2.0.0")
        .unwrap();
    assert_eq!(notes_v2.category.as_deref(), Some("productivity"));
    assert_eq!(notes_v2.screenshots.len(), 2);
    assert!(notes_v2
        .changelog
        .as_deref()
        .unwrap()
        .contains("Instant search"));

    let key = SigningKeyFile::generate();
    let mut sign_opts = SignRepoOptions::with_expiry_days(&meta_a, 1, 30);
    sign_opts.target_prefix = Some("packages".to_string());
    sign_repository(&index, &key, &sign_opts).unwrap();

    let report = verify_repository(&VerifyRepoOptions::new(&meta_a)).unwrap();
    assert!(report.valid);
    assert_eq!(report.targets_verified, 5);
}

#[test]
fn wave5_build_distribution_dpks_script_smoke() {
    use std::path::Path;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = root.join("scripts/build-distribution-dpks.sh");
    let fixtures = root.join("fixtures/distribution");
    let bin = env!("CARGO_BIN_EXE_depot-sdk");
    let tmp = tempdir().unwrap();
    let out_dir = tmp.path().join("dist-dpks");

    let out = Command::new("sh")
        .env("DEPOT_SDK_BIN", bin)
        .env("DEPOT_FIXTURES_DIR", &fixtures)
        .args([script.to_str().unwrap(), out_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for pkg in ["libdepot.dpk", "depot-cli.dpk", "depot.dpk"] {
        assert!(
            out_dir.join("packages").join(pkg).is_file(),
            "missing {pkg}"
        );
    }
    assert!(out_dir.join("index.json").is_file());
    assert!(out_dir.join("metadata/1.root.json").is_file());
    assert!(out_dir.join("metadata/timestamp.json").is_file());
}
