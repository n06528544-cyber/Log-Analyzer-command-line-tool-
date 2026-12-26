# Learning Guide — how this Log Analyzer works (and how to talk about it)

This guide is your interview preparation. The public-facing tour is in
[README.md](README.md); this file explains *why* the code is shaped the
way it is, with special attention to **ownership and borrowing** — the
topic interviewers love most with Rust beginners.

Reading order for the code: `src/main.rs` → `src/log.rs` →
`src/analyze.rs` → `src/report.rs` → `tests/cli.rs`.

---

## 1. Architecture and data flow

The program is a pipeline with four stages. Each stage only knows about
the stage after it, which is what makes every stage testable on its own:

```text
CLI args                     (src/main.rs, clap derive)
   │  files: Vec<PathBuf>, level/since/until filters,
   │  top: usize, json: bool
   v
analyze_files(&files, filters) ─ streaming stage (src/analyze.rs)
   │  for each file ─► BufReader ─► lines() ─► parse_line(&line, &regex)
   │       ├─ None (malformed) ─► stats.skipped_lines += 1
   │       └─ Some(entry) ─► Filters::accepts? ─► stats.record(entry)
   v
LogStats                     (the whole input, summarised)
   │  total_entries, errors, skipped_lines   (plain counters)
   │  message_counts:     HashMap<String, usize>
   │  entries_per_hour:   BTreeMap<String, usize>   (sorted keys!)
   v
render_text / render_json    (src/report.rs) ─► String ─► stdout
```

| Module | Responsibility | Public items |
| --- | --- | --- |
| `main.rs` | CLI definition, wiring, exit codes | `Cli`, `run()`, `main()` |
| `log.rs` | "Is this line a log entry?" — pure parsing, no I/O | `LogLevel`, `LogEntry`, `parse_line`, `LOG_LINE_PATTERN` |
| `analyze.rs` | "Read files, fold entries into totals" | `LogStats`, `MessageCount`, `HourCount`, `Filters`, `analyze_files` |
| `report.rs` | "Turn totals into text or JSON" | `render_text`, `render_json` |

Three design rules worth saying out loud in an interview:

1. **Parsing is separate from I/O.** `parse_line` takes a `&str` and
   returns an `Option`. It knows nothing about files, so its tests need
   no files at all.
2. **Analysis keeps summaries, not lines.** Memory grows with the number
   of *distinct messages/hours*, not with the size of the input.
3. **Rendering returns data (`String`), printing happens once in
   `main`.** You can unit-test the exact output format without
   capturing stdout. (The binary itself is still covered by end-to-end
   tests in `tests/cli.rs`.)

### Error philosophy — two kinds of "bad"

| Situation | Example | Handling |
| --- | --- | --- |
| Malformed *content* | `this is not a log line` | Domain event → `skipped_lines += 1`, keep going |
| I/O *failure* | file missing, unreadable | Fatal → `anyhow` error with context, exit code 1 |

That distinction is a deliberate design decision. A log file in the wild
*will* contain half-written or foreign lines; crashing on them would make
the tool useless. A missing file, on the other hand, means the user asked
for something impossible — stop and say why.

---

## 2. Project setup and `Cargo.toml`

```toml
[package]
name = "log-analyzer"
version = "1.0.0"
edition = "2021"
description = "A fast, streaming command-line log analyzer written in Rust"
license = "MIT"

[dependencies]
anyhow = "1"
clap = { version = "4", features = ["derive"] }
regex = "1"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
```

- `edition = "2021"` — the stable, widely supported edition. (New
  projects today may pick 2024; 2021 keeps tutorials and teammates
  compatible.)
- **clap with `derive`** — the CLI struct is the documentation:
  `#[derive(Parser)]` turns field names/types into flags, help text and
  validation. `--top` gets `default_value_t = 3`, `--level` becomes
  `Option<LogLevel>` because the field type is `Option<_>`.
- **regex** — one compiled `Regex` recognises the whole line shape and
  captures date, time, level and message in a single pass.
- **serde + serde_json** — `#[derive(Serialize)]` on the report structs;
  serde_json handles the actual JSON text. Field order in the struct is
  field order in the JSON.
