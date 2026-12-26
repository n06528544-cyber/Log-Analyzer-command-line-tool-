# Log Analyzer

A command-line tool written in **Rust** that reads log files and prints a
summary report: total entries, error count, skipped (malformed) lines, the
most frequent messages, and entries per hour.

Files are **streamed line by line**, so the tool analyses a 10 GB log with
the same memory it uses for a 10 KB one.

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

## Features

- Streaming analysis (constant memory, one line at a time)
- Level filter: `--level ERROR` counts only `ERROR` entries
- Date-range filter: `--since` / `--until` (inclusive, combinable with `--level`)
- Most frequent messages with `--top N` (default `3`), ties broken
  alphabetically so output is deterministic
- Entries per hour, always in chronological order
- Machine-readable output with `--json` (pipe-friendly)
- Analyse **several files at once** and get one combined report
- Malformed lines are counted as *skipped*, never fatal
- Helpful errors: a missing file names the file and the OS reason

## Input format

One entry per line, exactly:

```text
2026-12-26 10:05:40 ERROR Database timeout
│            │        │     └─ message (may contain spaces)
│            │        └─────── level: INFO, WARN or ERROR
│            └──────────────── time: HH:MM:SS
└───────────────────────────── date: YYYY-MM-DD
```

Any line that does not match this shape (blank lines, plain text, unknown
levels such as `DEBUG`, missing messages, …) is counted as a **skipped
line** and processing continues.

> Note: the format is checked, the calendar is not. `2026-99-40 25:61:00`
> matches the shape and is accepted. See *Limitations* below.

## Quick start

Requires a stable Rust toolchain (`cargo`). From the repository root:

```console
cargo run -- samples/app.log
```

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
`--until` are counted). Filters combine: here `--since`/`--until` alone:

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

Two files at once (another personal-feature extra — see
[LEARNING_GUIDE.md](LEARNING_GUIDE.md)):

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

JSON output (for scripts and `jq`):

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

Behaviour worth knowing:

- `--level`, `--since` and `--until` filter **before** counting: with
  `--level ERROR` (or a date window) the totals, top messages and
  per-hour counts all describe only the entries that pass *every* active
  filter. Skipped (malformed) lines have no level or timestamp, so they
  are always counted.
- `--since`/`--until` values must have the exact shape
  `YYYY-MM-DD HH:MM:SS` (the same shape check as the log format itself).
  Bad shapes and inverted ranges (`--since` after `--until`) fail fast
  with a helpful message before any file is opened:
```console
$ cargo run -q -- samples/app.log --since "2026-12-26 11:00:00" --until "2026-12-26 10:00:00"
error: invalid date range: --since '2026-12-26 11:00:00' is after --until '2026-12-26 10:00:00'
```

- `--top 0` shows no messages. A `--top` larger than the number of
  distinct messages simply shows all of them.
- An empty file is valid input: the report shows zeroes and `(none)`
  placeholders instead of crashing.
- A missing or unreadable file exits with a non-zero status and a message
  like:

```console
$ cargo run -q -- nope.log
error: could not open log file 'nope.log'

Caused by:
    No such file or directory (os error 2)
```

## How it works

```text
            ┌─────────────┐
            │  clap CLI   │  files, --level, --top, --json
            └──────┬──────┘
                   v
   ┌────────────────────────────────────────────┐
   │ analyze_files  (src/analyze.rs)            │
   │  for each file: stream lines (BufReader)   │
   │    └─► parse_line (src/log.rs, regex)      │
   │          ├─ None  ─► skipped_lines += 1    │
   │          └─ entry ─► Filters::accepts?     │
   │                        └─► LogStats::record│
   │              counters + HashMap messages   │
   │              + BTreeMap hours (sorted!)    │
   └────────────────────┬───────────────────────┘
                        v
   ┌────────────────────────────────────────────┐
   │ render_text / render_json (src/report.rs)  │
   └────────────────────┬───────────────────────┘
                        v
                     stdout
```

Design choices, briefly:

