# hume-scheme

HUME's own Scheme interpreter. It implements R7RS-small, the current Scheme standard,
with two limits: a continuation can only escape, never be re-entered, and numbers are
64-bit integers and floats. [`docs/R7RS.md`](../docs/R7RS.md) has the target, the
design and the plan.

## Why it exists

HUME's plugins and configuration run on Steel, a Scheme interpreter maintained
elsewhere. This one exists for two reasons.

- **To learn.** A Scheme written from the language report up, reader, macro expander,
  compiler, virtual machine and garbage collector, in safe Rust with no dependency past
  `std` and `rustc-hash`.
- **For control.** A bug in someone else's interpreter means waiting for a release or
  carrying a patched copy. With its own, HUME fixes the bug when it finds it, and shapes
  the interpreter's interface around what the editor needs.

HUME moves its scripting onto it only if that costs no speed, which the benchmarks
below check ([later steps](../docs/R7RS.md#later-steps)).

## Built for an editor

An editor runs a short script on each keystroke or other event, and the user notices
every pause. The garbage collector, which frees the memory scripts are done with, is
designed so that a typical editor session stays fast, with pauses too short to notice.

- Most collections look only at the last 4 MiB allocated, so they take under a
  millisecond however much data the editor holds: at most 0.9 ms in a measured session
  with 33 MiB of live data.
- A full collection, which also frees old data, grows with the data: 7 to 14 ms at
  33 MiB. It is rare, and the program embedding the interpreter can run it while the
  user isn't typing, as HUME will once it moves onto hume-scheme.

Batch programs that keep large data alive for a while pay with up to a quarter more
instructions (the list map/reverse row below). [The Scheme heap](../docs/learning/scheme-heap.md)
explains the design.

## Tests

```
cargo test -p hume-scheme
```

Each module has unit tests beside it. `tests/conformance/` runs chibi-scheme's R7RS
test suite, kept in `tests/r7rs/` one file per section of the report, except the cases
its skip list names with a reason. `tests/srfi/` holds chibi-scheme's SRFI tests, run
the same way.

## Benchmarks

```
cargo bench -p hume-scheme --bench vm
```

The bench checks that moving HUME onto hume-scheme costs no speed. Each workload in
`benches/vm/workloads.rs` runs on three engines:

- **eval**: typed into the interactive environment (the REPL), with the embedder's
  native procedures defined.
- **program**: as a library an R7RS program imports.
- **Steel**: stock Steel 0.8.3, which runs HUME's scripting today.

Reading the table:

- **Mi**: millions of instructions retired per run. Compare these: they repeat from run
  to run and barely move with machine load.
- **Mc**: millions of cycles per run, counted as Mi is. Two engines that retire the same
  instructions can take different times, and this column shows it.
- **ms**: the median run's wall time, which moves with load and battery. The last
  column, Steel's time over the program engine's, stays comparable.
- Each engine runs each workload five times (`RUNS` changes it) in a process of its own,
  less the cost of a process that only sets up. The startup row is one start, measured
  against a process with half as many starts.
- **n/a**: the engine cannot run the workload. Steel lacks something it uses, or the
  program engine lacks the embedder's natives.
- The hume-scheme engines must agree on every value, or the bench fails; a Steel value
  that differs is listed under the table. The counts come from macOS's
  `/usr/bin/time -l`, so the bench runs on macOS only.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-03, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.1 | 0.04 | 0.7 | 0.1 | 0.04 | 955.8 | 236.2 | 58.18 | 1502.2 |
| fib 27 | 296.1 | 47.4 | 11.74 | 296.3 | 45.7 | 11.10 | 555.9 | 102.9 | 25.52 | 2.3 |
| tak 18 12 6 x10 | 289.0 | 42.9 | 10.69 | 289.1 | 44.2 | 11.08 | 651.0 | 130.4 | 32.06 | 2.9 |
| sum-loop 5M | 630.1 | 136.5 | 33.42 | 630.2 | 137.3 | 33.50 | 6701.6 | 1024.0 | 253.47 | 7.6 |
| queens 8 x5 | 101.5 | 23.1 | 5.79 | 101.5 | 23.3 | 5.81 | 525.2 | 95.9 | 23.86 | 4.1 |
| list map/reverse 300k | 558.5 | 105.3 | 28.09 | 558.5 | 102.9 | 27.66 | 1654.4 | 302.5 | 74.82 | 2.7 |
| closures 1M | 1463.5 | 260.8 | 64.32 | 1463.5 | 261.5 | 64.22 | 2509.5 | 442.1 | 109.36 | 1.7 |
| strings 100k | 145.7 | 23.0 | 5.12 | 146.0 | 23.2 | 5.04 | 284.2 | 48.1 | 11.74 | 2.3 |
| vectors 100k x20 | 962.0 | 122.3 | 30.39 | 962.1 | 122.5 | 30.35 | 7047.5 | 1114.7 | 276.07 | 9.1 |
| quicksort 100k | 1351.0 | 299.3 | 72.51 | 1350.9 | 298.5 | 72.47 | 9373.8 | 1774.8 | 437.70 | 6.0 |
| deep recursion 10k x100 | 469.2 | 69.5 | 17.30 | 469.3 | 67.8 | 16.97 | 972.5 | 144.4 | 35.87 | 2.1 |
| set! loop 2M | 294.1 | 55.4 | 13.71 | 294.1 | 55.6 | 13.85 | 5039.9 | 775.0 | 190.72 | 13.8 |
| conditionals 200k | 370.3 | 97.3 | 23.76 | 370.4 | 97.4 | 23.77 | 1566.0 | 298.7 | 73.99 | 3.1 |
| variadic + 1M | 351.0 | 48.0 | 12.03 | 351.1 | 48.1 | 11.98 | 1501.3 | 231.7 | 57.61 | 4.8 |
| keyword calls 100k x3 | 817.6 | 147.8 | 36.50 | 817.6 | 146.6 | 36.05 | 3616.7 | 643.0 | 159.20 | 4.4 |
| cadr 1M | 315.0 | 44.6 | 11.13 | 315.2 | 42.0 | 10.48 | 2617.3 | 521.5 | 129.20 | 12.3 |
| assoc 100 x200k | 803.6 | 151.6 | 35.34 | 803.6 | 135.1 | 32.21 | 11009.2 | 2142.5 | 529.52 | 16.4 |
| vector-for-each 100k x20 | 1478.2 | 233.6 | 57.89 | 1478.4 | 232.7 | 58.14 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1126.4 | 190.3 | 47.36 | 1124.8 | 191.7 | 47.42 | 19731.3 | 4176.7 | 1032.45 | 21.8 |
| apply 500k | 501.0 | 67.4 | 16.87 | 501.1 | 69.7 | 17.53 | 1772.0 | 305.2 | 75.68 | 4.3 |
| dynamic-wind 200k | 593.0 | 97.4 | 24.07 | 593.3 | 96.7 | 23.97 | 2186.3 | 421.3 | 104.04 | 4.3 |
| parameterize 200k | 477.5 | 74.3 | 18.58 | 477.3 | 74.3 | 18.66 | 4143.5 | 811.7 | 202.96 | 10.9 |
| guard 200k | 802.7 | 141.8 | 35.07 | 802.6 | 140.7 | 34.75 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.1 | 40.0 | 10.08 | n/a | n/a | n/a | 1442.6 | 220.7 | 54.31 | n/a |
| native, 1 arg 1M | 389.1 | 51.0 | 12.73 | n/a | n/a | n/a | 1522.1 | 229.9 | 57.19 | n/a |
| native, 3 args 1M | 451.1 | 63.2 | 16.02 | n/a | n/a | n/a | 1669.5 | 261.9 | 64.64 | n/a |
| apply append 2000 lists x300 | 154.8 | 40.4 | 9.84 | 154.8 | 40.2 | 9.81 | 67253.1 | 10206.6 | 2525.04 | 257.3 |
| merge sort 20k ordered + reversed | 729.9 | 142.0 | 35.23 | 729.2 | 142.0 | 35.07 | 3680.1 | 715.3 | 175.32 | 5.0 |
| split lines 5k x5 | 323.9 | 103.1 | 25.26 | 325.6 | 103.9 | 24.98 | 113240.2 | 18804.8 | 4643.53 | 185.9 |
| words 5k lines x2 | 674.0 | 157.0 | 38.64 | 673.7 | 151.7 | 37.21 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.7 | 70.7 | 17.33 | 340.9 | 71.4 | 17.61 | 411.9 | 70.5 | 17.27 | 1.0 |
| string port table 3000 rows x10 | 346.6 | 55.6 | 13.64 | 346.6 | 58.5 | 14.43 | 1534.4 | 288.2 | 70.99 | 4.9 |
| records 500k | 906.8 | 126.1 | 31.16 | 907.0 | 127.8 | 31.52 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 545.1 | 84.2 | 20.63 | 545.2 | 83.3 | 20.76 | 4106.2 | 849.2 | 210.59 | 10.1 |
| hex numbers 200k | 860.8 | 126.9 | 31.52 | 861.0 | 126.7 | 31.06 | 1672.7 | 273.3 | 67.54 | 2.2 |
| hook fan-out 5 x100k | 598.8 | 108.8 | 26.83 | 598.8 | 107.2 | 26.65 | 2900.9 | 582.9 | 143.05 | 5.4 |
| error objects 200k | 887.9 | 160.5 | 39.96 | 887.8 | 163.4 | 40.43 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.6 | 56.1 | 14.08 | 256.8 | 57.6 | 14.18 | 211.4 | 41.2 | 10.39 | 0.7 |
| read 2000 data rows x10 | 213.2 | 39.8 | 9.89 | 213.2 | 40.0 | 9.72 | 1347.2 | 297.8 | 73.05 | 7.5 |
| write 2000 data rows x10 | 192.1 | 34.6 | 8.56 | 192.1 | 34.9 | 8.61 | 514.3 | 96.0 | 23.45 | 2.7 |
| call from Rust 100k | 37.2 | 5.1 | 1.37 | 37.2 | 5.6 | 1.41 | 145.0 | 24.5 | 6.00 | 4.3 |
| compile 2000 definitions | 436.0 | 98.9 | 24.28 | 437.7 | 100.2 | 24.34 | 8926.2 | 2171.2 | 529.20 | 21.7 |
| compile 1000 macro uses | 189.3 | 45.5 | 11.20 | 190.0 | 43.0 | 10.48 | 1365.5 | 262.9 | 64.96 | 6.2 |
| 1M live pairs, 3M churned | 1088.7 | 199.8 | 49.04 | 1088.4 | 195.0 | 48.10 | 6520.9 | 987.9 | 245.35 | 5.1 |
| mapping, string keys | 278.3 | 58.1 | 14.43 | 278.3 | 57.3 | 14.20 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 114.8 | 26.6 | 6.56 | 114.8 | 27.4 | 6.50 | 140.8 | 35.8 | 6.78 | 1.0 |
| hashmap, symbol keys | 113.2 | 25.6 | 6.35 | 113.3 | 26.4 | 6.30 | 139.4 | 35.7 | 6.65 | 1.1 |
| set, string keys | 111.2 | 24.7 | 6.12 | 111.3 | 25.1 | 6.12 | 124.9 | 28.1 | 6.12 | 1.0 |
| write mapping, hashmap of 2000 data rows x10 | 363.4 | 67.2 | 16.76 | 363.0 | 69.4 | 17.12 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 827.7 | 134.6 | 33.68 | 827.6 | 134.5 | 33.60 | n/a | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run,
except `equal?` on nested data, where Steel needs about 0.8 times as many. Past its
first 256 steps, hume-scheme's `equal?` keeps track of the containers it has compared,
so that it ends on circular data as R7RS requires. That bookkeeping is about two thirds
of the difference. The workloads Steel cannot run use `vector-for-each`, `char-alphabetic?`, `guard`,
`define-record-type` or SRFI 146's mappings, which stock Steel lacks.

Steel also keeps garbage longer: it collects only when 95% of its heap slots are taken,
however much memory they hold, so a dead object lingers for about 26,000 allocations. A
procedure that builds a 15 KiB vector per call holds 434 MiB by then. hume-scheme's
memory follows what is live: after 40 hashmap runs, Steel's process peaks at 422 MiB
and hume-scheme's at 22 MiB. Steel frees the runs' garbage when its engine is dropped,
about 1.8 ms per hashmap run, which its Mi and Mc columns count and its ms column does
not.

## Checking for regressions

Run the bench on the table's machine and toolchain and compare the Mi columns. About 2%
is noise, and a change elsewhere in the crate can move a workload by up to 10% through
code layout alone, so re-run before trusting a small difference. Mc follows time more
closely and moves more: about 5% between builds on most rows, and up to 20% on the rows
that mostly call, so read it across several rows. `ROWS=<text>` runs the workloads whose
name contains the text and `ENGINES=eval,program` leaves Steel out. When a change moves
the numbers on purpose, replace the table and its heading line.