- **anyhow** — `Result` + `.context("could not open log file 'x'")`
  attaches a human sentence to a low-level OS error, and `?` propagates
  it up to `main`, which prints the whole chain.

A binary crate should commit its `Cargo.lock` (this repo does): it pins
the exact dependency versions the tests passed with, so `cargo run`
behaves the same on every machine.

---

## 3. The code, part by part

Deliberately in dependency order. The full, commented source lives in
`src/`; this section is the guided tour.

### 3.1 `src/log.rs` — parsing

**`LogLevel`** is a plain enum with three unit variants. It derives
`Copy` (it holds no data, so copying is just copying two bits — no heap,
nothing to clean up), `PartialEq` (for `entry.level == want`), `Serialize`
with `#[serde(rename_all = "UPPERCASE")]` so JSON says `"ERROR"`, not
`"Error"`.

**`FromStr`** is implemented manually, case-insensitively. One
implementation serves *two* callers:

- `parse_line` (proves a level in a file is valid), and
- clap, which automatically uses `FromStr` for the `--level` argument.

One source of truth = the CLI and the file format can never disagree.
(Clap's `ValueEnum` derive is the alternative; we chose `FromStr` so
that `--level error`, `--level Error` and `--level ERROR` all work, and
so the parser reuses exactly the same code.)

**`LogEntry`** owns three fields. `timestamp` and `message` are `String`,
not `&str`, because regex captures borrow from the input line — and the
analyzer throws each line away after processing it. An entry that
outlives its line must own its text. This is the single most important
ownership idea in the project; see §4.

**`hour()`** returns `&self.timestamp[..13]` — a borrow, zero copy.
Slicing at byte 13 is safe because the regex guarantees bytes 0–12 are
ASCII (`2026-12-26 10`), and ASCII is always on a char boundary.

**`parse_line(line: &str, re: &Regex) -> Option<LogEntry>`**:

```rust
let captures = re.captures(line)?;
let level = LogLevel::from_str(captures.get(3)?.as_str()).ok()?;
Some(LogEntry { /* owned copies out of the captures */ })
```

- `?` on `Option` inside a function returning `Option` means "if `None`,
  return `None` from the whole function". Three `?`s replace what would
  otherwise be nested `match`es or `unwrap()`s — and nothing can panic.
- `captures.get(n)?` is used instead of `captures[n]`: indexing can
  panic, `.get()` cannot. Defensive, cheap, idiomatic.
- `.ok()?` converts `Result<_, String>` into `Option<_>`, discarding the
  error *message* — correct here, because for a malformed line the
  caller only needs to know "skipped", not why. (The detailed message
  still exists for CLI misuse, via clap.)

### 3.2 `src/analyze.rs` — streaming + counting

**`analyze_files`** compiles the regex **once**, before the file loop,
and lends it to every `parse_line` call as `&Regex`. Regex construction
is the expensive part; matching with `&re` is cheap and needs no
mutating access, so sharing one borrow across the whole run is free.

