//! Duplicate selection and deletion, including dry-run mode.

use crate::hasher::DupGroup;
use crate::human_size;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Pick the file to keep in each group: the one with the oldest mtime,
/// ties broken by path order.
pub fn oldest_file(group: &DupGroup) -> &Path {
    group
        .files
        .iter()
        .min_by_key(|p| {
            let mtime = std::fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::now());
            (mtime, (*p).clone())
        })
        .expect("duplicate group is never empty")
}

/// Files that would be deleted in non-interactive mode (keep oldest).
pub fn plan_keep_oldest(groups: &[DupGroup]) -> Vec<PathBuf> {
    groups
        .iter()
        .flat_map(|g| {
            let keep = oldest_file(g);
            g.files
                .iter()
                .filter(|p| p.as_path() != keep)
                .cloned()
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Interactively ask which file to keep in every group.
///
/// Per group: enter a number to keep that file, `s` to skip the group,
/// `a` to abort the whole selection (nothing will be deleted).
pub fn select_deletions(
    groups: &[DupGroup],
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> io::Result<Vec<PathBuf>> {
    let mut to_delete = Vec::new();
    for (i, group) in groups.iter().enumerate() {
        writeln!(out, "\nGroup {} — {} each:", i + 1, human_size(group.size))?;
        for (j, path) in group.files.iter().enumerate() {
            writeln!(out, "  [{}] {}", j + 1, path.display())?;
        }
        loop {
            write!(
                out,
                "Keep which file? [1-{}, s=skip, a=abort] (default 1): ",
                group.files.len()
            )?;
            out.flush()?;
            let mut line = String::new();
            if input.read_line(&mut line)? == 0 {
                writeln!(out, "\nInput closed, aborting selection.")?;
                return Ok(Vec::new());
            }
            match line.trim() {
                "" | "1" => {
                    to_delete.extend(group.files.iter().skip(1).cloned());
                    break;
                }
                "s" | "S" => break,
                "a" | "A" => {
                    writeln!(out, "Aborted, nothing will be deleted.")?;
                    return Ok(Vec::new());
                }
                other => match other.parse::<usize>() {
                    Ok(n) if n >= 1 && n <= group.files.len() => {
                        to_delete.extend(
                            group
                                .files
                                .iter()
                                .enumerate()
                                .filter(|(j, _)| *j != n - 1)
                                .map(|(_, p)| p.clone()),
                        );
                        break;
                    }
                    _ => writeln!(out, "Invalid choice, try again.")?,
                },
            }
        }
    }
    Ok(to_delete)
}

/// Delete the given files (or only print them in dry-run mode).
///
/// Returns (deleted count, freed bytes, error count).
pub fn delete_files(
    files: &[PathBuf],
    dry_run: bool,
    out: &mut impl Write,
) -> io::Result<(usize, u64, usize)> {
    let mut deleted = 0usize;
    let mut freed = 0u64;
    let mut errors = 0usize;
    for path in files {
        if dry_run {
            writeln!(out, "[dry-run] would delete: {}", path.display())?;
            deleted += 1;
            freed += std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            continue;
        }
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        match std::fs::remove_file(path) {
            Ok(()) => {
                writeln!(out, "deleted: {}", path.display())?;
                deleted += 1;
                freed += size;
            }
            Err(e) => {
                writeln!(out, "error: cannot delete {}: {e}", path.display())?;
                errors += 1;
            }
        }
    }
    Ok((deleted, freed, errors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn group_with(files: Vec<PathBuf>, size: u64) -> DupGroup {
        DupGroup {
            size,
            hash: [0; 32],
            files,
        }
    }

    #[test]
    fn interactive_keep_second() {
        let groups = vec![group_with(
            vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")],
            10,
        )];
        let mut input = io::Cursor::new(b"2\n");
        let mut out = Vec::new();
        let deletions = select_deletions(&groups, &mut input, &mut out).unwrap();
        assert_eq!(deletions, vec![PathBuf::from("a"), PathBuf::from("c")]);
    }

    #[test]
    fn interactive_default_keeps_first() {
        let groups = vec![group_with(vec![PathBuf::from("a"), PathBuf::from("b")], 10)];
        let mut input = io::Cursor::new(b"\n");
        let mut out = Vec::new();
        let deletions = select_deletions(&groups, &mut input, &mut out).unwrap();
        assert_eq!(deletions, vec![PathBuf::from("b")]);
    }

    #[test]
    fn interactive_skip_and_abort() {
        let groups = vec![
            group_with(vec![PathBuf::from("a"), PathBuf::from("b")], 10),
            group_with(vec![PathBuf::from("c"), PathBuf::from("d")], 10),
        ];
        let mut input = io::Cursor::new(b"s\na\n");
        let mut out = Vec::new();
        assert!(select_deletions(&groups, &mut input, &mut out)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn interactive_retries_invalid_input() {
        let groups = vec![group_with(vec![PathBuf::from("a"), PathBuf::from("b")], 10)];
        let mut input = io::Cursor::new(b"9\nxyz\n1\n");
        let mut out = Vec::new();
        let deletions = select_deletions(&groups, &mut input, &mut out).unwrap();
        assert_eq!(deletions, vec![PathBuf::from("b")]);
        assert!(String::from_utf8(out).unwrap().contains("Invalid choice"));
    }

    #[test]
    fn dry_run_keeps_files() {
        let dir = TempDir::new().unwrap();
        let a = dir.path().join("a");
        fs::write(&a, b"data").unwrap();
        let mut out = Vec::new();
        let (n, freed, errors) = delete_files(std::slice::from_ref(&a), true, &mut out).unwrap();
        assert_eq!((n, freed, errors), (1, 4, 0));
        assert!(a.exists());
        assert!(String::from_utf8(out).unwrap().contains("[dry-run]"));
    }

    #[test]
    fn real_delete_removes_files() {
        let dir = TempDir::new().unwrap();
        let a = dir.path().join("a");
        fs::write(&a, b"data").unwrap();
        let mut out = Vec::new();
        let (n, freed, errors) = delete_files(std::slice::from_ref(&a), false, &mut out).unwrap();
        assert_eq!((n, freed, errors), (1, 4, 0));
        assert!(!a.exists());
    }

    #[test]
    fn delete_missing_file_counts_error() {
        let mut out = Vec::new();
        let (n, _, errors) =
            delete_files(&[PathBuf::from("/nonexistent/doppel")], false, &mut out).unwrap();
        assert_eq!((n, errors), (0, 1));
    }

    #[test]
    fn plan_keeps_oldest_by_mtime() {
        let dir = TempDir::new().unwrap();
        let old = dir.path().join("old");
        let new = dir.path().join("new");
        fs::write(&old, b"data").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(&new, b"data").unwrap();
        let groups = vec![group_with(vec![new.clone(), old.clone()], 4)];
        let plan = plan_keep_oldest(&groups);
        assert_eq!(plan, vec![new]);
        assert_eq!(oldest_file(&groups[0]), old.as_path());
    }
}
