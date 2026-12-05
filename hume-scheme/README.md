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
`src/` as committed with this table, 2026-12-05, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.1 | 0.03 | 0.7 | 0.1 | 0.04 | 958.2 | 232.1 | 57.15 | 1569.4 |
| fib 27 | 300.6 | 48.3 | 11.75 | 300.5 | 47.5 | 12.14 | 555.1 | 102.8 | 25.42 | 2.1 |
| tak 18 12 6 x10 | 294.1 | 44.4 | 11.13 | 294.1 | 43.8 | 10.81 | 651.8 | 133.7 | 32.71 | 3.0 |
| sum-loop 5M | 655.1 | 72.1 | 17.80 | 655.5 | 74.1 | 18.40 | 6701.5 | 1016.3 | 250.95 | 13.6 |
| queens 8 x5 | 102.7 | 23.3 | 5.76 | 102.8 | 23.9 | 5.89 | 525.7 | 97.2 | 23.85 | 4.1 |
| list map/reverse 300k | 548.9 | 101.2 | 27.45 | 548.5 | 100.8 | 27.58 | 1654.0 | 301.0 | 74.23 | 2.7 |
| closures 1M | 1480.7 | 248.8 | 61.32 | 1480.6 | 246.7 | 59.95 | 2508.7 | 433.2 | 107.31 | 1.8 |
| strings 100k | 145.9 | 22.3 | 5.00 | 146.2 | 23.1 | 5.01 | 284.3 | 48.4 | 11.58 | 2.3 |
| string-map 100k x10 | 432.5 | 55.7 | 13.85 | 432.6 | 55.4 | 13.67 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 765.9 | 133.3 | 32.84 | 765.9 | 134.1 | 33.22 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 782.7 | 114.4 | 28.30 | 782.9 | 113.5 | 27.90 | 22552.3 | 3302.9 | 813.51 | 29.2 |
| vectors 100k x20 | 982.0 | 126.4 | 31.77 | 982.1 | 121.7 | 29.84 | 7048.5 | 1113.0 | 274.83 | 9.2 |
| quicksort 100k | 1363.9 | 275.1 | 66.86 | 1364.1 | 276.3 | 66.88 | 9373.4 | 1782.8 | 438.49 | 6.6 |
| deep recursion 10k x100 | 477.2 | 66.1 | 16.35 | 477.3 | 73.4 | 18.24 | 973.7 | 145.6 | 35.83 | 2.0 |
| set! loop 2M | 304.1 | 58.0 | 14.40 | 304.2 | 57.4 | 14.20 | 5038.9 | 787.5 | 193.82 | 13.7 |
| conditionals 200k | 376.0 | 93.5 | 22.74 | 376.1 | 93.6 | 22.86 | 1567.1 | 299.0 | 73.52 | 3.2 |
| variadic + 1M | 360.0 | 39.7 | 9.91 | 360.1 | 39.4 | 9.68 | 1504.0 | 229.1 | 56.33 | 5.8 |
| keyword calls 100k x3 | 828.8 | 148.7 | 36.71 | 829.3 | 150.3 | 36.95 | 3617.9 | 642.7 | 158.15 | 4.3 |
| cadr 1M | 321.1 | 40.9 | 10.17 | 321.1 | 40.8 | 10.16 | 2618.5 | 523.0 | 128.55 | 12.7 |
| assoc 100 x200k | 816.3 | 130.5 | 32.32 | 816.4 | 138.4 | 32.76 | 11010.3 | 2128.3 | 524.28 | 16.0 |
| vector-for-each 100k x20 | 1546.3 | 245.5 | 61.53 | 1546.4 | 243.2 | 59.91 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1034.9 | 192.1 | 47.86 | 1032.9 | 190.8 | 46.75 | 19733.8 | 4198.2 | 1034.63 | 22.1 |
| fold 100k x10 | 805.6 | 141.6 | 34.93 | 805.9 | 144.0 | 35.80 | 1578.7 | 295.7 | 74.21 | 2.1 |
| scheme fold 100k x10 | 817.6 | 117.6 | 29.30 | 817.5 | 115.6 | 28.64 | 1979.1 | 341.8 | 84.36 | 2.9 |
| apply 500k | 502.1 | 64.5 | 16.06 | 502.1 | 63.2 | 15.64 | 1772.2 | 315.4 | 77.43 | 5.0 |
| dynamic-wind 200k | 616.5 | 101.0 | 24.93 | 616.4 | 101.2 | 24.93 | 2186.7 | 434.7 | 107.60 | 4.3 |
| parameterize 200k | 496.9 | 71.9 | 17.98 | 497.0 | 74.7 | 18.58 | 4140.9 | 808.8 | 198.54 | 10.7 |
| guard 200k | 822.9 | 136.3 | 33.64 | 823.1 | 137.7 | 33.71 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 342.1 | 38.9 | 9.68 | 342.1 | 38.8 | 9.62 | 1440.9 | 214.2 | 52.87 | 5.5 |
| native, 1 arg 1M | 402.0 | 46.2 | 11.56 | 402.2 | 46.3 | 11.47 | 1522.6 | 233.2 | 57.43 | 5.0 |
| native, 3 args 1M | 468.0 | 54.1 | 13.50 | 468.2 | 56.0 | 13.74 | 1668.7 | 259.5 | 63.42 | 4.6 |
| apply append 2000 lists x300 | 148.8 | 40.3 | 9.81 | 148.9 | 40.3 | 9.68 | 67096.5 | 10119.9 | 2489.20 | 257.1 |
| merge sort 20k ordered + reversed | 735.3 | 138.2 | 34.04 | 734.9 | 137.6 | 33.91 | 3678.5 | 713.5 | 174.14 | 5.1 |
| list-sort 20k ordered + reversed | 57.5 | 10.9 | 2.57 | 57.6 | 11.0 | 2.53 | 1221992.0 | 204673.5 | 50580.41 | 19983.0 |
| split lines 5k x5 | 331.6 | 81.2 | 19.91 | 333.4 | 81.9 | 19.72 | 113243.1 | 18849.2 | 4638.39 | 235.3 |
| string-split lines 5k x5 | 24.2 | 4.6 | 1.17 | 24.4 | 4.9 | 1.11 | 26.4 | 4.4 | 0.93 | 0.8 |
| words 5k lines x2 | 680.5 | 138.2 | 33.91 | 680.1 | 140.5 | 34.57 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 309.8 | 67.8 | 16.44 | 309.9 | 65.8 | 16.14 | 410.7 | 70.6 | 17.38 | 1.1 |
| string port table 3000 rows x10 | 353.1 | 56.3 | 14.01 | 353.5 | 56.8 | 13.90 | 1534.3 | 287.6 | 70.68 | 5.1 |
| records 500k | 918.4 | 123.2 | 30.68 | 918.5 | 122.7 | 30.37 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 571.9 | 81.2 | 20.13 | 571.7 | 80.8 | 19.97 | 4107.4 | 829.2 | 204.34 | 10.2 |
| hex numbers 200k | 870.0 | 128.4 | 31.93 | 870.1 | 129.1 | 31.74 | 1673.5 | 277.0 | 69.19 | 2.2 |
| hook fan-out 5 x100k | 603.5 | 98.8 | 24.38 | 603.6 | 99.4 | 24.63 | 2902.7 | 585.5 | 142.14 | 5.8 |
| error objects 200k | 910.9 | 160.4 | 39.75 | 911.1 | 163.8 | 40.52 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.5 | 35.7 | 8.94 | 173.5 | 36.1 | 8.94 | 211.7 | 42.6 | 10.34 | 1.2 |
| read 2000 data rows x10 | 213.2 | 39.5 | 9.74 | 213.3 | 39.8 | 9.75 | 1346.4 | 288.1 | 70.93 | 7.3 |
| write 2000 data rows x10 | 210.1 | 42.2 | 10.39 | 210.1 | 42.2 | 10.38 | 513.0 | 93.7 | 23.10 | 2.2 |
| call from Rust 100k | 41.1 | 5.7 | 1.51 | 41.1 | 6.2 | 1.55 | 144.4 | 25.0 | 6.41 | 4.1 |
| compile 2000 definitions | 431.0 | 101.1 | 24.54 | 432.9 | 101.6 | 24.53 | 8921.9 | 2112.9 | 510.01 | 20.8 |
| compile 1000 macro uses | 187.2 | 43.3 | 10.67 | 187.8 | 43.9 | 10.72 | 1364.3 | 256.6 | 61.84 | 5.8 |
| 1M live pairs, 3M churned | 1103.7 | 193.3 | 47.93 | 1103.4 | 192.3 | 47.27 | 6523.1 | 1032.0 | 253.03 | 5.4 |
| mapping, string keys | 279.8 | 57.2 | 14.12 | 279.9 | 57.9 | 14.16 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 115.7 | 24.8 | 6.11 | 115.8 | 25.3 | 6.21 | 141.1 | 35.6 | 6.73 | 1.1 |
| hashmap, symbol keys | 114.0 | 24.2 | 5.95 | 114.1 | 24.7 | 5.98 | 141.5 | 35.0 | 6.73 | 1.1 |
| set, string keys | 112.2 | 24.4 | 6.03 | 112.6 | 25.0 | 6.13 | 124.5 | 29.1 | 6.13 | 1.0 |
| write mapping, hashmap of 2000 data rows x10 | 388.8 | 83.7 | 20.60 | 388.4 | 83.1 | 20.42 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 841.9 | 133.4 | 33.22 | 841.6 | 137.3 | 33.76 | n/a | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

Steel's `sort` runs a quicksort when its ordering is a closure, which takes quadratic time
on ordered input: that is the list-sort row's steel column.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run.
On nested data, hume-scheme's `equal?` keeps track of some of the containers it has
compared after its first 256 steps, so that it ends on circular data as R7RS requires,
and it still needs about 0.8 times Steel's instructions. The workloads Steel cannot run use `vector-for-each`, `string-map`,
`string-fold`, `char-alphabetic?`, `guard`, `define-record-type` or SRFI 146's mappings,
which stock Steel lacks.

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
