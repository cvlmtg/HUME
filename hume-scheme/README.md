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
below check ([plan](../docs/R7RS.md#plan)).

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

- **eval**: typed into the interactive environment (the REPL).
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
- **n/a**: the engine cannot run the workload: Steel lacks something it uses.
- The hume-scheme engines must agree on every value, or the bench fails; a Steel value
  that differs is listed under the table. The counts come from macOS's
  `/usr/bin/time -l`, so the bench runs on macOS only.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-04, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.1 | 0.04 | 0.7 | 0.1 | 0.04 | 956.8 | 232.0 | 55.26 | 1427.6 |
| fib 27 | 301.4 | 47.8 | 11.88 | 301.7 | 49.0 | 11.98 | 555.4 | 103.0 | 24.86 | 2.1 |
| tak 18 12 6 x10 | 295.0 | 45.3 | 11.21 | 295.1 | 45.1 | 11.02 | 652.0 | 129.9 | 31.24 | 2.8 |
| sum-loop 5M | 655.0 | 72.5 | 17.92 | 655.1 | 74.4 | 18.20 | 6701.1 | 1009.4 | 246.17 | 13.5 |
| queens 8 x5 | 102.8 | 23.5 | 5.65 | 102.8 | 23.6 | 5.63 | 527.7 | 97.5 | 23.50 | 4.2 |
| list map/reverse 300k | 553.5 | 106.4 | 27.96 | 553.1 | 106.2 | 27.82 | 1655.2 | 302.3 | 73.33 | 2.6 |
| closures 1M | 1480.6 | 241.1 | 58.33 | 1480.6 | 236.9 | 57.26 | 2508.3 | 453.3 | 109.18 | 1.9 |
| strings 100k | 146.5 | 22.5 | 4.96 | 146.7 | 22.7 | 4.72 | 284.4 | 46.8 | 11.09 | 2.4 |
| string-map 100k x10 | 431.6 | 56.0 | 13.88 | 431.6 | 54.8 | 13.62 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 765.8 | 132.3 | 32.31 | 765.9 | 128.6 | 32.01 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 782.8 | 112.4 | 27.91 | 783.2 | 111.9 | 27.63 | 22552.6 | 3301.0 | 811.75 | 29.4 |
| vectors 100k x20 | 982.0 | 122.5 | 30.36 | 982.1 | 121.9 | 30.09 | 7047.3 | 1110.9 | 270.86 | 9.0 |
| quicksort 100k | 1365.1 | 274.9 | 65.09 | 1365.0 | 275.8 | 65.89 | 9378.6 | 1761.3 | 427.31 | 6.5 |
| deep recursion 10k x100 | 479.2 | 69.8 | 17.16 | 479.3 | 69.2 | 17.03 | 974.1 | 143.7 | 34.98 | 2.1 |
| set! loop 2M | 304.0 | 59.2 | 14.20 | 304.1 | 64.1 | 14.26 | 5039.4 | 787.6 | 185.10 | 13.0 |
| conditionals 200k | 376.0 | 93.5 | 22.15 | 376.1 | 94.5 | 22.39 | 1565.4 | 296.9 | 72.01 | 3.2 |
| variadic + 1M | 360.0 | 39.8 | 9.89 | 360.1 | 40.1 | 9.91 | 1502.0 | 227.9 | 55.34 | 5.6 |
| keyword calls 100k x3 | 828.2 | 147.4 | 35.48 | 828.2 | 147.3 | 35.57 | 3617.3 | 652.9 | 157.64 | 4.4 |
| cadr 1M | 321.0 | 42.1 | 10.46 | 321.1 | 43.6 | 10.68 | 2617.7 | 522.7 | 125.43 | 11.7 |
| assoc 100 x200k | 814.7 | 177.6 | 40.77 | 814.8 | 176.4 | 41.00 | 11009.6 | 2160.4 | 524.29 | 12.8 |
| vector-for-each 100k x20 | 1548.3 | 251.3 | 61.18 | 1548.4 | 251.0 | 60.90 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1045.0 | 187.6 | 46.07 | 1043.4 | 185.9 | 45.01 | 19731.1 | 4175.8 | 1010.27 | 22.4 |
| fold 100k x10 | 808.6 | 148.6 | 36.92 | 808.5 | 150.4 | 36.96 | 1579.8 | 301.3 | 73.83 | 2.0 |
| scheme fold 100k x10 | 817.9 | 117.7 | 29.14 | 817.6 | 118.4 | 29.42 | 1981.3 | 346.4 | 84.51 | 2.9 |
| apply 500k | 501.5 | 62.1 | 15.69 | 501.6 | 61.3 | 14.96 | 1771.6 | 297.8 | 71.89 | 4.8 |
| dynamic-wind 200k | 616.0 | 106.2 | 25.78 | 616.1 | 100.4 | 24.74 | 2186.6 | 416.5 | 101.40 | 4.1 |
| parameterize 200k | 496.6 | 71.8 | 17.69 | 496.8 | 73.0 | 18.14 | 4142.1 | 789.7 | 191.79 | 10.6 |
| guard 200k | 822.5 | 134.0 | 32.55 | 822.6 | 137.8 | 33.77 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 342.0 | 39.9 | 9.87 | 342.2 | 40.2 | 9.89 | 1441.9 | 221.9 | 54.08 | 5.5 |
| native, 1 arg 1M | 402.1 | 46.4 | 11.58 | 402.1 | 46.5 | 11.58 | 1522.0 | 233.1 | 56.82 | 4.9 |
| native, 3 args 1M | 468.0 | 54.6 | 13.61 | 468.1 | 55.8 | 13.94 | 1670.2 | 253.8 | 61.46 | 4.4 |
| apply append 2000 lists x300 | 148.8 | 40.4 | 9.56 | 148.9 | 40.4 | 9.49 | 66932.3 | 10193.5 | 2472.99 | 260.6 |
| merge sort 20k ordered + reversed | 735.8 | 138.9 | 33.63 | 735.0 | 138.6 | 33.42 | 3681.6 | 714.1 | 171.61 | 5.1 |
| list-sort 20k ordered + reversed | 319.5 | 59.5 | 14.98 | 320.1 | 58.5 | 14.12 | 1221983.8 | 206306.9 | 50882.89 | 3603.4 |
| split lines 5k x5 | 332.1 | 82.7 | 19.47 | 333.9 | 83.8 | 19.67 | 113233.4 | 18818.3 | 4537.33 | 230.6 |
| words 5k lines x2 | 681.8 | 141.1 | 34.05 | 680.8 | 138.9 | 33.41 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 309.9 | 67.1 | 16.51 | 310.3 | 67.2 | 16.41 | 412.5 | 70.5 | 17.18 | 1.0 |
| string port table 3000 rows x10 | 349.9 | 55.9 | 13.62 | 349.9 | 55.5 | 13.56 | 1534.6 | 295.6 | 71.74 | 5.3 |
| records 500k | 918.6 | 122.4 | 30.24 | 918.7 | 124.4 | 30.79 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 580.8 | 83.7 | 20.50 | 580.9 | 83.6 | 20.45 | 4106.5 | 830.4 | 202.00 | 9.9 |
| hex numbers 200k | 868.5 | 126.4 | 31.12 | 868.6 | 125.8 | 30.66 | 1673.0 | 274.0 | 66.64 | 2.2 |
| hook fan-out 5 x100k | 605.1 | 97.7 | 24.07 | 605.2 | 98.9 | 24.34 | 2902.6 | 584.4 | 140.05 | 5.8 |
| error objects 200k | 908.4 | 157.9 | 38.64 | 908.7 | 170.3 | 41.48 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 270.9 | 59.1 | 14.58 | 271.0 | 58.9 | 14.49 | 212.2 | 42.5 | 10.29 | 0.7 |
| read 2000 data rows x10 | 213.4 | 40.0 | 9.28 | 213.5 | 40.2 | 9.64 | 1347.1 | 290.8 | 70.48 | 7.3 |
| write 2000 data rows x10 | 210.6 | 42.8 | 10.32 | 210.6 | 43.5 | 10.40 | 513.3 | 94.9 | 22.80 | 2.2 |
| call from Rust 100k | 40.6 | 5.8 | 1.52 | 40.6 | 5.9 | 1.47 | 145.7 | 23.6 | 5.58 | 3.8 |
| compile 2000 definitions | 433.0 | 98.5 | 23.55 | 434.3 | 98.5 | 23.62 | 8931.2 | 2103.2 | 497.13 | 21.0 |
| compile 1000 macro uses | 186.9 | 41.8 | 10.10 | 188.4 | 42.6 | 10.15 | 1364.8 | 250.7 | 59.46 | 5.9 |
| 1M live pairs, 3M churned | 1105.1 | 194.7 | 47.16 | 1104.8 | 191.1 | 46.18 | 6521.7 | 1000.8 | 243.96 | 5.3 |
| mapping, string keys | 279.3 | 57.2 | 13.94 | 279.3 | 57.8 | 13.98 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 115.5 | 24.8 | 6.00 | 115.6 | 25.5 | 6.04 | 140.2 | 35.5 | 6.62 | 1.1 |
| hashmap, symbol keys | 113.8 | 24.3 | 5.85 | 113.9 | 24.5 | 5.80 | 140.3 | 34.9 | 6.60 | 1.1 |
| set, string keys | 112.0 | 24.6 | 5.86 | 112.1 | 24.8 | 5.90 | 123.3 | 28.2 | 6.04 | 1.0 |
| write mapping, hashmap of 2000 data rows x10 | 385.1 | 83.7 | 20.12 | 384.8 | 84.1 | 20.04 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 841.5 | 132.3 | 32.42 | 841.4 | 132.0 | 32.57 | n/a | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

Steel's `sort` runs a quicksort when its ordering is a closure, which takes quadratic time
on ordered input: that is the list-sort row's steel column.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run,
except `equal?` on nested data, where Steel needs about 0.8 times as many. Past its
first 256 steps, hume-scheme's `equal?` keeps track of the containers it has compared,
so that it ends on circular data as R7RS requires. That bookkeeping is about two thirds
of the difference. The workloads Steel cannot run use `vector-for-each`, `string-map`,
`char-alphabetic?`, `guard`, `define-record-type` or SRFI 146's mappings, which stock
Steel lacks.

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
