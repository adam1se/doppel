//! TOML configuration and effective options.
//!
//! CLI arguments always override config values. Without `--config`, doppel
//! looks for `.deduprc` and then `doppel.toml` in the current directory.

use crate::cli::{parse_size, Cli, Format};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Effective options after merging CLI arguments with the config file.
#[derive(Debug)]
pub struct Options {
    pub path: PathBuf,
    pub min_size: u64,
    pub recursive: bool,
    pub paths_only: bool,
    pub format: Format,
    pub ext: Vec<String>,
    pub glob: Option<String>,
    pub exclude: Vec<String>,
    pub threads: Option<usize>,
    pub interactive: bool,
    pub delete: bool,
    pub dry_run: bool,
}

/// Settings file format (all keys optional).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub min_size: Option<String>,
    pub recursive: Option<bool>,
    pub paths_only: Option<bool>,
    pub format: Option<String>,
    pub ext: Option<Vec<String>>,
    pub glob: Option<String>,
    pub exclude: Option<Vec<String>>,
    pub threads: Option<usize>,
}

impl Config {
    /// Parse a config from TOML text.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("invalid config: {e}"))
    }
}

/// Load the config file: explicit path, or `.deduprc` / `doppel.toml` in cwd.
pub fn load(explicit: Option<&Path>) -> Result<Config, String> {
    if let Some(path) = explicit {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read config {}: {e}", path.display()))?;
        return Config::from_toml(&text);
    }
    for name in [".deduprc", "doppel.toml"] {
        let path = Path::new(name);
        if path.is_file() {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read config {name}: {e}"))?;
            return Config::from_toml(&text);
        }
    }
    Ok(Config::default())
}

fn parse_format(s: &str) -> Result<Format, String> {
    match s.to_ascii_lowercase().as_str() {
        "pretty" => Ok(Format::Pretty),
        "json" => Ok(Format::Json),
        "csv" => Ok(Format::Csv),
        "count" => Ok(Format::Count),
        other => Err(format!(
            "unknown format '{other}' (pretty, json, csv, count)"
        )),
    }
}

impl Options {
    /// Merge CLI arguments over config values; CLI wins where both are set.
    pub fn merge(cli: Cli, config: Config) -> Result<Self, String> {
        let min_size = match cli.min_size {
            Some(v) => v,
            None => match config.min_size {
                Some(s) => parse_size(&s)?,
                None => 1,
            },
        };
        let format = match cli.format {
            Some(f) => f,
            None => match config.format {
                Some(s) => parse_format(&s)?,
                None => Format::Pretty,
            },
        };
        Ok(Self {
            path: cli.path,
            min_size,
            recursive: !cli.no_recursive && config.recursive.unwrap_or(true),
            paths_only: cli.paths_only || config.paths_only.unwrap_or(false),
            format,
            ext: if cli.ext.is_empty() {
                config.ext.unwrap_or_default()
            } else {
                cli.ext
            },
            glob: cli.glob.or(config.glob),
            exclude: if cli.exclude.is_empty() {
                config.exclude.unwrap_or_default()
            } else {
                cli.exclude
            },
            threads: cli.threads.or(config.threads),
            interactive: cli.interactive,
            delete: cli.delete,
            dry_run: cli.dry_run,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn cli(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).unwrap()
    }

    #[test]
    fn defaults_without_config() {
        let opts = Options::merge(cli(&["doppel", "/dir"]), Config::default()).unwrap();
        assert_eq!(opts.min_size, 1);
        assert!(opts.recursive);
        assert_eq!(opts.format, Format::Pretty);
        assert!(opts.ext.is_empty());
    }

    #[test]
    fn config_values_apply() {
        let config = Config::from_toml(
            "min_size = \"1K\"\nrecursive = false\next = [\"jpg\"]\nexclude = [\".git\"]\nformat = \"json\"\n",
        )
        .unwrap();
        let opts = Options::merge(cli(&["doppel", "/dir"]), config).unwrap();
        assert_eq!(opts.min_size, 1024);
        assert!(!opts.recursive);
        assert_eq!(opts.ext, vec!["jpg"]);
        assert_eq!(opts.exclude, vec![".git"]);
        assert_eq!(opts.format, Format::Json);
    }

    #[test]
    fn cli_overrides_config() {
        let config =
            Config::from_toml("min_size = \"1K\"\nformat = \"csv\"\nrecursive = false\n").unwrap();
        let opts =
            Options::merge(cli(&["doppel", "/dir", "-m", "5", "-f", "pretty"]), config).unwrap();
        assert_eq!(opts.min_size, 5);
        assert_eq!(opts.format, Format::Pretty);
        assert!(!opts.recursive);
    }

    #[test]
    fn invalid_config_rejected() {
        assert!(Config::from_toml("min_size = 42").is_err());
        assert!(Config::from_toml("unknown_key = 1").is_err());
        let config = Config::from_toml("format = \"xml\"").unwrap();
        assert!(Options::merge(cli(&["doppel", "/dir"]), config).is_err());
    }
}
