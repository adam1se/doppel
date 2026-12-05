//! Chunked SHA-256 hashing and duplicate detection.
//!
//! Two-stage pipeline: first a cheap hash of the file prefix splits size
//! groups further, then only surviving candidates get a full SHA-256.
//! Both stages run in parallel via `rayon`.

use crate::group_duplicates;
use indicatif::{ProgressBar, ProgressStyle};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Read buffer size for chunked hashing.
pub const CHUNK_SIZE: usize = 8 * 1024;
/// Number of leading bytes used for the early comparison stage.
pub const PREFIX_SIZE: u64 = 4 * 1024;

/// A confirmed group of duplicate files.
#[derive(Debug, Clone)]
pub struct DupGroup {
    pub size: u64,
    pub hash: [u8; 32],
    pub files: Vec<PathBuf>,
}

impl DupGroup {
    /// Lowercase hex representation of the SHA-256 hash.
    pub fn hash_hex(&self) -> String {
        self.hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Bytes that could be freed by keeping a single file from the group.
    pub fn wasted_bytes(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

/// Counters from the hashing phase.
#[derive(Debug, Default)]
pub struct HashStats {
    /// Files fully hashed (prefix-only survivors count too).
    pub hashed: usize,
    /// Files skipped due to read errors.
    pub errors: usize,
}

/// Compute SHA-256 of the whole file, reading in [`CHUNK_SIZE`] chunks.
pub fn hash_file(path: &Path) -> io::Result<[u8; 32]> {
    hash_reader(&mut File::open(path)?, None)
}

/// Compute SHA-256 of the first [`PREFIX_SIZE`] bytes (or fewer for small files).
pub fn hash_prefix(path: &Path) -> io::Result<[u8; 32]> {
    hash_reader(&mut File::open(path)?, Some(PREFIX_SIZE))
}

fn hash_reader(reader: &mut impl Read, limit: Option<u64>) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; CHUNK_SIZE];
    let mut remaining = limit.unwrap_or(u64::MAX);
    while remaining > 0 {
        let want = (remaining.min(CHUNK_SIZE as u64)) as usize;
        let n = reader.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        remaining -= n as u64;
    }
    Ok(hasher.finalize().into())
}

fn progress_bar(len: u64, phase: &str) -> ProgressBar {
    let pb = ProgressBar::new(len);
    pb.set_style(
        ProgressStyle::with_template(
            "{spinner:.green} {msg} [{bar:40.cyan/blue}] {pos}/{len} (ETA {eta})",
        )
        .unwrap()
        .progress_chars("=>-"),
    );
    pb.set_message(phase.to_string());
    pb
}

/// Find confirmed duplicate groups among same-size file groups.
///
/// Read errors are logged to stderr and the file is skipped.
pub fn find_duplicates(
    groups: Vec<(u64, Vec<PathBuf>)>,
    show_progress: bool,
) -> (Vec<DupGroup>, HashStats) {
    let mut stats = HashStats::default();

    let candidates: Vec<(u64, PathBuf)> = groups
        .into_iter()
        .flat_map(|(size, files)| files.into_iter().map(move |p| (size, p)))
        .collect();

    // Stage 1: prefix hash.
    let pb = if show_progress {
        progress_bar(candidates.len() as u64, "prefix")
    } else {
        ProgressBar::hidden()
    };
    let prefixed: Vec<((u64, [u8; 32]), PathBuf)> = candidates
        .par_iter()
        .filter_map(|(size, path)| {
            pb.set_message(format!("prefix: {}", path.display()));
            let result = hash_prefix(path);
            pb.inc(1);
            match result {
                Ok(hash) => Some(((*size, hash), path.clone())),
                Err(e) => {
                    eprintln!("warning: cannot read {}: {e}", path.display());
                    None
                }
            }
        })
        .collect();
    pb.finish_and_clear();
    stats.errors += candidates.len() - prefixed.len();

    let prefix_groups = group_duplicates(prefixed);

    // Files no larger than the prefix are already fully hashed.
    let mut confirmed: Vec<DupGroup> = Vec::new();
    let mut need_full: Vec<(u64, [u8; 32], PathBuf)> = Vec::new();
    for ((size, prefix_hash), files) in prefix_groups {
        if size <= PREFIX_SIZE {
            confirmed.push(DupGroup {
                size,
                hash: prefix_hash,
                files,
            });
        } else {
            need_full.extend(files.into_iter().map(|p| (size, prefix_hash, p)));
        }
    }

    // Stage 2: full hash for the survivors.
    let pb = if show_progress {
        progress_bar(need_full.len() as u64, "sha256")
    } else {
        ProgressBar::hidden()
    };
    let full: Vec<((u64, [u8; 32]), PathBuf)> = need_full
        .par_iter()
        .filter_map(|(size, _, path)| {
            pb.set_message(format!("sha256: {}", path.display()));
            let result = hash_file(path);
            pb.inc(1);
            match result {
                Ok(hash) => Some(((*size, hash), path.clone())),
                Err(e) => {
                    eprintln!("warning: cannot read {}: {e}", path.display());
                    None
                }
            }
        })
        .collect();
    pb.finish_and_clear();
    stats.errors += need_full.len() - full.len();
    stats.hashed = confirmed.iter().map(|g| g.files.len()).sum::<usize>() + full.len();

    for ((size, hash), files) in group_duplicates(full) {
        confirmed.push(DupGroup { size, hash, files });
    }

    for group in &mut confirmed {
        group.files.sort();
    }
    confirmed.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.files.cmp(&b.files)));
    (confirmed, stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn identical_content_same_hash() {
        let dir = TempDir::new().unwrap();
        let a = write(&dir, "a", b"same content");
        let b = write(&dir, "b", b"same content");
        assert_eq!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
    }

    #[test]
    fn different_content_different_hash() {
        let dir = TempDir::new().unwrap();
        let a = write(&dir, "a", b"content A");
        let b = write(&dir, "b", b"content B");
        assert_ne!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
    }

    #[test]
    fn empty_file_hash() {
        let dir = TempDir::new().unwrap();
        let a = write(&dir, "a", b"");
        // SHA-256 of the empty string.
        let expected = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let hex: String = hash_file(&a)
            .unwrap()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, expected);
    }

    #[test]
    fn chunked_reading_matches_single_shot() {
        let dir = TempDir::new().unwrap();
        let data: Vec<u8> = (0..CHUNK_SIZE * 3 + 17).map(|i| (i % 251) as u8).collect();
        let a = write(&dir, "a", &data);
        let expected: [u8; 32] = Sha256::digest(&data).into();
        assert_eq!(hash_file(&a).unwrap(), expected);
    }

    #[test]
    fn prefix_hash_ignores_tail() {
        let dir = TempDir::new().unwrap();
        let mut data = vec![7u8; PREFIX_SIZE as usize];
        let a = write(&dir, "a", &data);
        data.extend_from_slice(b"different tail");
        let b = write(&dir, "b", &data);
        assert_eq!(hash_prefix(&a).unwrap(), hash_prefix(&b).unwrap());
        assert_ne!(hash_file(&a).unwrap(), hash_file(&b).unwrap());
    }

    #[test]
    fn missing_file_is_error() {
        assert!(hash_file(Path::new("/nonexistent/doppel-test")).is_err());
    }

    #[test]
    fn finds_duplicates_across_stages() {
        let dir = TempDir::new().unwrap();
        let big_same = vec![42u8; PREFIX_SIZE as usize + 100];
        let mut big_diff_tail = big_same.clone();
        *big_diff_tail.last_mut().unwrap() = 1;
        let a = write(&dir, "a", &big_same);
        let b = write(&dir, "b", &big_same);
        let c = write(&dir, "c", &big_diff_tail);
        let small1 = write(&dir, "s1", b"small");
        let small2 = write(&dir, "s2", b"small");
        let groups = vec![
            (big_same.len() as u64, vec![a.clone(), b.clone(), c]),
            (5, vec![small1, small2]),
        ];
        let (dups, stats) = find_duplicates(groups, false);
        assert_eq!(dups.len(), 2);
        assert_eq!(stats.errors, 0);
        let big = dups.iter().find(|g| g.size > PREFIX_SIZE).unwrap();
        assert_eq!(big.files, vec![a, b]);
        assert_eq!(big.wasted_bytes(), big_same.len() as u64);
    }

    #[test]
    fn no_duplicates_returns_empty() {
        let dir = TempDir::new().unwrap();
        let a = write(&dir, "a", b"aaaa");
        let b = write(&dir, "b", b"bbbb");
        let (dups, _) = find_duplicates(vec![(4, vec![a, b])], false);
        assert!(dups.is_empty());
    }

    #[test]
    fn unreadable_file_is_skipped() {
        let dir = TempDir::new().unwrap();
        let a = write(&dir, "a", b"data");
        let missing = dir.path().join("missing");
        let (dups, stats) = find_duplicates(vec![(4, vec![a, missing])], false);
        assert!(dups.is_empty());
        assert_eq!(stats.errors, 1);
    }
}