**`Filters`** bundles everything that decides whether an entry counts:
an optional level plus optional `since`/`until` timestamp bounds. It is
`Copy` and borrows the CLI's argument strings (`Option<&'a str>` built
with `as_deref()` in `main`), so constructing it clones nothing.
`filters.validate()` runs first in `analyze_files` — malformed shapes
and inverted ranges are usage errors that fail fast, before any file is
opened, with messages naming the offending flag. Then, per entry,
`filters.accepts(&entry)` applies every active filter as plain string
comparisons. That works because zero-padded `YYYY-MM-DD HH:MM:SS`
timestamps sort lexicographically in chronological order — the format's
invariant does the work of a date library, allocation-free. Bounds are
inclusive: exactly-at-`since` and exactly-at-`until` entries count
(tested with entries one second outside each bound).

Each file is opened with `File::open(...).with_context(...)` and wrapped
in a `BufReader`. `reader.lines()` then yields one owned `String` per
iteration. The line is borrowed by `parse_line`, the resulting entry is
either counted (and consumed) or dropped, and the line `String` is freed
at the end of the iteration. Peak memory per line is constant.

**`LogStats::record(entry: LogEntry)`** is where ownership gets
interesting — it *consumes* the entry:

```rust
let hour = entry.hour().to_owned();              // borrow → owned copy
*message_counts.entry(entry.message).or_insert(0) += 1;  // MOVE the message
*entries_per_hour.entry(hour).or_insert(0) += 1;
```

- The hour is copied into an owned `String` *first*, because after
  `entry.message` is moved out (a **partial move**), borrowing the whole
  entry again (`entry.hour()`) is no longer allowed. The compiler
  enforces the order; the comment in the code warns future editors.
- The message `String` is **moved** into the `HashMap` key — first
  occurrence pays one allocation (already paid by the parser), later
  occurrences pay nothing beyond the hash lookup; the duplicate parsed
  `String` is dropped. Compare: cloning here would allocate per line.
- The `entry().or_insert(0)` API does the lookup once instead of
  `contains_key` + insert (two lookups, and a race-prone pattern in
  general).
- Hours go in a **`BTreeMap`**: it iterates in sorted key order, and
  `"2026-12-26 10"` strings sort chronologically (zero-padded fields!).
  So "entries per hour in time order" needs no sorting step at all.

**`top_messages(&self, n)`** borrows the stats (doesn't consume them —
they're still needed for the other sections), clones message strings
into a fresh `Vec<MessageCount>`, sorts by count descending with an
**alphabetical tie-break**, then `truncate(n)`s. The tie-break matters:
`HashMap` iteration order is intentionally randomised per run, and
without it the output — `--top` across a tie, and the tests — would
change between runs. Deterministic output is a feature.

### 3.3 `src/report.rs` — rendering

`build_report` assembles one plain-data `Report` struct (owned `Vec`s,
cloned out of the stats) used by both renderers. `render_text` builds a
`String` with `push_str(&format!(...))` — note: *no* `expect` on
`writeln!`-to-String; why crash-proof the infallible instead of just
building the string directly? `render_json` is one
`serde_json::to_string_pretty(&report)?` — errors propagate as
`anyhow::Error` rather than being `unwrap()`ed, even though serialising
this data realistically cannot fail.

### 3.4 `src/main.rs` — glue

`Cli::parse()` owns all of the argument data. `run()` lends
`&cli.files` to the analyzer and borrows `&stats` for rendering —
`main` never gives ownership away, it just prints the resulting
`String`. On error, `main` prints `{error:?}` (anyhow's *Debug* output
is the human chain: context line, blank line, `Caused by:` + OS error)
and exits with status 1. Plain `{error}` would print only the outermost
sentence and hide *why* the file couldn't be opened.

---

## 4. Ownership & borrowing cheat-sheet (the interview core)

| Function | Takes | Returns | Why this shape |
| --- | --- | --- | --- |
| `parse_line(&str, &Regex)` | two borrows | owned `LogEntry` | Input line is transient, output must outlive it; regex reused for thousands of lines |
| `LogLevel::from_str(&str)` | borrow | owned `Result<LogLevel, String>` | `to_ascii_uppercase()` allocates a new `String`; caller's text untouched |
| `analyze_files(&[P], Filters<'_>)` | borrow of path list; `Copy` filter view (`&str` bounds into the CLI's strings) | owned `LogStats` (wrapped in `Result`) | CLI owns args for the whole run; stats are newly built data |
| `Filters::accepts(&self, &LogEntry)` | two borrows, called per entry | `bool` | Borrowing the entry to test it, then the caller *moves* it into `record` — sequential, conflict-free |
| `is_valid_timestamp(&str)` | borrow | `bool` | Shape-checks `--since`/`--until` with zero allocation, reusing the parser's definition of a timestamp |
| `LogStats::record(LogEntry)` | **owns** the entry | `()` (mutates `self`) | Entry is dismantled into counters; message moves into the map, zero extra clone |
| `top_messages(&self, …)` | borrow | owned `Vec<MessageCount>` | Stats must survive for other report sections; report data is its own snapshot |
| `render_text(&LogStats, …)` | borrows | owned `String` | Rendering must not consume the data; the string is the product |
| `LogEntry::hour(&self)` | borrow | `&str` borrow of `self` | Zero-copy slice; valid for exactly as long as the entry lives |

