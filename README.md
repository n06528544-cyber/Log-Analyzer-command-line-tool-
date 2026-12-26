# Log Analyzer

[![CI](https://github.com/n06528544-cyber/Log-Analyzer-command-line-tool-/actions/workflows/ci.yml/badge.svg)](https://github.com/n06528544-cyber/Log-Analyzer-command-line-tool-/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.82%2B-orange.svg)](https://www.rust-lang.org/)

> A streaming command-line tool in **Rust** that reads log files and prints a
> summary report — total entries, errors, skipped lines, most frequent
> messages, and entries per hour.

**🌐 Live demo:** https://log-analyzer-command-line-tool-web.vercel.app/ — a
browser version of the same analysis (no install needed).

Logs are **streamed line by line**, so the tool analyses a 10 GB log file
with the same amount of memory it uses for a 10 KB one. It is built to be
useful in a terminal, scriptable (plain-text or JSON output), and easy to
explain: parsing, analysis, and rendering are separate, independently
tested modules.

## Table of contents

- [Overview](#overview)
- [Features](#features)
- [Quick start](#quick-start)
- [Input format](#input-format)
- [Usage](#usage)
- [Output formats](#output-formats)
- [Architecture](#architecture)
- [Project structure](#project-structure)
- [Development](#development)
- [Web demo](#web-demo)
- [Limitations and roadmap](#limitations-and-roadmap)
- [Troubleshooting](#troubleshooting)
- [Contributing](#contributing)
- [Dependencies](#dependencies)
- [License](#license)

## Overview

Applications and servers write logs as plain-text lines. When something
goes wrong, engineers need answers fast: *How many errors? What keeps
failing? When did it spike?* This tool answers those questions from the
command line without loading the whole file into memory:

- **How much?** — total valid entries and error count
- **How broken?** — malformed lines are counted as *skipped*, never fatal
- **What repeats?** — the most frequent messages (`--top N`)
- **When?** — entries grouped per hour, in chronological order
- **Only what matters:** filter by severity level and/or a date range

Example (using the included sample log):

```console
$ cargo run -- samples/app.log
Log analysis report
===================
Files: samples/app.log
Total entries: 11
Errors: 4
Skipped lines: 1

Top 3 messages:
  3 x Database timeout
  2 x Disk space low
  2 x Request completed

Entries per hour:
  2026-12-26 10: 6
  2026-12-26 11: 5
```

Reading that report:

| Line | Meaning |
| --- | --- |
| `Total entries: 11` | Lines that matched the log format **and** passed every active filter |
| `Errors: 4` | How many of those entries have level `ERROR` |
| `Skipped lines: 1` | Lines that did not match the format at all (always counted — they have no level or timestamp to filter on) |
| `Top 3 messages` | Most frequent messages; ties are broken alphabetically so the output is identical on every run |
| `Entries per hour` | Buckets keyed by `YYYY-MM-DD HH`, always in chronological order |

## Features

- **Streaming analysis** — one line at a time via `BufReader`; memory use
  does not grow with input file size
- **Level filter** — `--level ERROR` counts only `ERROR` entries (any case)
- **Date-range filter** — inclusive `--since` / `--until`, combinable with
  `--level` and each other
- **Most frequent messages** — `--top N` (default `3`), deterministic
  alphabetical tie-break, `--top 0` shows none
- **Entries per hour** — chronological, even if the input file is unordered
- **Two output formats** — human-readable text, or `--json` for scripts/`jq`
- **Multiple files, one report** — `cargo run -- app.log db.log` aggregates
- **Forgiving input** — malformed lines are counted as *skipped*, never fatal
- **Helpful errors** — a missing file names the file and the OS reason;
  invalid filter values fail fast, before any file is opened
- **Live web demo** — the same logic in the browser: [`web/index.html`](web/index.html)

## Quick start

Requires a stable Rust toolchain (`cargo`, install from <https://rustup.rs>):

```console
git clone https://github.com/n06528544-cyber/Log-Analyzer-command-line-tool-.git
cd Log-Analyzer-command-line-tool-
cargo run -- samples/app.log
```

## Input format

One entry per line, exactly:

```text
2026-12-26 10:05:40 ERROR Database timeout
│            │        │     └─ message (may contain spaces)
│            │        └─────── level: INFO, WARN or ERROR
│            └──────────────── time: HH:MM:SS
└───────────────────────────── date: YYYY-MM-DD
```

Any line that does not match this shape — blank lines, plain text, unknown
levels such as `DEBUG`, lower-case levels, missing messages — is counted
as a **skipped line** and processing continues.

> Note: the *format* is checked, the *calendar* is not. `2026-99-40 25:61:00`
> matches the shape and is accepted. See [Limitations](#limitations-and-roadmap).

## Usage

```text
Usage: log-analyzer [OPTIONS] <FILE>...

Arguments:
  <FILE>...          Log file(s) to analyze. Several files are combined
                     into one report.

Options:
  --level <LEVEL>    Only count entries with this level
                     (INFO, WARN or ERROR, any case)
  --since <SINCE>    Only count entries at or after this timestamp
                     (inclusive), e.g. "2026-12-26 10:00:00"
  --until <UNTIL>    Only count entries at or before this timestamp
                     (inclusive), e.g. "2026-12-26 11:00:00"
  --top <N>          Number of most frequent messages to show [default: 3]
  --json             Print the report as JSON instead of plain text
  -h, --help         Print help
  -V, --version      Print version
```

| Option | Type | Default | Description |
| --- | --- | --- | --- |
| `<FILE>...` | positional, at least one | — | Log file(s) to analyse; several files merge into one report |
| `--level` | `INFO` / `WARN` / `ERROR` (any case) | none | Only count entries of this level |
| `--since` | timestamp `YYYY-MM-DD HH:MM:SS` | none | Only count entries at or after this moment (inclusive) |
| `--until` | timestamp `YYYY-MM-DD HH:MM:SS` | none | Only count entries at or before this moment (inclusive) |
| `--top` | non-negative integer `N` | `3` | How many most-frequent messages to list |
| `--json` | flag | off | Emit JSON instead of plain text |

### Examples

Only errors, plain text:

```console
$ cargo run -- samples/app.log --level ERROR
Log analysis report
===================
Files: samples/app.log
Level filter: ERROR
Total entries: 4
Errors: 4
Skipped lines: 1

Top 3 messages:
  3 x Database timeout
  1 x Connection refused

Entries per hour:
  2026-12-26 10: 2
  2026-12-26 11: 2
```

A date range (bounds are inclusive — entries exactly at `--since` or
`--until` are counted):

```console
$ cargo run -- samples/app.log --since "2026-12-26 10:10:00" --until "2026-12-26 11:10:00"
Log analysis report
===================
Files: samples/app.log
Since: 2026-12-26 10:10:00
Until: 2026-12-26 11:10:00
Total entries: 6
Errors: 3
Skipped lines: 1

Top 3 messages:
  3 x Database timeout
  1 x Disk space low
  1 x Request completed

Entries per hour:
  2026-12-26 10: 3
  2026-12-26 11: 3
```

Several files at once, combined into a single report:

```console
$ cargo run -- samples/app.log samples/db.log
Log analysis report
===================
Files: samples/app.log, samples/db.log
Total entries: 14
Errors: 5
Skipped lines: 2

Top 3 messages:
  4 x Database timeout
  2 x Disk space low
  2 x Request completed

Entries per hour:
  2026-12-26 10: 6
  2026-12-26 11: 6
  2026-12-26 12: 2
```

### Behaviour worth knowing

- **Filters apply before counting.** With `--level ERROR` and/or a date
  window, the totals, top messages, and per-hour counts all describe only
  the entries passing *every* active filter. Skipped lines have no level
  or timestamp, so they are always counted.
- **`--since`/`--until` share the log's shape check.** Values must look
  exactly like `YYYY-MM-DD HH:MM:SS`. Bad shapes and inverted ranges fail
  fast — before any file is opened:
- **`--top` edge cases.** `--top 0` shows no messages; a `--top` larger
  than the number of distinct messages simply shows all of them.
- **Empty files are valid input.** The report shows zeroes and `(none)`
  placeholders instead of crashing.

### Errors and exit codes

| Exit code | Meaning | Examples |
| --- | --- | --- |
| `0` | Success | Report printed |
| `1` | Runtime error (message on stderr) | Missing/unreadable file, invalid `--since`/`--until` value, inverted date range |
| `2` | Command-line usage error (from `clap`) | No file argument, unknown flag, invalid `--level` value |

```console
$ cargo run -q -- samples/app.log --since "2026-12-26 11:00:00" --until "2026-12-26 10:00:00"
error: invalid date range: --since '2026-12-26 11:00:00' is after --until '2026-12-26 10:00:00'
$ cargo run -q -- nope.log
error: could not open log file 'nope.log'

Caused by:
    No such file or directory (os error 2)
```

(The `-q` flag is cargo's own "quiet" switch; it keeps cargo's progress
messages out of the examples. The analyzer's stdout is unaffected.)

## Output formats

### Plain text

The default. Designed to be read by humans and also easy to grep:
filter lines (`Level filter:`, `Since:`, `Until:`) appear only when the
corresponding filter is active.

### JSON

`--json` emits the same report as structured data for scripts and `jq`:

```console
$ cargo run -q -- samples/app.log --json
{
  "total_entries": 11,
  "errors": 4,
  "skipped_lines": 1,
  "level_filter": null,
  "since": null,
  "until": null,
  "top_messages": [
    {
      "message": "Database timeout",
      "count": 3
    },
    {
      "message": "Disk space low",
      "count": 2
    },
    {
      "message": "Request completed",
      "count": 2
    }
  ],
  "entries_per_hour": [
    {
      "hour": "2026-12-26 10",
      "count": 6
    },
    {
      "hour": "2026-12-26 11",
      "count": 5
    }
  ]
}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `total_entries` | number | Valid entries that passed all filters |
| `errors` | number | Of those, entries with level `ERROR` |
| `skipped_lines` | number | Malformed lines (never filtered) |
| `level_filter` | string \| `null` | Active `--level` value (`INFO`/`WARN`/`ERROR`) |
| `since` / `until` | string \| `null` | Active date bounds, echoed back as given |
| `top_messages` | array of `{message, count}` | Most frequent messages, count-descending, alphabetical on ties |
| `entries_per_hour` | array of `{hour, count}` | Chronological (`YYYY-MM-DD HH`) buckets |

## Architecture

The program is a four-stage pipeline. Each stage only talks to the next,
which is what makes every stage independently testable:

```text
            ┌─────────────┐
            │  clap CLI   │  files, --level, --since, --until, --top, --json
            └──────┬──────┘
                   v
   ┌────────────────────────────────────────────────┐
   │ analyze_files  (src/analyze.rs)                │
   │  validate filters once, then per file:         │
   │    stream lines (BufReader::lines)             │
   │      └─► parse_line (src/log.rs, one Regex)    │
   │            ├─ None  ─► skipped_lines += 1      │
   │            └─ entry ─► Filters::accepts?       │
   │                          └─► LogStats::record  │
   │                counters + HashMap (messages)   │
   │                + BTreeMap (hours, sorted)      │
   └──────────────────────┬─────────────────────────┘
                          v
   ┌────────────────────────────────────────────────┐
   │ render_text / render_json  (src/report.rs)     │
   └──────────────────────┬─────────────────────────┘
                          v
                       stdout
```

### Module map

| File | Responsibility | Key items |
| --- | --- | --- |
| `src/main.rs` | CLI definition (clap derive), wiring, exit codes | `Cli`, `run()`, `main()` |
| `src/log.rs` | Pure parsing — “is this line a log entry?” (no I/O) | `LogLevel`, `LogEntry`, `parse_line`, `is_valid_timestamp` |
| `src/analyze.rs` | Streaming reader + aggregation into totals | `Filters`, `LogStats`, `analyze_files`, `MessageCount`, `HourCount` |
| `src/report.rs` | Turning totals into text or JSON (returns `String`) | `render_text`, `render_json` |
| `tests/cli.rs` | End-to-end tests against the real compiled binary | — |

### How one line flows through the program

1. **Open & stream** — each file is opened once and read through a
   `BufReader`; `lines()` yields one owned `String` per iteration and
   discards it before the next read. Only one file is open at a time.
2. **Parse** — a single regex (compiled once per run, reused for every
   line) captures date, time, level, and message. No match ⇒ the line is
   *skipped* and counted; nothing crashes.
3. **Filter** — `Filters::accepts(&entry)` checks the optional level and
   the inclusive date bounds. Date comparison is plain string
   comparison: zero-padded timestamps sort lexicographically in
   chronological order, so this is exact.
4. **Aggregate** — passing entries are folded into `LogStats`: counters,
   a `HashMap` of message counts, and a `BTreeMap` of hour counts. The
   entry's message `String` is *moved* into the map — no clones.
5. **Render** — after all files are processed, the summary is rendered
   as text or JSON and printed once by `main`.

### Design decisions

| Choice | Why |
| --- | --- |
| `BufReader::lines()` streaming | Constant memory for any file size; lines are never stored |
| Regex compiled **once**, reused per line | Building a `Regex` is the expensive part; matching with `&re` is cheap |
| `HashMap<String, usize>` for messages | Average O(1) counting per distinct message |
| `BTreeMap<String, usize>` for hours | Iterates in key order, and `"YYYY-MM-DD HH"` sorts chronologically — sorted output with no sorting step |
| Alphabetical tie-break in `--top` | `HashMap` iteration order is randomised; without a total order, output (and tests) would change between runs |
| String comparison for `--since`/`--until` | Exact for zero-padded timestamps, allocation-free, no date crate needed |
| One `Filters` struct, borrowed (`&str`) | New filters compose inside `accepts()` instead of growing a parameter list; `Copy`, so passing it costs nothing and the CLI keeps owning its strings |
| `Filters::validate()` before opening files | Bad user input fails fast with a message naming the flag, not a confusing mid-run error |
| Renderers return `String` | Testable without capturing stdout; `main` owns all printing and exit codes |
| `anyhow` + `context(...)` at I/O boundaries | Errors say *which file* failed and *why* (with the OS error chained below); no `unwrap` in production code |

### Error handling philosophy

The program distinguishes three kinds of “bad”, each handled differently:

| Situation | Example | Handling |
| --- | --- | --- |
| Malformed *content* | `this is not a log line` | Expected in real logs → count as skipped, keep going |
| Invalid *filter values* | `--since 2026-12-26`, inverted range | Usage error → fail fast before opening files, exit `1` |
| I/O *failure* | Missing or unreadable file | Fatal → `anyhow` error with context + cause, exit `1` |

Production code contains no `unwrap`/`expect` (`Option::?` and `.get()`
do the early-return work instead); those appear only in tests, where a
panic is a failing test — exactly the point.

### Performance notes

- **Time:** O(n) over input lines, plus sorting the *distinct* messages
  once at the end (for `--top`).
- **Memory:** O(distinct messages + distinct hours) for the summary,
  plus one transient line at a time. A 10 GB log uses the same working
  set as a 10 KB log.

## Project structure

```text
.
├── .github/workflows/ci.yml   # CI: fmt check, clippy, tests, release build
├── Cargo.toml / Cargo.lock    # crate manifest + pinned dependency versions
├── LICENSE                    # MIT
├── README.md                  # this file
├── LEARNING_GUIDE.md          # architecture deep-dive, ownership notes,
│                              #   interview Q&A, feature options
├── samples/
│   ├── app.log                # demo input (11 valid lines, 1 malformed)
│   └── db.log                 # second demo file for multi-file runs
├── src/
│   ├── main.rs                # clap CLI definition + program glue
│   ├── log.rs                 # LogLevel, LogEntry, parse_line (+ unit tests)
│   ├── analyze.rs             # streaming reader, Filters, LogStats (+ unit tests)
│   └── report.rs              # text/JSON renderers (+ unit tests)
├── tests/
│   └── cli.rs                 # end-to-end tests against the real binary
└── web/
    └── index.html             # static demo page (live in-browser analyser)
```

## Development

Prerequisites: Git and a stable Rust toolchain (`rustup`, from
<https://rustup.rs>). Verify with `cargo --version`.

| Task | Command |
| --- | --- |
| Build (debug) | `cargo build` |
| Build (release) | `cargo build --release` → `./target/release/log-analyzer` |
| Run | `cargo run -- samples/app.log` |
| Test | `cargo test` |
| Format | `cargo fmt --all` (check only: `cargo fmt --all --check`) |
| Lint | `cargo clippy --all-targets --all-features -- -D warnings` |

```console
cargo build --release
./target/release/log-analyzer samples/app.log --level ERROR
cargo test
```

### What is tested

30 tests (23 unit + 7 end-to-end) cover:

- Parsing valid `INFO`/`WARN`/`ERROR` lines; rejecting garbage, empty
  lines, wrong date shapes, unknown levels, and missing messages
- Counting totals, errors, and skipped lines
- The `--level` filter (including that skipped lines are still counted)
- The `--since`/`--until` filter: inclusive boundary entries one second
  inside/outside the bounds, open-ended ranges, combination with
  `--level`, malformed and inverted ranges rejected with helpful messages
- Top-message ordering, including the alphabetical tie-break and `--top 0`
- Per-hour buckets in time order even when the file is unordered
- Timestamp shape validation for filter arguments
- Empty files producing zeroes instead of crashing
- Several files combining into one report
- Missing files failing with a helpful message (not a panic)
- The real binary end-to-end: text mode, `--json`, date ranges, exit
  codes, and error messages

### Continuous integration

Every push and pull request runs [.github/workflows/ci.yml](.github/workflows/ci.yml):
`cargo fmt --all --check`, `cargo clippy … -D warnings`, `cargo test`,
and a release build on Ubuntu with stable Rust. The commit must pass all
four to be mergeable — the same commands you can run locally (above).

## Web demo

[`web/index.html`](web/index.html) is a self-contained static page with a
live, in-browser version of the same analysis (paste logs, apply
`--level`/`--since`/`--until`/`--top` filters, view text or JSON output).
Nothing leaves the browser.

- **Live:** https://log-analyzer-command-line-tool-web.vercel.app/
- **Self-deploy:** it has no build step — deploy the `web/` folder as-is
  (on Vercel, set the project root directory to `web/`):

[![Deploy with Vercel](https://vercel.com/button)](https://vercel.com/new/clone?repository-url=https://github.com/n06528544-cyber/Log-Analyzer-command-line-tool-&root-directory=web&project-name=log-analyzer)

## Limitations and roadmap

**Known limitations**

- Dates/times are shape-checked only (`2026-99-40` passes) — in log lines
  and in `--since`/`--until` arguments alike. Real calendar validation
  would need a date-handling crate.
- A line containing invalid UTF-8 aborts the run with a read error
  (`BufRead::lines` is UTF-8 based).

**Planned / ideas** (designed in [LEARNING_GUIDE.md](LEARNING_GUIDE.md))

- Keyword search: `--contains TEXT` (case-insensitive, composes with the
  existing filters inside `Filters::accepts`)
- Per-file breakdown section for multi-file reports
- Graceful invalid-UTF-8 handling (count the line as skipped instead of
  aborting)
- Optional real calendar validation of timestamps

## Troubleshooting

- **`error: could not open log file '…'`** — the path doesn't exist
  relative to your current directory. Run from the repo root, or pass a
  correct path (e.g. `samples/app.log`).
- **`invalid --since timestamp …`** — the value must be exactly
  `YYYY-MM-DD HH:MM:SS`, in quotes in your shell:
  `--since "2026-12-26 10:00:00"`.
- **`cargo: command not found`** — install Rust via <https://rustup.rs>,
  then open a new terminal so `cargo` is on your `PATH`.
- **`error: unexpected argument '--level' found`** — don't forget the
  `--` separator when using `cargo run`: `cargo run -- <file> --level ERROR`.

## Contributing

Contributions are welcome. Please:

1. Fork the repo and create a feature branch.
2. Make your change, keeping parsing/analysis/output in separate functions.
3. Run `cargo fmt --all`, `cargo clippy --all-targets --all-features -- -D warnings`,
   and `cargo test` — all must pass (CI runs the same checks).
4. Add tests for new behaviour (see `src/log.rs`, `src/analyze.rs`,
   `tests/cli.rs` for patterns), and update examples here if output changes.
5. Open a pull request describing the change.

No `unwrap`/`expect` in production code paths, please — return `Result`
with context, or `Option` for expected “not a match” outcomes.

## Dependencies

| Crate | Job |
| --- | --- |
| [`clap`](https://crates.io/crates/clap) (derive) | Command-line interface, help text, argument validation |
| [`regex`](https://crates.io/crates/regex) | Recognising well-formed log lines, capturing fields |
| [`serde`](https://crates.io/crates/serde) + [`serde_json`](https://crates.io/crates/serde_json) | JSON output |
| [`anyhow`](https://crates.io/crates/anyhow) | Error handling with context (`could not open …`) |

Exact versions are pinned in `Cargo.lock` for reproducible builds.

## License

MIT — see [LICENSE](LICENSE).
