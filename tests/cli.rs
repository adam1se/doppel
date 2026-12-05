//! End-to-end tests running the compiled binary against temp directories.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn doppel() -> Command {
    Command::cargo_bin("doppel").unwrap()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(root, "a.txt", b"duplicate content");
    write(root, "copy/a_copy.txt", b"duplicate content");
    write(root, "unique.txt", b"something else entirely");
    write(root, "photo1.jpg", b"jpegdata");
    write(root, "photo2.jpg", b"jpegdata");
    dir
}

#[test]
fn finds_duplicates_pretty() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Group 1"))
        .stdout(predicate::str::contains("a.txt"))
        .stdout(predicate::str::contains("a_copy.txt"))
        .stdout(predicate::str::contains("2 duplicate groups"));
}

#[test]
fn no_duplicates_message() {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "only.txt", b"unique");
    doppel()
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("No duplicates found"));
}

#[test]
fn json_output_is_valid() {
    let dir = fixture();
    let output = doppel()
        .arg(dir.path())
        .args(["-f", "json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["groups"].as_array().unwrap().len(), 2);
    assert_eq!(value["stats"]["redundant_files"], 2);
}

#[test]
fn csv_output_has_rows() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-f", "csv"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("group,size,sha256,path"))
        .stdout(predicate::str::contains("a_copy.txt"));
}

#[test]
fn count_output_has_no_paths() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-f", "count"])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=2"))
        .stdout(predicate::str::contains("a.txt").not());
}

#[test]
fn paths_only_has_no_hashes() {
    let dir = fixture();
    let output = doppel().arg(dir.path()).arg("-p").output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("a.txt"));
    assert!(!text.contains("SHA-256"));
}

#[test]
fn extension_filter_limits_groups() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-e", "jpg", "-f", "count"])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=1"));
}

#[test]
fn exclude_dir_removes_duplicate() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-x", "copy", "-e", "txt", "-f", "count"])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=0"));
}

#[test]
fn no_recursive_misses_nested_copy() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["--no-recursive", "-e", "txt", "-f", "count"])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=0"));
}

#[test]
fn dry_run_deletes_nothing() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-e", "jpg", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[dry-run] would delete"));
    assert!(dir.path().join("photo1.jpg").exists());
    assert!(dir.path().join("photo2.jpg").exists());
}

#[test]
fn delete_keeps_one_file() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-e", "jpg", "--delete"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted 1 files"));
    let remaining: Vec<_> = ["photo1.jpg", "photo2.jpg"]
        .iter()
        .filter(|name| dir.path().join(name).exists())
        .collect();
    assert_eq!(remaining.len(), 1);
}

#[test]
fn interactive_deletes_selected() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-e", "jpg", "-i"])
        .write_stdin("2\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("Keep which file?"));
    assert!(!dir.path().join("photo1.jpg").exists());
    assert!(dir.path().join("photo2.jpg").exists());
}

#[test]
fn interactive_abort_deletes_nothing() {
    let dir = fixture();
    doppel()
        .arg(dir.path())
        .args(["-e", "jpg", "-i"])
        .write_stdin("a\n")
        .assert()
        .success();
    assert!(dir.path().join("photo1.jpg").exists());
    assert!(dir.path().join("photo2.jpg").exists());
}

#[test]
fn config_file_is_used() {
    let dir = fixture();
    let config = dir.path().join("conf.toml");
    fs::write(&config, "ext = [\"jpg\"]\nformat = \"count\"\n").unwrap();
    doppel()
        .arg(dir.path())
        .args(["--config", config.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=1"));
}

#[test]
fn missing_directory_fails() {
    doppel()
        .arg("/nonexistent/doppel-dir")
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not a directory"));
}

#[test]
fn missing_argument_fails() {
    doppel()
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage"));
}

#[test]
fn large_files_full_hash_stage() {
    let dir = TempDir::new().unwrap();
    let mut data = vec![9u8; 8192];
    write(dir.path(), "big1.bin", &data);
    write(dir.path(), "big2.bin", &data);
    *data.last_mut().unwrap() = 0;
    write(dir.path(), "big3.bin", &data);
    doppel()
        .arg(dir.path())
        .args(["-f", "count"])
        .assert()
        .success()
        .stdout(predicate::str::contains("duplicate_groups=1"))
        .stdout(predicate::str::contains("redundant_files=1"));
}