Concepts to be able to define with an example from *this* code:

- **Move** — `record(entry)` and `entry.message` into the HashMap. After
  a move, the old variable is gone; the compiler won't let you use it.
  Moving is what makes "no clone needed" safe to prove.
- **Copy** — `LogLevel` is `Copy`: `level_filter` and `entry.level` can
  be used repeatedly after being "passed". Only possible because the
  enum owns no heap data.
- **Borrow (`&`)** — shared, read-only access: `&line`, `&regex`,
  `&stats`, `&cli.files`. Many borrows may coexist; the data stays
  owned by its creator.
- **Partial move** — moving one field (`entry.message`) out of a struct:
  remaining fields are still usable, but the whole struct is not. That's
  why `hour` is extracted first in `record`.
- **`?` in two flavours** — in `Result` functions it stops and returns
  the error; in `Option` functions it stops and returns `None`. Same
  operator, same idea: "bail out of this function with the failure I
  already have".
- **Lifetimes without the word being scary** — every borrow above has
  an obvious owner whose lifetime covers the use: the line `String`
  lives for one loop iteration and `parse_line` never returns a borrow
  of it; `&stats` lives inside `run()` while rendering happens. The
  compiler checks these stories; you write them once in the signatures.

Design-rule recap for the whole project: **no `unwrap`/`expect` outside
tests.** Production failures are `Result`s with context; expected
"not a log line" outcomes are `Option`s. Tests may `expect` freely —
a panicking test is a failing test, which is exactly the point.

---

## 5. Sample input and exact expected output

`samples/app.log`:

```text
2026-12-26 10:05:40 INFO Server started
2026-12-26 10:06:02 INFO User alice logged in
2026-12-26 10:07:15 WARN Disk space low
2026-12-26 10:12:44 ERROR Database timeout
2026-12-26 10:15:03 ERROR Database timeout
2026-12-26 10:20:31 INFO Request completed
this line is not a log line
2026-12-26 11:02:10 WARN Disk space low
2026-12-26 11:05:55 ERROR Database timeout
2026-12-26 11:09:20 INFO Server started
2026-12-26 11:30:00 ERROR Connection refused
2026-12-26 11:45:12 INFO Request completed
```

`cargo run -- samples/app.log` (exact):

