use clap::Parser;
use doppel::cli::Cli;
use doppel::config::{self, Options};
use doppel::hasher;
use doppel::interactive;
use doppel::report::{self, Stats};
use doppel::scanner;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let config = config::load(cli.config.as_deref())?;
    let opts = Options::merge(cli, config)?;

    if !opts.path.is_dir() {
        return Err(format!("'{}' is not a directory", opts.path.display()));
    }
    if let Some(threads) = opts.threads {
        if threads == 0 {
            return Err("--threads must be at least 1".into());
        }
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build_global()
            .map_err(|e| format!("cannot init thread pool: {e}"))?;
    }

    let scan = scanner::scan(&opts)?;
    let show_progress = io::stderr().is_terminal();
    let (groups, hash_stats) = hasher::find_duplicates(scan.groups, show_progress);
    let stats = Stats::build(
        &groups,
        scan.files_seen,
        hash_stats.hashed,
        scan.errors + hash_stats.errors,
    );

    report::print_report(&groups, &stats, &opts).map_err(|e| format!("output error: {e}"))?;

    if opts.interactive || opts.delete || opts.dry_run {
        let stdout = io::stdout();
        let mut out = stdout.lock();
        let to_delete = if opts.interactive {
            let stdin = io::stdin();
            let mut input = stdin.lock();
            interactive::select_deletions(&groups, &mut input, &mut out)
                .map_err(|e| format!("input error: {e}"))?
        } else {
            interactive::plan_keep_oldest(&groups)
        };
        if to_delete.is_empty() {
            writeln!(out, "Nothing to delete.").map_err(|e| e.to_string())?;
        } else {
            let (n, freed, errors) = interactive::delete_files(&to_delete, opts.dry_run, &mut out)
                .map_err(|e| format!("output error: {e}"))?;
            let verb = if opts.dry_run {
                "Would delete"
            } else {
                "Deleted"
            };
            writeln!(
                out,
                "{verb} {n} files, reclaiming {}.",
                doppel::human_size(freed)
            )
            .map_err(|e| e.to_string())?;
            if errors > 0 {
                return Err(format!("{errors} files could not be deleted"));
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
