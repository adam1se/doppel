//! Report output in pretty, JSON, CSV and count formats.

use crate::cli::Format;
use crate::config::Options;
use crate::hasher::DupGroup;
use crate::human_size;
use serde::Serialize;
use std::io::{self, Write};

/// Aggregate statistics for the whole run.
#[derive(Debug, Default, Serialize)]
pub struct Stats {
    pub files_scanned: usize,
    pub files_hashed: usize,
    pub duplicate_groups: usize,
    pub redundant_files: usize,
    pub wasted_bytes: u64,
    pub errors: usize,
}

impl Stats {
    /// Build statistics from scan/hash results and confirmed groups.
    pub fn build(
        groups: &[DupGroup],
        files_scanned: usize,
        files_hashed: usize,
        errors: usize,
    ) -> Self {
        Self {
            files_scanned,
            files_hashed,
            duplicate_groups: groups.len(),
            redundant_files: groups.iter().map(|g| g.files.len() - 1).sum(),
            wasted_bytes: groups.iter().map(|g| g.wasted_bytes()).sum(),
            errors,
        }
    }
}

#[derive(Serialize)]
struct JsonGroup<'a> {
    size: u64,
    sha256: String,
    files: &'a [std::path::PathBuf],
}

#[derive(Serialize)]
struct JsonReport<'a> {
    groups: Vec<JsonGroup<'a>>,
    stats: &'a Stats,
}

/// Write the report to stdout in the format chosen in options.
pub fn print_report(groups: &[DupGroup], stats: &Stats, opts: &Options) -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    match opts.format {
        Format::Pretty => print_pretty(&mut out, groups, stats, opts.paths_only),
        Format::Json => print_json(&mut out, groups, stats),
        Format::Csv => print_csv(&mut out, groups),
        Format::Count => print_count(&mut out, stats),
    }
}

fn print_pretty(
    out: &mut impl Write,
    groups: &[DupGroup],
    stats: &Stats,
    paths_only: bool,
) -> io::Result<()> {
    if groups.is_empty() {
        writeln!(out, "No duplicates found.")?;
    }
    for (i, group) in groups.iter().enumerate() {
        if paths_only {
            for path in &group.files {
                writeln!(out, "{}", path.display())?;
            }
            writeln!(out)?;
        } else {
            writeln!(
                out,
                "Group {} — {} each, SHA-256 {}",
                i + 1,
                human_size(group.size),
                group.hash_hex()
            )?;
            for path in &group.files {
                writeln!(out, "  {}", path.display())?;
            }
            writeln!(out)?;
        }
    }
    writeln!(
        out,
        "Checked {} files, hashed {}. Found {} duplicate groups ({} redundant files). Reclaimable: {}.",
        stats.files_scanned,
        stats.files_hashed,
        stats.duplicate_groups,
        stats.redundant_files,
        human_size(stats.wasted_bytes)
    )?;
    if stats.errors > 0 {
        writeln!(
            out,
            "Skipped {} entries due to errors (see warnings above).",
            stats.errors
        )?;
    }
    Ok(())
}

fn print_json(out: &mut impl Write, groups: &[DupGroup], stats: &Stats) -> io::Result<()> {
    let report = JsonReport {
        groups: groups
            .iter()
            .map(|g| JsonGroup {
                size: g.size,
                sha256: g.hash_hex(),
                files: &g.files,
            })
            .collect(),
        stats,
    };
    serde_json::to_writer_pretty(&mut *out, &report).map_err(io::Error::other)?;
    writeln!(out)
}

fn print_csv(out: &mut impl Write, groups: &[DupGroup]) -> io::Result<()> {
    let mut writer = csv::Writer::from_writer(out);
    writer
        .write_record(["group", "size", "sha256", "path"])
        .map_err(io::Error::other)?;
    for (i, group) in groups.iter().enumerate() {
        for path in &group.files {
            writer
                .write_record([
                    (i + 1).to_string(),
                    group.size.to_string(),
                    group.hash_hex(),
                    path.display().to_string(),
                ])
                .map_err(io::Error::other)?;
        }
    }
    writer.flush()
}

fn print_count(out: &mut impl Write, stats: &Stats) -> io::Result<()> {
    writeln!(out, "files_scanned={}", stats.files_scanned)?;
    writeln!(out, "duplicate_groups={}", stats.duplicate_groups)?;
    writeln!(out, "redundant_files={}", stats.redundant_files)?;
    writeln!(out, "wasted_bytes={}", stats.wasted_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample() -> (Vec<DupGroup>, Stats) {
        let groups = vec![DupGroup {
            size: 1024,
            hash: [0xab; 32],
            files: vec![
                PathBuf::from("a.txt"),
                PathBuf::from("b.txt"),
                PathBuf::from("c.txt"),
            ],
        }];
        let stats = Stats::build(&groups, 10, 5, 1);
        (groups, stats)
    }

    #[test]
    fn stats_are_computed() {
        let (_, stats) = sample();
        assert_eq!(stats.duplicate_groups, 1);
        assert_eq!(stats.redundant_files, 2);
        assert_eq!(stats.wasted_bytes, 2048);
        assert_eq!(stats.errors, 1);
    }

    #[test]
    fn pretty_contains_paths_and_hash() {
        let (groups, stats) = sample();
        let mut buf = Vec::new();
        print_pretty(&mut buf, &groups, &stats, false).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.contains("Group 1"));
        assert!(text.contains(&"ab".repeat(32)));
        assert!(text.contains("a.txt"));
        assert!(text.contains("2.0 KiB"));
    }

    #[test]
    fn paths_only_has_no_hashes() {
        let (groups, stats) = sample();
        let mut buf = Vec::new();
        print_pretty(&mut buf, &groups, &stats, true).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(!text.contains(&"ab".repeat(32)));
        assert!(text.contains("a.txt"));
    }

    #[test]
    fn json_roundtrips() {
        let (groups, stats) = sample();
        let mut buf = Vec::new();
        print_json(&mut buf, &groups, &stats).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&buf).unwrap();
        assert_eq!(value["groups"][0]["files"].as_array().unwrap().len(), 3);
        assert_eq!(value["stats"]["wasted_bytes"], 2048);
    }

    #[test]
    fn csv_has_header_and_rows() {
        let (groups, _) = sample();
        let mut buf = Vec::new();
        print_csv(&mut buf, &groups).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.starts_with("group,size,sha256,path"));
        assert_eq!(text.lines().count(), 4);
    }

    #[test]
    fn count_has_no_paths() {
        let (groups, stats) = sample();
        let mut buf = Vec::new();
        print_count(&mut buf, &stats).unwrap();
        let text = String::from_utf8(buf).unwrap();
        assert!(text.contains("duplicate_groups=1"));
        assert!(!text.contains("a.txt"));
        assert!(groups.len() == 1);
    }

    #[test]
    fn empty_report_says_no_duplicates() {
        let stats = Stats::default();
        let mut buf = Vec::new();
        print_pretty(&mut buf, &[], &stats, false).unwrap();
        assert!(String::from_utf8(buf).unwrap().contains("No duplicates"));
    }
}