| Choice | Why |
| --- | --- |
| `BufReader::lines()` streaming | Constant memory for any file size; lines are never stored |
| Regex compiled **once**, reused per line | Building a `Regex` is the expensive part, matching is cheap |
| `HashMap<String, usize>` for messages | O(1) counting per distinct message |
| `BTreeMap<String, usize>` for hours | Iterates in key order, and `"YYYY-MM-DD HH"` sorts chronologically — sorted output for free |
| Alphabetical tie-break in `--top` | HashMap order is random; without it output (and tests) would flap |
| String comparison for `--since`/`--until` | Zero-padded timestamps sort chronologically as strings — exact, allocation-free, no date crate needed |
| Renderers return `String` | Testable without capturing stdout; `main` owns all printing |
| `anyhow` + `context(...)` at I/O boundaries | Errors say *which file* failed and *why*; no `unwrap` in production code |

## Project structure

```text
.
├── Cargo.toml
├── README.md
├── LEARNING_GUIDE.md      # architecture, ownership notes, interview prep
├── samples/
│   ├── app.log            # demo input (11 valid lines, 1 malformed)
│   └── db.log             # second demo file for multi-file runs
├── web/
│   └── index.html         # static demo page (live in-browser analyser;
│                          # deploy to Vercel with root directory `web/`)
├── src/
│   ├── main.rs            # clap CLI definition + program glue
│   ├── log.rs             # LogLevel, LogEntry, parse_line (+ unit tests)
│   ├── analyze.rs         # streaming reader + LogStats (+ unit tests)
│   └── report.rs          # text/JSON renderers (+ unit tests)
└── tests/
    └── cli.rs             # end-to-end tests against the real binary
```

## Development

```console
cargo build                 # debug build
cargo build --release       # optimised build -> ./target/release/log-analyzer
cargo run -- samples/app.log
cargo test                  # unit + integration tests
cargo fmt --all             # format the code
cargo fmt --all --check     # check formatting (CI does this)
cargo clippy --all-targets --all-features -- -D warnings
```

Examples used above were verified against the test suite; the project is
built, linted and tested in GitHub Actions on every push (see
`.github/workflows/ci.yml`).

### What is tested

- Parsing valid `INFO`/`WARN`/`ERROR` lines; rejecting garbage, empty
  lines, wrong date shapes, unknown levels and missing messages
- Counting totals, errors and skipped lines
- The `--level` filter (including that skipped lines are still counted)
- The `--since`/`--until` date-range filter: inclusive boundary entries,
  open-ended ranges, combination with `--level`, malformed and inverted
  ranges rejected with helpful messages
- Top-message ordering, including the alphabetical tie-break and `--top 0`
- Per-hour buckets coming out in time order even if the file is unordered
- Empty files producing zeroes instead of crashing
- Several files combining into one report
- Missing files failing with a helpful message (not a panic)
- The real binary end-to-end: text mode, `--json --level`, date ranges,
  exit codes and error messages

## Limitations & future ideas

- Dates/times are shape-checked only (`2026-99-40` passes) — in log
  lines and in `--since`/`--until` arguments alike. Real calendar
  validation would need a date-handling crate.
- A line containing invalid UTF-8 aborts the run with a read error
  (`BufRead::lines` is UTF-8 based). Handling that gracefully — counting
  the line as skipped — is a good next improvement.
- Next feature idea, designed and interview-ready in
  [LEARNING_GUIDE.md](LEARNING_GUIDE.md): keyword search (`--contains`).

## Dependencies

| Crate | Job |
| --- | --- |
| [`clap`](https://crates.io/crates/clap) (derive) | Command-line interface |
| [`regex`](https://crates.io/crates/regex) | Recognising well-formed log lines |
| [`serde`](https://crates.io/crates/serde) + [`serde_json`](https://crates.io/crates/serde_json) | JSON output |
| [`anyhow`](https://crates.io/crates/anyhow) | Error handling with context |

## Web demo

[`web/index.html`](web/index.html) is a self-contained static page with a
live, in-browser version of the same analysis (paste logs, apply
`--level`/`--since`/`--until`/`--top` filters, view text or JSON output).
It has no build step: deploy the `web/` folder as-is (on Vercel, set the
project root directory to `web/`):

[![Deploy with Vercel](https://vercel.com/button)](https://vercel.com/new/clone?repository-url=https://github.com/n06528544-cyber/Log-Analyzer-command-line-tool-&root-directory=web&project-name=log-analyzer)

## License

MIT — see [LICENSE](LICENSE).
