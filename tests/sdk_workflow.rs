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
