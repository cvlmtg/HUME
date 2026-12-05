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
| startup | 0.5 | 0.1 | 0.04 | 0.7 | 0.1 | 0.04 | 958.0 | 233.6 | 57.43 | 1469.4 |
| fib 27 | 298.3 | 43.1 | 10.67 | 298.6 | 45.1 | 11.16 | 555.5 | 102.7 | 25.22 | 2.3 |
| tak 18 12 6 x10 | 292.6 | 40.8 | 10.16 | 292.7 | 41.9 | 10.39 | 652.3 | 130.3 | 32.03 | 3.1 |
| sum-loop 5M | 655.0 | 73.2 | 18.22 | 655.1 | 73.4 | 18.10 | 6702.6 | 1017.2 | 251.17 | 13.9 |
| queens 8 x5 | 102.1 | 22.6 | 5.63 | 102.3 | 23.3 | 5.55 | 526.3 | 96.8 | 23.92 | 4.3 |
| list map/reverse 300k | 549.4 | 103.8 | 27.41 | 550.1 | 104.3 | 27.86 | 1653.4 | 302.2 | 74.66 | 2.7 |
| closures 1M | 1475.6 | 241.9 | 59.37 | 1475.5 | 236.6 | 58.25 | 2508.9 | 443.6 | 107.73 | 1.8 |
| strings 100k | 145.8 | 22.6 | 4.99 | 146.1 | 23.0 | 4.92 | 283.9 | 47.2 | 11.48 | 2.3 |
| string-map 100k x10 | 430.6 | 57.0 | 14.22 | 430.6 | 56.6 | 13.99 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 757.8 | 126.6 | 31.53 | 758.3 | 128.8 | 31.91 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 778.8 | 112.8 | 27.99 | 778.9 | 114.5 | 28.29 | 22553.7 | 3303.3 | 814.63 | 28.8 |
| vectors 100k x20 | 982.1 | 124.1 | 30.64 | 982.5 | 124.2 | 30.72 | 7048.9 | 1125.2 | 277.65 | 9.0 |
| quicksort 100k | 1321.6 | 263.9 | 64.44 | 1321.5 | 265.2 | 67.03 | 9374.3 | 1776.8 | 437.31 | 6.5 |
| deep recursion 10k x100 | 474.2 | 74.7 | 18.72 | 474.3 | 67.7 | 16.75 | 973.3 | 147.5 | 36.19 | 2.2 |
| set! loop 2M | 304.1 | 60.5 | 15.03 | 304.2 | 60.5 | 14.99 | 5040.4 | 798.9 | 198.15 | 13.2 |
| conditionals 200k | 371.9 | 92.7 | 22.68 | 372.1 | 91.8 | 22.52 | 1565.9 | 298.3 | 73.49 | 3.3 |
| variadic + 1M | 357.0 | 39.8 | 9.93 | 357.2 | 40.5 | 9.95 | 1501.7 | 229.0 | 56.63 | 5.7 |
| keyword calls 100k x3 | 819.7 | 154.5 | 38.41 | 819.8 | 149.1 | 36.83 | 3618.2 | 642.8 | 158.33 | 4.3 |
| cadr 1M | 320.0 | 42.2 | 10.51 | 320.1 | 42.9 | 10.56 | 2616.9 | 521.4 | 128.44 | 12.2 |
| assoc 100 x200k | 815.5 | 138.8 | 33.36 | 815.6 | 135.0 | 32.33 | 11010.5 | 2129.5 | 527.05 | 16.3 |
| vector-for-each 100k x20 | 1518.4 | 230.5 | 57.11 | 1518.6 | 238.8 | 59.04 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1032.2 | 193.8 | 47.21 | 1030.9 | 193.8 | 48.12 | 19738.9 | 4222.2 | 1044.68 | 21.7 |
| fold 100k x10 | 799.0 | 137.7 | 34.02 | 798.5 | 140.2 | 34.78 | 1580.4 | 302.1 | 74.23 | 2.1 |
| scheme fold 100k x10 | 814.7 | 112.1 | 27.74 | 814.5 | 115.2 | 28.38 | 1980.2 | 320.7 | 78.10 | 2.8 |
| apply 500k | 500.6 | 66.2 | 16.41 | 500.7 | 67.8 | 16.79 | 1771.4 | 300.1 | 74.04 | 4.4 |
| dynamic-wind 200k | 609.5 | 99.4 | 24.56 | 609.3 | 102.2 | 25.30 | 2186.5 | 421.4 | 102.73 | 4.1 |
| parameterize 200k | 492.5 | 72.0 | 17.89 | 492.6 | 75.6 | 18.78 | 4142.2 | 794.8 | 197.68 | 10.5 |
| guard 200k | 818.5 | 136.6 | 33.74 | 818.8 | 137.5 | 34.19 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 340.1 | 37.4 | 9.35 | 340.1 | 38.3 | 9.48 | 1442.7 | 215.7 | 53.03 | 5.6 |
| native, 1 arg 1M | 400.0 | 46.1 | 11.46 | 400.1 | 46.9 | 11.63 | 1521.7 | 228.8 | 56.29 | 4.8 |
| native, 3 args 1M | 462.1 | 53.8 | 13.44 | 462.1 | 54.0 | 13.34 | 1670.0 | 254.7 | 62.87 | 4.7 |
| apply append 2000 lists x300 | 129.7 | 36.4 | 8.81 | 129.8 | 36.5 | 8.83 | 67112.5 | 11154.8 | 2750.08 | 311.6 |
| merge sort 20k ordered + reversed | 733.5 | 135.6 | 33.41 | 732.7 | 134.9 | 33.34 | 3681.4 | 721.9 | 174.93 | 5.2 |
| list-sort 20k ordered + reversed | 57.2 | 10.9 | 2.49 | 57.3 | 11.0 | 2.48 | 1221999.2 | 204682.2 | 50572.78 | 20354.3 |
| vector-find-median 100k random x5 | 1589.2 | 240.3 | 59.45 | 1589.7 | 240.4 | 59.52 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 331.6 | 83.2 | 20.16 | 333.4 | 84.7 | 20.68 | 113243.9 | 18848.8 | 4642.94 | 224.5 |
| string-split lines 5k x5 | 24.2 | 4.3 | 1.11 | 24.4 | 4.9 | 1.15 | 26.2 | 4.7 | 0.94 | 0.8 |
| words 5k lines x2 | 678.1 | 137.6 | 33.71 | 677.6 | 137.1 | 33.57 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 309.8 | 66.1 | 16.23 | 309.7 | 65.2 | 15.95 | 410.5 | 72.8 | 18.02 | 1.1 |
| string port table 3000 rows x10 | 350.7 | 58.5 | 14.23 | 350.5 | 57.3 | 13.95 | 1534.6 | 293.1 | 71.72 | 5.1 |
| records 500k | 915.6 | 125.9 | 31.37 | 916.0 | 125.4 | 30.98 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 571.4 | 80.7 | 20.00 | 571.7 | 82.6 | 20.54 | 4106.8 | 834.3 | 205.95 | 10.0 |
| hex numbers 200k | 865.1 | 127.5 | 31.80 | 865.3 | 123.3 | 30.44 | 1673.4 | 275.8 | 67.86 | 2.2 |
| hook fan-out 5 x100k | 601.8 | 109.2 | 27.01 | 601.7 | 104.4 | 25.76 | 2903.4 | 587.0 | 143.28 | 5.6 |
| error objects 200k | 905.5 | 161.0 | 39.82 | 906.1 | 158.7 | 39.31 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.4 | 36.4 | 9.07 | 173.5 | 36.0 | 8.91 | 212.4 | 42.9 | 10.53 | 1.2 |
| read 2000 data rows x10 | 213.1 | 40.3 | 9.94 | 213.2 | 40.9 | 9.99 | 1348.2 | 298.8 | 73.60 | 7.4 |
| write 2000 data rows x10 | 209.9 | 41.8 | 10.20 | 209.9 | 44.0 | 10.78 | 513.8 | 94.5 | 23.00 | 2.1 |
| call from Rust 100k | 39.1 | 5.1 | 1.38 | 39.1 | 5.7 | 1.43 | 146.3 | 24.9 | 6.11 | 4.3 |
| compile 2000 definitions | 431.8 | 100.8 | 24.55 | 434.9 | 101.5 | 24.65 | 8929.4 | 2087.0 | 507.95 | 20.6 |
| compile 1000 macro uses | 187.6 | 43.0 | 10.63 | 187.5 | 43.5 | 10.65 | 1367.6 | 256.3 | 61.77 | 5.8 |
| 1M live pairs, 3M churned | 1104.2 | 202.9 | 49.36 | 1103.9 | 201.4 | 49.56 | 6521.7 | 999.6 | 247.44 | 5.0 |
| mapping, string keys | 280.4 | 57.6 | 14.16 | 280.5 | 57.7 | 14.19 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 116.3 | 27.0 | 6.63 | 116.4 | 27.4 | 6.64 | 141.3 | 35.7 | 6.74 | 1.0 |
| hashmap, symbol keys | 114.6 | 26.4 | 6.48 | 114.7 | 26.9 | 6.56 | 139.9 | 34.3 | 6.75 | 1.0 |
| set, string keys | 112.8 | 26.6 | 6.53 | 112.9 | 26.9 | 6.50 | 124.2 | 28.4 | 6.14 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 388.8 | 82.2 | 20.41 | 388.4 | 83.3 | 20.40 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 842.9 | 143.0 | 35.92 | 843.2 | 146.3 | 35.87 | n/a | n/a | n/a | n/a |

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
