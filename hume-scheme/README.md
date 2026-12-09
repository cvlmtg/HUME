# hume-scheme

HUME's own Scheme interpreter. It implements R7RS-small, the current Scheme standard,
with two limits: a continuation can only escape, never be re-entered, and numbers are
64-bit integers and floats. [`docs/R7RS.md`](../docs/R7RS.md) has the target, the
design and the plan.

## Why it exists

HUME's plugins and configuration run on it. HUME has an interpreter of its own, and not
one maintained elsewhere, for two reasons.

- **To learn.** A Scheme written from the language report up, reader, macro expander,
  compiler, virtual machine and garbage collector, in safe Rust with no dependency past
  `std` and `rustc-hash`.
- **For control.** A bug in someone else's interpreter means waiting for a release or
  carrying a patched copy. With its own, HUME fixes the bug when it finds it, and shapes
  the interpreter's interface around what the editor needs.

Its speed is measured against Steel, a Scheme interpreter maintained elsewhere: the
benchmarks below run each workload on both ([plan](../docs/R7RS.md#plan)).

## Built for an editor

An editor runs a short script on each keystroke or other event, and the user notices
every pause. The garbage collector, which frees the memory scripts are done with, is
designed so that a typical editor session stays fast, with pauses too short to notice.

- Most collections look only at the last 4 MiB allocated, so they take under a
  millisecond however much data the editor holds: at most 0.9 ms in a measured session
  with 33 MiB of live data.
- A full collection, which also frees old data, grows with the data: 7 to 14 ms at
  33 MiB. It is rare, and the program embedding the interpreter can run it while the
  user isn't typing.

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

The bench measures hume-scheme against Steel, its baseline. Each workload in
`benches/vm/workloads.rs` runs on three engines:

- **eval**: typed into the interactive environment (the REPL).
- **program**: as a library an R7RS program imports.
- **Steel**: stock Steel 0.8.3, the baseline.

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
`src/` as committed with this table, 2026-12-09, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.6 | 0.1 | 0.04 | 0.7 | 0.2 | 0.04 | 957.9 | 229.2 | 56.85 | 1409.5 |
| fib 27 | 292.5 | 46.2 | 11.66 | 292.8 | 45.8 | 11.53 | 555.7 | 103.6 | 25.38 | 2.2 |
| tak 18 12 6 x10 | 286.1 | 44.0 | 10.97 | 286.2 | 43.5 | 10.78 | 651.5 | 129.3 | 32.00 | 3.0 |
| sum-loop 5M | 620.1 | 73.5 | 18.28 | 620.1 | 73.5 | 18.16 | 6701.1 | 1021.8 | 252.20 | 13.9 |
| queens 8 x5 | 99.6 | 23.3 | 5.71 | 99.6 | 23.4 | 5.67 | 526.1 | 98.4 | 24.25 | 4.3 |
| list map/reverse 300k | 550.4 | 100.8 | 27.32 | 550.4 | 102.2 | 27.62 | 1653.8 | 299.0 | 74.20 | 2.7 |
| closures 1M | 1280.0 | 225.2 | 55.77 | 1280.1 | 223.8 | 55.36 | 2508.2 | 436.1 | 107.71 | 1.9 |
| strings 100k | 152.4 | 22.5 | 4.63 | 152.2 | 22.5 | 4.54 | 284.8 | 47.5 | 11.47 | 2.5 |
| string-map 100k x10 | 436.1 | 56.2 | 13.89 | 436.2 | 56.8 | 14.11 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 759.1 | 137.2 | 33.95 | 759.2 | 137.0 | 33.71 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 757.1 | 110.0 | 27.35 | 757.1 | 111.4 | 27.65 | 22550.3 | 3310.1 | 814.44 | 29.5 |
| vectors 100k x20 | 943.8 | 120.3 | 29.90 | 943.9 | 116.8 | 29.17 | 7048.0 | 1109.7 | 273.87 | 9.4 |
| quicksort 100k | 1317.6 | 266.1 | 64.40 | 1317.1 | 266.1 | 63.88 | 9375.4 | 1766.8 | 435.71 | 6.8 |
| deep recursion 10k x100 | 463.2 | 69.1 | 16.93 | 463.3 | 70.6 | 17.59 | 972.8 | 144.2 | 35.64 | 2.0 |
| set! loop 2M | 288.0 | 59.4 | 14.60 | 288.2 | 59.8 | 14.69 | 5039.2 | 788.1 | 187.92 | 12.8 |
| conditionals 200k | 362.6 | 94.9 | 23.22 | 362.7 | 93.4 | 22.80 | 1565.1 | 297.4 | 73.59 | 3.2 |
| variadic + 1M | 345.1 | 38.7 | 9.67 | 345.2 | 38.9 | 9.63 | 1502.7 | 235.8 | 57.91 | 6.0 |
| keyword calls 100k x3 | 802.5 | 150.4 | 37.09 | 802.6 | 151.2 | 37.21 | 3617.2 | 646.7 | 159.33 | 4.3 |
| cadr 1M | 312.0 | 41.7 | 10.39 | 312.1 | 40.9 | 10.01 | 2616.8 | 520.4 | 128.14 | 12.8 |
| assoc 100 x200k | 999.7 | 130.5 | 31.53 | 999.8 | 129.0 | 30.99 | 11009.2 | 2140.8 | 528.68 | 17.1 |
| vector-for-each 100k x20 | 1488.1 | 243.2 | 60.53 | 1488.1 | 249.8 | 62.53 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1039.1 | 183.0 | 45.28 | 1038.5 | 185.6 | 45.92 | 19730.8 | 4188.8 | 1034.44 | 22.5 |
| fold 100k x10 | 795.6 | 144.7 | 35.82 | 795.5 | 146.1 | 36.19 | 1580.3 | 301.9 | 74.17 | 2.0 |
| scheme fold 100k x10 | 790.7 | 124.0 | 30.80 | 790.6 | 120.4 | 30.05 | 1980.3 | 336.8 | 82.52 | 2.7 |
| apply 500k | 559.5 | 69.4 | 17.23 | 559.6 | 69.1 | 17.27 | 1772.1 | 297.9 | 73.20 | 4.2 |
| dynamic-wind 200k | 610.8 | 110.3 | 27.77 | 610.9 | 128.8 | 31.60 | 2185.5 | 415.2 | 102.46 | 3.2 |
| parameterize 200k | 457.2 | 69.5 | 17.14 | 457.3 | 70.7 | 17.33 | 4141.3 | 803.4 | 196.87 | 11.4 |
| guard 200k | 772.8 | 130.0 | 32.03 | 772.9 | 130.1 | 32.14 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.0 | 39.7 | 9.87 | 329.1 | 39.9 | 9.86 | 1442.1 | 216.3 | 53.24 | 5.4 |
| native, 1 arg 1M | 385.1 | 45.5 | 11.33 | 385.2 | 45.1 | 11.13 | 1522.0 | 234.8 | 57.94 | 5.2 |
| native, 3 args 1M | 447.0 | 53.6 | 13.34 | 447.2 | 55.7 | 13.87 | 1668.8 | 254.5 | 63.09 | 4.5 |
| native keyword calls 100k x3 | 414.9 | 61.0 | 15.12 | 415.0 | 60.7 | 14.88 | n/a | n/a | n/a | n/a |
| apply append 2000 lists x300 | 163.6 | 29.1 | 7.31 | 163.6 | 29.5 | 7.19 | 66955.7 | 10107.1 | 2502.36 | 348.2 |
| merge sort 20k ordered + reversed | 718.1 | 135.7 | 33.30 | 722.7 | 135.5 | 33.44 | 3679.1 | 709.8 | 172.98 | 5.2 |
| list-sort 20k ordered + reversed | 57.5 | 10.9 | 2.51 | 57.6 | 11.3 | 2.56 | 1221926.1 | 205041.8 | 50749.57 | 19838.9 |
| vector-find-median 100k random x5 | 1589.2 | 240.8 | 59.73 | 1589.3 | 240.0 | 59.79 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.1 | 85.0 | 20.79 | 316.4 | 85.1 | 20.98 | 113234.1 | 18824.3 | 4675.73 | 222.9 |
| string-split lines 5k x5 | 23.0 | 4.0 | 1.13 | 23.0 | 4.4 | 1.14 | 26.0 | 4.8 | 0.94 | 0.8 |
| words 5k lines x2 | 648.7 | 140.9 | 34.91 | 648.5 | 140.0 | 34.64 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.1 | 60.9 | 15.08 | 340.0 | 60.4 | 14.80 | 411.5 | 70.9 | 17.39 | 1.2 |
| string port table 3000 rows x10 | 307.9 | 54.4 | 13.45 | 307.7 | 55.5 | 13.65 | 1533.4 | 290.1 | 71.64 | 5.2 |
| records 500k | 793.7 | 112.0 | 27.69 | 793.8 | 111.0 | 27.37 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 639.9 | 79.8 | 19.83 | 640.0 | 80.3 | 19.86 | 4106.2 | 836.8 | 207.08 | 10.4 |
| hex numbers 200k | 741.3 | 114.9 | 28.44 | 741.4 | 113.8 | 28.07 | 1672.8 | 269.5 | 66.84 | 2.4 |
| hook fan-out 5 x100k | 615.1 | 102.0 | 25.18 | 615.1 | 101.7 | 25.16 | 2901.0 | 584.1 | 142.46 | 5.7 |
| error objects 200k | 930.7 | 177.6 | 44.76 | 930.8 | 174.9 | 42.86 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.4 | 35.8 | 8.98 | 173.5 | 37.2 | 9.13 | 211.5 | 43.7 | 10.65 | 1.2 |
| read 2000 data rows x10 | 198.1 | 37.6 | 9.30 | 199.5 | 37.3 | 9.19 | 1348.3 | 302.6 | 74.29 | 8.1 |
| write 2000 data rows x10 | 210.1 | 41.6 | 10.31 | 210.0 | 42.2 | 10.46 | 514.5 | 94.0 | 23.05 | 2.2 |
| call from Rust 100k | 39.5 | 5.6 | 1.45 | 39.5 | 6.0 | 1.50 | 146.6 | 23.0 | 5.64 | 3.8 |
| compile 2000 definitions | 433.0 | 109.4 | 26.68 | 436.0 | 110.9 | 26.85 | 8930.0 | 2147.5 | 533.27 | 19.9 |
| compile 1000 macro uses | 188.0 | 47.4 | 11.70 | 190.7 | 48.1 | 12.01 | 1364.8 | 252.2 | 62.74 | 5.2 |
| 1M live pairs, 3M churned | 1073.7 | 176.8 | 44.31 | 1073.4 | 182.5 | 45.89 | 6520.7 | 1010.5 | 250.29 | 5.5 |
| mapping, string keys | 279.9 | 57.6 | 14.41 | 280.0 | 56.7 | 14.04 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 102.1 | 23.4 | 5.73 | 102.2 | 23.5 | 5.71 | 140.9 | 35.9 | 6.80 | 1.2 |
| hashmap, symbol keys | 100.4 | 22.7 | 5.59 | 100.5 | 22.9 | 5.58 | 140.1 | 35.5 | 6.74 | 1.2 |
| set, string keys | 97.9 | 22.7 | 5.54 | 98.0 | 22.9 | 5.57 | 123.9 | 27.7 | 6.11 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 389.0 | 81.0 | 20.26 | 388.6 | 82.2 | 20.60 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 817.2 | 133.9 | 33.46 | 817.1 | 135.4 | 33.69 | n/a | n/a | n/a | n/a |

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
