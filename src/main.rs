//! Log Analyzer — a streaming command-line tool.
//!
//! Read the design walkthrough in `LEARNING_GUIDE.md` if you want the
//! story behind every module. The short version:
//!
//! ```text
//! CLI args ──► analyze_files (stream + parse + count) ──► LogStats
//!                                                           │
//!                              render_text / render_json ◄──┘
//!                                                           │
//!                                                        stdout
//! ```

mod analyze;
mod log;
mod report;

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

use log::LogLevel;

/// Analyze log files and print a summary report.
///
/// Each log line looks like `2026-12-26 10:05:40 ERROR Database timeout`.
/// Lines that do not match are counted as skipped, never fatal.
#[derive(Debug, Parser)]
#[command(name = "log-analyzer", version)]
struct Cli {
    /// Log file(s) to analyze. Several files are combined into one report.
    #[arg(required = true, value_name = "FILE")]
    files: Vec<PathBuf>,

    /// Only count entries with this level (INFO, WARN or ERROR).
    #[arg(long, value_name = "LEVEL")]
    level: Option<LogLevel>,

    /// Only count entries at or after this timestamp (inclusive),
    /// e.g. "2026-12-26 10:00:00".
    #[arg(long, value_name = "SINCE")]
    since: Option<String>,

    /// Only count entries at or before this timestamp (inclusive),
    /// e.g. "2026-12-26 11:00:00".
    #[arg(long, value_name = "UNTIL")]
    until: Option<String>,

    /// Number of most frequent messages to show.
    #[arg(long, value_name = "N", default_value_t = 3)]
    top: usize,

    /// Print the report as JSON instead of plain text.
    #[arg(long)]
    json: bool,
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    // Build the filter view over the CLI's own data: `as_deref()`
    // turns `Option<String>` into `Option<&str>`, so nothing is cloned
    // and `cli` remains the single owner of the argument strings.
    // (`level` is Copy, so it is simply copied out.)
    let filters = analyze::Filters {
        level: cli.level,
        since: cli.since.as_deref(),
        until: cli.until.as_deref(),
    };

    // `&cli.files` lends the vector to the analyzer; `cli` still owns it.
    let stats = analyze::analyze_files(&cli.files, filters)?;

    let output = if cli.json {
        report::render_json(&stats, filters, cli.top)?
    } else {
        report::render_text(&stats, &cli.files, filters, cli.top)
    };

    println!("{output}");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        // `{error:?}` (Debug) prints the context chain, e.g.:
        //   could not open log file 'x.log'
        //   Caused by: No such file or directory (os error 2)
        // Plain `{error}` would show only the outermost message.
        eprintln!("error: {error:?}");
        std::process::exit(1);
    }
}