```text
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

How to read the tie: three messages occur twice (`Disk space low`,
`Request completed`, `Server started`). Only two fit in `--top 3`, and
the alphabetical tie-break picks `Disk…` and `Request…`, leaving
`Server started` out. `--top 4` would include it. This determinism is
deliberate and tested.

`--level ERROR` on the same file: total 4, errors 4, skipped 1, top =
`Database timeout` ×3 then `Connection refused` ×1, hours 10→2, 11→2.
(Filtering happens *before* counting; malformed lines have no level and
are always counted as skipped.)

An empty file yields zeroes and `(none)` placeholders — run
`touch empty.log && cargo run -- empty.log` to see it.

---

## 6. Build, run and test commands

```console
cargo run -- samples/app.log                        # quick run (debug)
cargo run -- samples/app.log --level ERROR --top 5  # filtered, top 5
cargo run -- samples/app.log --since "2026-12-26 10:10:00" --until "2026-12-26 11:10:00"
cargo run -- samples/app.log samples/db.log         # multi-file report
cargo run -q -- samples/app.log --json              # JSON only, quiet cargo
cargo test                                          # all tests
cargo fmt --all                                     # format
cargo fmt --all --check                             # format check (CI)
cargo clippy --all-targets --all-features -- -D warnings
cargo build --release                               # ./target/release/log-analyzer
./target/release/log-analyzer samples/app.log       # run the release binary
```

`cargo run -q` matters in examples: without `-q`, cargo's own progress
messages go to *stderr* (stdout stays clean, so piping JSON still works,
but `-q` keeps examples tidy).

---

## 7. README

[README.md](README.md) is the public document: features, usage, verified
example output, the architecture diagram, development commands and
limitations. Keep it in sync with the binary's behaviour — if you change
output format, update README examples *and* the tests that pin them.

---

## 8. Make it your own — pick your personal feature

The core spec is implemented, including **Option A** (multi-file) as a
worked example and **Option B** (date-range filtering) — the feature
chosen for this project, implemented and tested end to end. Option C
(keyword search) remains designed below as the next step whenever you
want it.

### Option A — Analyse several files at once ✅ implemented as the worked example

```console
cargo run -- samples/app.log samples/db.log
```

- **Change:** `files: PathBuf` → `files: Vec<PathBuf>` in clap; loop in
  `analyze_files` over `&[P]`; aggregate into one `LogStats`.
- **Why it's neat:** the counters/maps merge naturally — no new data
  structures. Each file is opened (and error-contexted) separately, one
  handle at a time, so memory stays flat.
- **Interview angle:** extending a CLI without breaking the single-file
  case; generic `P: AsRef<Path>` so `PathBuf`/`&Path`/`&str` all work.
- **Test:** `several_files_are_combined_into_one_report`.

### Option B — Date/time range filter (`--since` / `--until`) ✅ chosen & implemented

```console
cargo run -- samples/app.log --since "2026-12-26 10:10:00" --until "2026-12-26 11:10:00"
```

- **Design (as built):** one `Filters` struct (`level`, `since`,
  `until`) is used for *all* filtering — it replaced the lone
  `Option<LogLevel>` parameter, so new filters compose instead of
  piling up parameters. Bounds are `Option<&str>` borrowed from the
  CLI arguments via `as_deref()`; the struct is `Copy`, so passing it
  around is free and `main` stays the single owner of the strings.
- **The core trick:** validate each bound's *shape* once
  (`is_valid_timestamp` in `log.rs`, hand-checked byte positions — no
  regex, no allocation, same definition of "timestamp" as the parser).
  Because timestamps are zero-padded `YYYY-MM-DD HH:MM:SS`,
  **lexicographic string order == chronological order**, so
  `entry.timestamp >= since && entry.timestamp <= until` is exact.
- **Fail fast:** `Filters::validate()` runs before any file is opened.
  Malformed values and inverted ranges (`--since` after `--until`)
  produce errors naming the flag, e.g.
  `invalid date range: --since '…' is after --until '…'`.
- **Where it slots in:** `Filters::accepts(&entry)` next to the level
  check in `analyze_files` — after parsing (valid timestamp guaranteed
  by the regex), before `record`. Inclusive on both ends.
- **Tests:** `date_range_bounds_are_inclusive` (entries exactly on both
  bounds count; one second outside does not), open-ended
  `since`-only/`until`-only ranges, composition with `--level`,
  malformed and inverted ranges rejected — plus end-to-end CLI tests
  for the JSON output and error messages.
- **Interview angle:** exploiting a format invariant instead of pulling
  in a date crate; designing a small `Copy` filter type that borrows
  instead of cloning; validating user input at the boundary, once,
  with messages that name the flag.

### Option C — Keyword search (`--contains TEXT`)

```console
cargo run -- samples/app.log --contains timeout      # case-insensitive
```

- **Design:** lowercase both sides once per entry (or use a
  case-insensitive regex built once); predicate:
  `entry.message.to_lowercase().contains(&needle)`.
- **Where it slots in:** same filter stage as `--level`; composes with
  it (`--level ERROR --contains database`).
- **Edge cases to test:** empty needle (matches everything — decide if
  that's an error), needle with spaces, non-matching keyword → zeroes.
- **Interview angle:** composing filters; the cost of per-line
  allocation vs. building a lowercased needle once.

| | A: multi-file | B: date range | C: keyword |
| --- | --- | --- | --- |
| New CLI surface | positional `Vec` | two `Option<String>` | one `Option<String>` |
| Core concept taught | aggregation, generics | string-order invariant, boundaries | predicate composition |
| Risk | lowest (done) | medium (done — validation included) | low |
| "Wow" in interview | ★★☆ | ★★★ | ★★☆ |

Status: **A** and **B** are implemented and tested. **C** is the next
step whenever you want it (it slots into `Filters::accepts` the same
way), as is a per-file breakdown inside A.

---

## 9. Five likely interview questions (with model answers)

**Q1. Why stream the file instead of `read_to_string` and splitting?**

`read_to_string` holds the entire file in memory — fine for samples,
deadly for a 2 GB production log. `BufReader::lines()` yields one line
at a time; peak memory is the longest line (transient) plus our summary
counters, i.e. independent of file size. Trade-off: we pay a `String`
allocation per line, which is exactly the line we must parse anyway.
Honest follow-up: our counters still grow with distinct messages, and
`lines()` rejects invalid UTF-8 — both noted in the README limitations.

**Q2. When do you use `HashMap` vs `BTreeMap` here?**

Message counting needs fast insert/lookup and no order: `HashMap`,
average O(1). Hour buckets must be *reported* in chronological order:
`BTreeMap` keeps keys sorted (O(log n) per insert), and since our keys
are zero-padded timestamps, sorted order is time order — the sort step
disappears. Knowing which structure matches the *access pattern* is the
point; neither is "better" in the abstract.

**Q3. Where does ownership/borrowing show up in this code?**

Three places: (1) `parse_line(&str, &Regex) -> LogEntry` — borrows in,
owned Strings out, because captures can't outlive the line; (2) the
regex is compiled once and shared by reference — `&Regex` is shareable
because matching needs no `&mut`; (3) `record(entry)` *moves* the entry
so its message `String` moves into the HashMap key — after that partial
move we can't borrow the entry whole again, which is why the hour key
is extracted first. If an interviewer asks "why not just clone?", the
answer is: cloning works in 4 lines of code and allocates per line;
the move version is the same code with zero copies, proven safe by the
borrow checker.

**Q4. How are errors handled? Why isn't a malformed line an error?**

Because they're different *kinds* of failure. I/O failures (missing
file) abort with `anyhow` context: `could not open log file 'x'` +
`Caused by: No such file or directory (os error 2)`, exit code 1.
Malformed lines are expected in real logs, so the parser returns
`Option` (`None` ⇒ skipped counter) — the *domain* decides, the code
structure follows. And there is no `unwrap` outside tests: `?` on
`Option`/`Result` does the early-return work, `.get()` avoids indexing
panics, and errors are returned to `main`, the one place that knows how
to present them.

**Q5. How is this tested, and what would you improve next?**

Three layers: unit tests per module (parser accept/reject cases;
counting, filtering, tie-break ordering, empty file, multi-file merge;
renderers checked by re-parsing the JSON and by substring assertions),
integration tests that run the real binary via
`CARGO_BIN_EXE_log-analyzer` (exit codes, stderr text, `--json`
end-to-end), and CI running `cargo fmt --check`, `cargo clippy …
-D warnings` and `cargo test` on every push. Next improvements, in
order: keyword search (Option C above — it slots into
`Filters::accepts`), graceful handling of invalid-UTF-8 lines (count
as skipped instead of aborting), and real calendar validation of
timestamps.

Bonus follow-up they may ask — *"Why is the top-messages output
deterministic even though HashMap order is random?"* Because we sort by
`(count desc, message asc)`; the alphabetical tie-break is a total
order, so the result is identical on every run. Mentioning this
unprompted scores well.

---

## 10. Glossary (plain English)

- **Owned (`String`, `Vec`, `LogEntry`)** — has a clear owner responsible
  for freeing it when it's done.
- **Borrow (`&T`)** — temporary, read-only look at someone else's data.
- **Move** — ownership transfers; the old owner can't use it anymore.
- **`Copy`** — a cheap implicit clone for simple data (`LogLevel`, `usize`).
- **`Option<T>`** — either a value or *nothing* (`None`). Used for
  "maybe a valid log line".
- **`Result<T, E>`** — success value or an error to handle/propagate.
- **Streaming** — processing input in small pieces instead of loading
  everything first.
- **`?`** — "if this failed, stop my function and hand the failure to my
  caller; otherwise give me the good value".

Keep this guide open while you read the source once, then try to explain
§9 out loud. If you can answer Q3 without looking, you're ready.
