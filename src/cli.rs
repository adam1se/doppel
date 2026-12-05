//! Command-line argument definitions.

use clap::{Parser, ValueEnum};
use std::path::PathBuf;

/// Output format for the duplicate report.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Human-readable grouped report with statistics
    Pretty,
    /// Machine-readable JSON
    Json,
    /// CSV table (group, size, sha256, path)
    Csv,
    /// Only counts, no paths
    Count,
}

/// Find and remove duplicate files.
#[derive(Parser, Debug)]
#[command(
    name = "doppel",
    version,
    about = "Find and remove duplicate files",
    after_help = "EXAMPLES:\n  doppel ~/Downloads\n  doppel ~/Photos -e jpg,png -f json\n  doppel . -x node_modules -x .git --min-size 1M\n  doppel ~/Music -i --dry-run"
)]
pub struct Cli {
    /// Directory to scan
    pub path: PathBuf,

    /// Minimum file size in bytes; suffixes K, M, G allowed (e.g. 1M)
    #[arg(short, long, value_parser = parse_size)]
    pub min_size: Option<u64>,

    /// Do not descend into subdirectories (recursive by default)
    #[arg(long)]
    pub no_recursive: bool,

    /// Print only file paths, without hashes
    #[arg(short, long)]
    pub paths_only: bool,

    /// Output format
    #[arg(short, long, value_enum)]
    pub format: Option<Format>,

    /// Only files with these extensions (comma-separated, e.g. jpg,png)
    #[arg(short, long, value_delimiter = ',')]
    pub ext: Vec<String>,

    /// Glob pattern for file names (e.g. "IMG_*")
    #[arg(short, long)]
    pub glob: Option<String>,

    /// Directory names to exclude (repeatable, e.g. -x node_modules)
    #[arg(short = 'x', long)]
    pub exclude: Vec<String>,

    /// Number of hashing threads (default: number of CPUs)
    #[arg(long)]
    pub threads: Option<usize>,

    /// Interactively choose which duplicates to delete
    #[arg(short, long)]
    pub interactive: bool,

    /// Delete duplicates, keeping the oldest file in each group
    #[arg(long, conflicts_with = "interactive")]
    pub delete: bool,

    /// Show what would be deleted without deleting anything
    #[arg(long)]
    pub dry_run: bool,

    /// Path to a TOML config file (default: .deduprc or doppel.toml in cwd)
    #[arg(long)]
    pub config: Option<PathBuf>,
}

/// Parse a size in bytes with an optional K/M/G suffix (1024-based).
pub fn parse_size(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (digits, multiplier) = match s.chars().last() {
        Some(c) if c.is_ascii_alphabetic() => {
            let mult = match c.to_ascii_uppercase() {
                'K' => 1024u64,
                'M' => 1024 * 1024,
                'G' => 1024 * 1024 * 1024,
                other => return Err(format!("unknown size suffix '{other}' (use K, M, G)")),
            };
            (&s[..s.len() - 1], mult)
        }
        _ => (s, 1u64),
    };
    let base: u64 = digits
        .trim()
        .parse()
        .map_err(|_| format!("invalid size '{s}'"))?;
    base.checked_mul(multiplier)
        .ok_or_else(|| format!("size '{s}' overflows u64"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parse_plain_bytes() {
        assert_eq!(parse_size("1").unwrap(), 1);
        assert_eq!(parse_size("4096").unwrap(), 4096);
    }

    #[test]
    fn parse_suffixes() {
        assert_eq!(parse_size("1K").unwrap(), 1024);
        assert_eq!(parse_size("2k").unwrap(), 2048);
        assert_eq!(parse_size("1M").unwrap(), 1024 * 1024);
        assert_eq!(parse_size("3G").unwrap(), 3 * 1024 * 1024 * 1024);
    }

    #[test]
    fn parse_invalid() {
        assert!(parse_size("").is_err());
        assert!(parse_size("abc").is_err());
        assert!(parse_size("1T").is_err());
        assert!(parse_size("-5").is_err());
        assert!(parse_size("99999999999999999999G").is_err());
    }

    #[test]
    fn parse_minimal_args() {
        let cli = Cli::try_parse_from(["doppel", "/some/dir"]).unwrap();
        assert_eq!(cli.path, PathBuf::from("/some/dir"));
        assert!(!cli.no_recursive);
        assert!(cli.min_size.is_none());
    }

    #[test]
    fn parse_flags() {
        let cli = Cli::try_parse_from([
            "doppel",
            "/dir",
            "-m",
            "1M",
            "--no-recursive",
            "-p",
            "-f",
            "json",
            "-e",
            "jpg,png",
            "-x",
            "node_modules",
            "-x",
            ".git",
            "--dry-run",
        ])
        .unwrap();
        assert_eq!(cli.min_size, Some(1024 * 1024));
        assert!(cli.no_recursive);
        assert!(cli.paths_only);
        assert_eq!(cli.format, Some(Format::Json));
        assert_eq!(cli.ext, vec!["jpg", "png"]);
        assert_eq!(cli.exclude, vec!["node_modules", ".git"]);
        assert!(cli.dry_run);
    }

    #[test]
    fn delete_and_interactive_conflict() {
        assert!(Cli::try_parse_from(["doppel", "/dir", "--delete", "-i"]).is_err());
    }

    #[test]
    fn missing_path_is_error() {
        assert!(Cli::try_parse_from(["doppel"]).is_err());
    }
}
