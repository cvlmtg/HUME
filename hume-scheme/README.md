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
| startup | 0.5 | 0.1 | 0.03 | 0.7 | 0.1 | 0.04 | 958.4 | 235.3 | 57.56 | 1562.8 |
| fib 27 | 301.7 | 50.3 | 12.52 | 301.7 | 47.3 | 11.63 | 555.2 | 103.2 | 25.33 | 2.2 |
| tak 18 12 6 x10 | 295.0 | 44.3 | 11.09 | 295.1 | 44.7 | 11.18 | 651.6 | 126.8 | 31.18 | 2.8 |
| sum-loop 5M | 655.1 | 73.6 | 18.26 | 655.1 | 75.0 | 18.43 | 6700.7 | 1012.4 | 250.05 | 13.6 |
| queens 8 x5 | 102.8 | 23.4 | 5.82 | 103.2 | 24.2 | 5.97 | 526.1 | 96.0 | 23.77 | 4.0 |
| list map/reverse 300k | 549.4 | 100.6 | 27.51 | 549.2 | 99.8 | 26.71 | 1654.5 | 303.1 | 74.57 | 2.8 |
| closures 1M | 1480.4 | 245.1 | 60.73 | 1480.5 | 244.8 | 60.45 | 2509.2 | 443.9 | 106.37 | 1.8 |
| strings 100k | 145.7 | 22.6 | 5.05 | 146.1 | 22.6 | 4.91 | 284.2 | 47.3 | 11.52 | 2.3 |
| string-map 100k x10 | 431.5 | 56.1 | 13.90 | 431.6 | 56.4 | 13.93 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 765.8 | 126.5 | 31.31 | 765.9 | 133.4 | 33.02 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 782.8 | 112.2 | 27.69 | 782.8 | 115.4 | 28.43 | 22552.7 | 3307.9 | 814.95 | 28.7 |
| vectors 100k x20 | 982.4 | 121.7 | 29.90 | 982.1 | 120.5 | 29.79 | 7048.2 | 1114.7 | 275.02 | 9.2 |
| quicksort 100k | 1364.7 | 275.9 | 67.28 | 1364.2 | 274.8 | 66.49 | 9391.3 | 1778.5 | 439.13 | 6.6 |
| deep recursion 10k x100 | 479.6 | 70.6 | 17.30 | 479.3 | 74.9 | 18.50 | 973.2 | 144.8 | 35.66 | 1.9 |
| set! loop 2M | 304.0 | 59.4 | 14.69 | 304.2 | 59.8 | 14.64 | 5040.1 | 784.5 | 188.48 | 12.9 |
| conditionals 200k | 376.0 | 93.1 | 22.84 | 376.5 | 93.2 | 22.58 | 1566.2 | 297.5 | 73.27 | 3.2 |
| variadic + 1M | 360.1 | 39.3 | 9.76 | 360.2 | 40.9 | 10.13 | 1501.9 | 228.6 | 56.38 | 5.6 |
| keyword calls 100k x3 | 828.2 | 152.7 | 37.75 | 828.3 | 151.0 | 37.21 | 3617.8 | 638.4 | 157.47 | 4.2 |
| cadr 1M | 321.0 | 42.3 | 10.57 | 321.1 | 42.0 | 10.41 | 2617.5 | 525.8 | 129.31 | 12.4 |
| assoc 100 x200k | 814.7 | 151.6 | 37.54 | 814.8 | 148.9 | 36.11 | 11010.4 | 2135.1 | 525.66 | 14.6 |
| vector-for-each 100k x20 | 1546.2 | 242.3 | 60.07 | 1546.7 | 247.3 | 61.36 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1034.5 | 192.5 | 47.79 | 1032.9 | 189.3 | 46.70 | 19733.1 | 4129.0 | 1017.72 | 21.8 |
| fold 100k x10 | 805.5 | 145.4 | 36.12 | 805.4 | 140.0 | 34.35 | 1580.3 | 297.5 | 73.08 | 2.1 |
| scheme fold 100k x10 | 817.4 | 118.6 | 29.36 | 817.5 | 117.9 | 29.02 | 1982.2 | 344.0 | 84.21 | 2.9 |
| apply 500k | 501.6 | 62.0 | 15.33 | 502.0 | 62.4 | 15.39 | 1771.0 | 300.3 | 73.72 | 4.8 |
| dynamic-wind 200k | 616.4 | 104.0 | 25.71 | 616.4 | 101.4 | 24.88 | 2186.6 | 420.1 | 102.98 | 4.1 |
| parameterize 200k | 496.9 | 76.7 | 19.16 | 497.0 | 73.2 | 18.04 | 4142.1 | 806.2 | 197.17 | 10.9 |
| guard 200k | 823.2 | 140.3 | 34.72 | 822.9 | 139.1 | 33.85 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 342.0 | 38.8 | 9.68 | 342.1 | 38.9 | 9.62 | 1442.0 | 217.8 | 53.63 | 5.6 |
| native, 1 arg 1M | 402.4 | 46.4 | 11.51 | 402.1 | 46.2 | 11.43 | 1522.8 | 229.2 | 56.63 | 5.0 |
| native, 3 args 1M | 468.1 | 54.4 | 13.49 | 468.1 | 55.5 | 13.82 | 1670.0 | 259.3 | 63.77 | 4.6 |
| apply append 2000 lists x300 | 148.8 | 39.5 | 9.57 | 148.9 | 40.4 | 9.73 | 67198.7 | 10054.3 | 2466.29 | 253.4 |
| merge sort 20k ordered + reversed | 735.7 | 138.7 | 34.01 | 734.7 | 137.4 | 33.91 | 3678.6 | 706.3 | 173.13 | 5.1 |
| list-sort 20k ordered + reversed | 319.2 | 54.7 | 13.76 | 319.3 | 56.3 | 13.75 | 1221997.1 | 205209.4 | 50695.69 | 3686.7 |
| split lines 5k x5 | 331.3 | 82.8 | 20.11 | 333.1 | 85.9 | 20.54 | 113241.6 | 18863.8 | 4642.69 | 226.0 |
| string-split lines 5k x5 | 24.7 | 4.2 | 1.08 | 24.9 | 4.4 | 1.08 | 26.4 | 4.3 | 0.94 | 0.9 |
| words 5k lines x2 | 679.2 | 137.2 | 33.55 | 678.6 | 142.6 | 35.15 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 309.8 | 67.2 | 16.60 | 309.8 | 68.3 | 16.74 | 410.7 | 70.4 | 17.40 | 1.0 |
| string port table 3000 rows x10 | 352.4 | 55.9 | 13.84 | 352.5 | 57.0 | 14.11 | 1532.9 | 284.9 | 69.93 | 5.0 |
| records 500k | 918.4 | 123.4 | 30.43 | 918.9 | 123.9 | 30.74 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 573.8 | 83.8 | 20.87 | 573.5 | 84.9 | 21.12 | 4107.5 | 840.6 | 207.27 | 9.8 |
| hex numbers 200k | 870.1 | 126.2 | 31.08 | 870.2 | 133.2 | 32.26 | 1674.1 | 271.5 | 66.90 | 2.1 |
| hook fan-out 5 x100k | 602.7 | 98.8 | 24.46 | 602.8 | 100.2 | 24.71 | 2903.1 | 589.0 | 143.24 | 5.8 |
| error objects 200k | 910.7 | 161.0 | 39.83 | 910.9 | 159.9 | 39.28 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 270.9 | 58.7 | 14.60 | 271.4 | 58.4 | 14.46 | 211.6 | 41.4 | 10.32 | 0.7 |
| read 2000 data rows x10 | 213.3 | 39.7 | 9.75 | 213.4 | 39.5 | 9.63 | 1347.9 | 292.1 | 71.47 | 7.4 |
| write 2000 data rows x10 | 210.1 | 42.3 | 10.41 | 210.5 | 43.2 | 10.55 | 514.6 | 95.1 | 23.15 | 2.2 |
| call from Rust 100k | 41.1 | 5.8 | 1.52 | 41.1 | 6.1 | 1.52 | 146.6 | 23.4 | 5.77 | 3.8 |
| compile 2000 definitions | 441.2 | 103.1 | 24.86 | 442.8 | 102.6 | 25.01 | 8942.3 | 2085.0 | 506.52 | 20.3 |
| compile 1000 macro uses | 191.9 | 44.4 | 10.93 | 193.1 | 45.3 | 11.10 | 1365.7 | 258.0 | 63.25 | 5.7 |
| 1M live pairs, 3M churned | 1103.6 | 195.9 | 48.27 | 1103.3 | 195.1 | 48.11 | 6522.0 | 1014.8 | 250.88 | 5.2 |
| mapping, string keys | 279.9 | 57.5 | 14.16 | 280.0 | 57.6 | 14.15 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 115.5 | 24.8 | 7.28 | 116.0 | 25.3 | 6.12 | 139.6 | 35.2 | 6.75 | 1.1 |
| hashmap, symbol keys | 114.2 | 26.4 | 6.45 | 114.3 | 26.8 | 6.55 | 139.5 | 35.2 | 6.58 | 1.0 |
| set, string keys | 112.3 | 26.6 | 6.54 | 112.2 | 28.3 | 6.78 | 124.3 | 28.5 | 6.20 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 388.8 | 81.5 | 20.01 | 388.4 | 84.0 | 20.46 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 842.0 | 136.1 | 34.38 | 842.0 | 136.0 | 33.86 | n/a | n/a | n/a | n/a |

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
