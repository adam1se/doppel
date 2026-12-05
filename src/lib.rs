//! # doppel
//!
//! Fast CLI tool to find and remove duplicate files.
//!
//! Pipeline: scan the directory tree, group files by size, compare a hash of
//! the first bytes as a cheap pre-check, then confirm duplicates with a full
//! SHA-256 computed in parallel with `rayon`.
//!
//! Modules:
//! - [`cli`]: command-line argument definitions and size parsing
//! - [`config`]: TOML configuration loading and merging with CLI arguments
//! - [`scanner`]: filesystem traversal and grouping by size
//! - [`hasher`]: chunked SHA-256 hashing and duplicate detection
//! - [`report`]: output formats (pretty, JSON, CSV, count) and statistics
//! - [`interactive`]: duplicate selection and deletion (with dry-run)

pub mod cli;
pub mod config;
pub mod hasher;
pub mod interactive;
pub mod report;
pub mod scanner;

use std::collections::HashMap;
use std::hash::Hash;

/// Group items by key, keeping only groups with at least two members.
pub fn group_duplicates<K: Eq + Hash, V>(
    items: impl IntoIterator<Item = (K, V)>,
) -> Vec<(K, Vec<V>)> {
    let mut map: HashMap<K, Vec<V>> = HashMap::new();
    for (key, value) in items {
        map.entry(key).or_default().push(value);
    }
    map.into_iter().filter(|(_, v)| v.len() > 1).collect()
}

/// Format a byte count as a human-readable string (KiB, MiB, ...).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_keeps_only_duplicates() {
        let mut groups = group_duplicates([(1u64, "a"), (1, "b"), (2, "c")]);
        groups.sort_by_key(|(k, _)| *k);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, 1);
        assert_eq!(groups[0].1.len(), 2);
    }

    #[test]
    fn group_empty_input() {
        let groups: Vec<(u64, Vec<i32>)> = group_duplicates([]);
        assert!(groups.is_empty());
    }

    #[test]
    fn human_size_formats() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(1024), "1.0 KiB");
        assert_eq!(human_size(1536), "1.5 KiB");
        assert_eq!(human_size(1024 * 1024), "1.0 MiB");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
