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
`src/` as committed with this table, 2026-12-07, on battery.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.6 | 0.1 | 0.05 | 0.7 | 0.2 | 0.06 | 957.6 | 233.7 | 89.31 | 1518.0 |
| fib 27 | 292.6 | 45.9 | 17.90 | 292.8 | 45.3 | 17.00 | 556.3 | 102.6 | 39.05 | 2.3 |
| tak 18 12 6 x10 | 286.1 | 43.2 | 16.57 | 286.2 | 44.9 | 17.27 | 652.8 | 129.6 | 49.39 | 2.9 |
| sum-loop 5M | 620.0 | 74.5 | 28.58 | 620.1 | 76.4 | 29.27 | 6702.8 | 1035.2 | 395.76 | 13.5 |
| queens 8 x5 | 99.6 | 23.8 | 9.10 | 99.7 | 23.3 | 8.89 | 527.2 | 96.2 | 36.57 | 4.1 |
| list map/reverse 300k | 550.4 | 102.3 | 42.28 | 550.4 | 103.2 | 43.42 | 1654.1 | 298.5 | 114.21 | 2.6 |
| closures 1M | 1280.0 | 229.8 | 87.45 | 1280.5 | 222.7 | 84.99 | 2508.3 | 430.1 | 164.20 | 1.9 |
| strings 100k | 152.4 | 22.2 | 7.09 | 152.2 | 22.4 | 7.08 | 284.2 | 48.1 | 17.99 | 2.5 |
| string-map 100k x10 | 434.1 | 56.4 | 21.66 | 434.5 | 57.5 | 21.84 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 759.1 | 136.6 | 52.26 | 759.2 | 136.4 | 51.99 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 757.5 | 113.5 | 43.47 | 757.2 | 114.8 | 43.58 | 22553.8 | 3274.9 | 1251.16 | 28.7 |
| vectors 100k x20 | 944.2 | 120.4 | 45.64 | 943.9 | 117.4 | 45.04 | 7048.5 | 1115.9 | 426.13 | 9.5 |
| quicksort 100k | 1321.4 | 267.6 | 101.55 | 1320.5 | 266.5 | 100.77 | 9387.3 | 1745.4 | 666.78 | 6.6 |
| deep recursion 10k x100 | 463.2 | 72.6 | 27.89 | 463.3 | 74.4 | 28.49 | 974.4 | 142.5 | 54.29 | 1.9 |
| set! loop 2M | 288.0 | 59.4 | 22.83 | 288.2 | 60.0 | 22.93 | 5039.5 | 749.1 | 285.94 | 12.5 |
| conditionals 200k | 362.6 | 93.4 | 35.92 | 362.7 | 93.6 | 35.73 | 1565.8 | 299.6 | 114.53 | 3.2 |
| variadic + 1M | 345.1 | 38.3 | 14.75 | 345.2 | 39.3 | 15.01 | 1501.8 | 227.5 | 86.97 | 5.8 |
| keyword calls 100k x3 | 802.5 | 151.0 | 57.80 | 802.6 | 151.5 | 57.89 | 3617.3 | 640.9 | 245.36 | 4.2 |
| cadr 1M | 312.0 | 41.2 | 15.88 | 312.2 | 42.5 | 16.21 | 2618.6 | 511.1 | 195.25 | 12.0 |
| assoc 100 x200k | 1000.1 | 134.5 | 50.96 | 999.8 | 127.6 | 48.15 | 11011.8 | 2140.3 | 818.22 | 17.0 |
| vector-for-each 100k x20 | 1488.4 | 238.7 | 91.86 | 1488.1 | 239.1 | 91.47 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1039.5 | 176.0 | 67.38 | 1038.5 | 185.3 | 71.11 | 19734.4 | 4161.4 | 1590.48 | 22.4 |
| fold 100k x10 | 796.1 | 142.5 | 54.49 | 795.6 | 144.8 | 55.48 | 1580.9 | 301.0 | 114.60 | 2.1 |
| scheme fold 100k x10 | 790.8 | 116.5 | 44.60 | 790.7 | 122.0 | 46.95 | 1980.6 | 340.2 | 129.45 | 2.8 |
| apply 500k | 560.1 | 65.9 | 25.33 | 560.2 | 65.9 | 25.20 | 1771.7 | 302.8 | 115.90 | 4.6 |
| dynamic-wind 200k | 611.0 | 106.1 | 40.42 | 611.5 | 105.5 | 40.16 | 2187.2 | 415.5 | 158.74 | 4.0 |
| parameterize 200k | 457.2 | 71.0 | 27.02 | 457.3 | 70.3 | 26.76 | 4142.8 | 792.9 | 302.79 | 11.3 |
| guard 200k | 768.4 | 133.5 | 50.87 | 768.5 | 128.9 | 49.09 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.4 | 38.2 | 14.63 | 329.1 | 38.2 | 14.60 | 1441.2 | 214.6 | 81.85 | 5.6 |
| native, 1 arg 1M | 385.0 | 45.2 | 17.46 | 385.5 | 45.3 | 17.43 | 1522.7 | 230.7 | 87.84 | 5.0 |
| native, 3 args 1M | 447.1 | 54.3 | 20.84 | 447.1 | 55.1 | 21.06 | 1669.3 | 263.8 | 101.10 | 4.8 |
| native keyword calls 100k x3 | 414.5 | 57.5 | 22.18 | 414.6 | 59.0 | 22.62 | n/a | n/a | n/a | n/a |
| apply append 2000 lists x300 | 164.7 | 29.5 | 11.16 | 164.8 | 29.9 | 11.26 | 66819.3 | 10004.9 | 3823.31 | 339.5 |
| merge sort 20k ordered + reversed | 719.7 | 134.1 | 51.44 | 724.9 | 137.1 | 52.35 | 3681.9 | 701.5 | 265.71 | 5.1 |
| list-sort 20k ordered + reversed | 57.5 | 11.2 | 4.09 | 57.6 | 11.4 | 4.07 | 1222109.2 | 204911.2 | 78349.76 | 19260.0 |
| vector-find-median 100k random x5 | 1589.3 | 236.8 | 90.61 | 1589.5 | 235.5 | 89.96 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.2 | 85.3 | 32.71 | 316.6 | 84.8 | 32.41 | 113243.2 | 18828.3 | 7196.61 | 222.0 |
| string-split lines 5k x5 | 23.1 | 4.2 | 1.74 | 23.0 | 4.3 | 1.75 | 25.7 | 4.1 | 1.44 | 0.8 |
| words 5k lines x2 | 648.4 | 140.0 | 53.61 | 648.2 | 138.6 | 53.18 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 344.8 | 61.1 | 23.35 | 344.5 | 61.0 | 23.10 | 411.0 | 72.7 | 27.68 | 1.2 |
| string port table 3000 rows x10 | 308.1 | 56.1 | 21.40 | 307.8 | 56.3 | 21.63 | 1560.7 | 302.7 | 115.86 | 5.4 |
| records 500k | 791.8 | 111.0 | 42.40 | 791.9 | 108.5 | 41.13 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 640.0 | 80.8 | 31.10 | 640.1 | 80.3 | 30.97 | 4107.4 | 844.4 | 324.69 | 10.5 |
| hex numbers 200k | 741.4 | 118.4 | 45.11 | 741.8 | 117.7 | 44.66 | 1672.0 | 270.0 | 102.60 | 2.3 |
| hook fan-out 5 x100k | 617.4 | 102.8 | 39.16 | 617.3 | 104.0 | 39.65 | 2901.6 | 581.2 | 219.51 | 5.5 |
| error objects 200k | 855.8 | 160.9 | 61.69 | 856.8 | 158.7 | 60.31 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.5 | 36.3 | 13.91 | 173.5 | 36.4 | 13.92 | 212.2 | 42.3 | 16.11 | 1.2 |
| read 2000 data rows x10 | 201.4 | 38.3 | 14.61 | 202.7 | 38.7 | 14.56 | 1348.2 | 289.9 | 109.76 | 7.5 |
| write 2000 data rows x10 | 210.4 | 43.8 | 16.84 | 210.0 | 42.7 | 16.11 | 513.9 | 97.5 | 37.10 | 2.3 |
| call from Rust 100k | 39.9 | 5.7 | 2.30 | 39.9 | 6.1 | 2.35 | 146.0 | 23.8 | 8.74 | 3.7 |
| compile 2000 definitions | 435.2 | 101.7 | 38.44 | 436.5 | 101.7 | 38.27 | 8923.4 | 2068.8 | 789.22 | 20.6 |
| compile 1000 macro uses | 188.5 | 48.3 | 18.26 | 189.9 | 45.1 | 17.24 | 1366.6 | 264.0 | 100.19 | 5.8 |
| 1M live pairs, 3M churned | 1079.7 | 177.8 | 69.10 | 1079.6 | 194.2 | 74.62 | 6521.9 | 991.5 | 380.22 | 5.1 |
| mapping, string keys | 280.1 | 58.3 | 22.22 | 280.0 | 57.5 | 21.86 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 102.3 | 23.6 | 8.87 | 102.3 | 23.6 | 8.84 | 140.0 | 32.9 | 10.35 | 1.2 |
| hashmap, symbol keys | 100.6 | 23.2 | 8.65 | 100.6 | 23.0 | 8.64 | 141.4 | 34.1 | 10.34 | 1.2 |
| set, string keys | 98.1 | 22.8 | 8.58 | 98.1 | 23.0 | 8.61 | 124.3 | 27.9 | 9.45 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 389.0 | 85.7 | 32.87 | 388.6 | 82.5 | 31.72 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 823.6 | 147.9 | 56.79 | 823.1 | 132.5 | 51.68 | n/a | n/a | n/a | n/a |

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
