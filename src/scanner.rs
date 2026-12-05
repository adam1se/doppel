//! Filesystem traversal, filtering and grouping by size.

use crate::config::Options;
use crate::group_duplicates;
use globset::{Glob, GlobMatcher};
use std::path::PathBuf;
use walkdir::WalkDir;

/// Result of the scan phase.
#[derive(Debug)]
pub struct ScanResult {
    /// Groups of files with identical size (at least two files each).
    pub groups: Vec<(u64, Vec<PathBuf>)>,
    /// Number of files that passed all filters.
    pub files_seen: usize,
    /// Number of entries skipped due to access or metadata errors.
    pub errors: usize,
}

/// Compile filters from options (extensions lowercased, glob matcher).
struct Filters {
    ext: Vec<String>,
    glob: Option<GlobMatcher>,
    exclude: Vec<String>,
}

impl Filters {
    fn new(opts: &Options) -> Result<Self, String> {
        let glob = match &opts.glob {
            Some(pattern) => Some(
                Glob::new(pattern)
                    .map_err(|e| format!("invalid glob pattern '{pattern}': {e}"))?
                    .compile_matcher(),
            ),
            None => None,
        };
        Ok(Self {
            ext: opts
                .ext
                .iter()
                .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            glob,
            exclude: opts.exclude.clone(),
        })
    }

    fn excluded_dir(&self, entry: &walkdir::DirEntry) -> bool {
        entry.file_type().is_dir()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| self.exclude.iter().any(|x| x == name))
    }

    fn matches_file(&self, path: &std::path::Path) -> bool {
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(n) => n,
            None => return false,
        };
        if !self.ext.is_empty() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            match ext {
                Some(e) if self.ext.contains(&e) => {}
                _ => return false,
            }
        }
        if let Some(glob) = &self.glob {
            if !glob.is_match(name) {
                return false;
            }
        }
        true
    }
}

/// Walk the directory, apply filters and group files by size.
///
/// Symlinks are never followed; access errors are logged to stderr and
/// skipped instead of aborting the scan.
pub fn scan(opts: &Options) -> Result<ScanResult, String> {
    let filters = Filters::new(opts)?;
    let mut by_size: Vec<(u64, PathBuf)> = Vec::new();
    let mut files_seen = 0usize;
    let mut errors = 0usize;

    let walker = WalkDir::new(&opts.path)
        .max_depth(if opts.recursive { usize::MAX } else { 1 })
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !filters.excluded_dir(e));

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                eprintln!("warning: skipping entry: {e}");
                errors += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !filters.matches_file(path) {
            continue;
        }
        let size = match entry.metadata() {
            Ok(m) => m.len(),
            Err(e) => {
                eprintln!("warning: cannot read metadata of {}: {e}", path.display());
                errors += 1;
                continue;
            }
        };
        if size < opts.min_size {
            continue;
        }
        files_seen += 1;
        by_size.push((size, path.to_path_buf()));
    }

    let mut groups = group_duplicates(by_size);
    for (_, files) in &mut groups {
        files.sort();
    }
    groups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    Ok(ScanResult {
        groups,
        files_seen,
        errors,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Cli, Format};
    use clap::Parser;
    use std::fs;
    use tempfile::TempDir;

    fn opts(dir: &TempDir, extra: &[&str]) -> Options {
        let mut args = vec!["doppel", dir.path().to_str().unwrap()];
        args.extend_from_slice(extra);
        let cli = Cli::try_parse_from(args).unwrap();
        Options::merge(cli, crate::config::Config::default()).unwrap()
    }

    fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn groups_by_size_recursively() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.txt", b"hello");
        write(&dir, "sub/b.txt", b"world");
        write(&dir, "unique.bin", b"1234567890");
        let result = scan(&opts(&dir, &[])).unwrap();
        assert_eq!(result.files_seen, 3);
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].0, 5);
        assert_eq!(result.groups[0].1.len(), 2);
    }

    #[test]
    fn no_recursive_stays_in_root() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.txt", b"hello");
        write(&dir, "sub/b.txt", b"world");
        let result = scan(&opts(&dir, &["--no-recursive"])).unwrap();
        assert_eq!(result.files_seen, 1);
        assert!(result.groups.is_empty());
    }

    #[test]
    fn min_size_filters_small_files() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.txt", b"hi");
        write(&dir, "b.txt", b"hi");
        let result = scan(&opts(&dir, &["-m", "10"])).unwrap();
        assert_eq!(result.files_seen, 0);
    }

    #[test]
    fn empty_files_included_with_min_size_zero() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.txt", b"");
        write(&dir, "b.txt", b"");
        let result = scan(&opts(&dir, &["-m", "0"])).unwrap();
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].0, 0);
    }

    #[test]
    fn extension_filter() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.jpg", b"data");
        write(&dir, "b.JPG", b"data");
        write(&dir, "c.png", b"data");
        let result = scan(&opts(&dir, &["-e", "jpg"])).unwrap();
        assert_eq!(result.files_seen, 2);
        assert_eq!(result.groups.len(), 1);
    }

    #[test]
    fn glob_filter() {
        let dir = TempDir::new().unwrap();
        write(&dir, "IMG_001.jpg", b"data");
        write(&dir, "IMG_002.jpg", b"data");
        write(&dir, "photo.jpg", b"data");
        let result = scan(&opts(&dir, &["-g", "IMG_*"])).unwrap();
        assert_eq!(result.files_seen, 2);
    }

    #[test]
    fn excluded_dirs_are_skipped() {
        let dir = TempDir::new().unwrap();
        write(&dir, "a.txt", b"data");
        write(&dir, "node_modules/b.txt", b"data");
        write(&dir, ".git/c.txt", b"data");
        let result = scan(&opts(&dir, &["-x", "node_modules", "-x", ".git"])).unwrap();
        assert_eq!(result.files_seen, 1);
        assert!(result.groups.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_ignored() {
        let dir = TempDir::new().unwrap();
        let real = write(&dir, "a.txt", b"data");
        std::os::unix::fs::symlink(&real, dir.path().join("link.txt")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), dir.path().join("broken.txt"))
            .unwrap();
        let result = scan(&opts(&dir, &[])).unwrap();
        assert_eq!(result.files_seen, 1);
    }

    #[cfg(unix)]
    #[test]
    fn permission_denied_does_not_panic() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new().unwrap();
        write(&dir, "ok/a.txt", b"data");
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        write(&dir, "locked/hidden.txt", b"data");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let result = scan(&opts(&dir, &[])).unwrap();
        assert!(result.errors >= 1);
        assert_eq!(result.files_seen, 1);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn invalid_glob_is_error() {
        let dir = TempDir::new().unwrap();
        assert!(scan(&opts(&dir, &["-g", "a{"])).is_err());
    }

    #[test]
    fn format_flag_reaches_options() {
        let dir = TempDir::new().unwrap();
        assert_eq!(opts(&dir, &["-f", "csv"]).format, Format::Csv);
    }
}
