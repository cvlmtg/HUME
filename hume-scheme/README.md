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
`src/` as committed with this table, 2026-12-06, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.1 | 0.03 | 0.7 | 0.1 | 0.04 | 958.3 | 234.7 | 58.37 | 1441.1 |
| fib 27 | 293.2 | 48.7 | 12.56 | 293.5 | 51.1 | 12.79 | 556.1 | 105.7 | 26.42 | 2.1 |
| tak 18 12 6 x10 | 286.6 | 43.4 | 10.86 | 286.7 | 43.2 | 10.98 | 651.8 | 129.8 | 32.50 | 3.0 |
| sum-loop 5M | 620.1 | 73.6 | 18.30 | 620.1 | 73.6 | 18.55 | 6701.4 | 1034.9 | 258.17 | 13.9 |
| queens 8 x5 | 99.7 | 23.5 | 5.97 | 99.8 | 23.5 | 6.04 | 526.5 | 96.3 | 24.26 | 4.0 |
| list map/reverse 300k | 549.4 | 101.7 | 28.28 | 549.4 | 103.1 | 28.15 | 1654.4 | 300.2 | 74.94 | 2.7 |
| closures 1M | 1280.1 | 230.7 | 57.37 | 1280.4 | 225.3 | 55.62 | 2508.3 | 433.6 | 108.63 | 2.0 |
| strings 100k | 153.0 | 22.8 | 4.74 | 152.7 | 23.0 | 4.68 | 284.4 | 46.3 | 11.78 | 2.5 |
| string-map 100k x10 | 432.9 | 56.1 | 13.96 | 433.0 | 56.1 | 14.05 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 764.0 | 134.2 | 33.45 | 764.0 | 132.9 | 33.04 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 756.9 | 109.4 | 27.14 | 757.0 | 108.1 | 27.01 | 22551.5 | 3334.5 | 826.69 | 30.6 |
| vectors 100k x20 | 943.8 | 120.9 | 30.24 | 943.9 | 119.9 | 30.27 | 7048.0 | 1105.7 | 276.38 | 9.1 |
| quicksort 100k | 1317.7 | 265.2 | 65.43 | 1317.3 | 265.2 | 65.24 | 9377.4 | 1769.4 | 440.21 | 6.7 |
| deep recursion 10k x100 | 464.2 | 73.3 | 18.37 | 464.3 | 73.2 | 18.39 | 973.9 | 143.6 | 35.74 | 1.9 |
| set! loop 2M | 288.0 | 59.5 | 14.62 | 288.2 | 59.8 | 14.73 | 5039.9 | 766.2 | 190.60 | 12.9 |
| conditionals 200k | 362.8 | 94.5 | 23.23 | 362.9 | 95.5 | 23.62 | 1565.6 | 296.6 | 73.49 | 3.1 |
| variadic + 1M | 345.1 | 38.9 | 9.73 | 345.2 | 39.2 | 9.74 | 1502.2 | 229.2 | 57.03 | 5.9 |
| keyword calls 100k x3 | 802.5 | 149.7 | 37.32 | 802.6 | 151.5 | 37.83 | 3616.8 | 647.9 | 161.52 | 4.3 |
| cadr 1M | 312.1 | 41.8 | 10.49 | 312.1 | 41.7 | 10.43 | 2617.5 | 515.8 | 127.54 | 12.2 |
| assoc 100 x200k | 999.7 | 124.5 | 31.11 | 999.8 | 130.0 | 31.90 | 11010.0 | 2123.7 | 528.16 | 16.6 |
| vector-for-each 100k x20 | 1512.0 | 238.3 | 59.32 | 1512.2 | 233.2 | 58.83 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1034.1 | 191.3 | 47.27 | 1033.4 | 191.7 | 48.16 | 19731.8 | 4161.2 | 1035.77 | 21.5 |
| fold 100k x10 | 800.6 | 142.4 | 35.44 | 800.6 | 145.0 | 36.15 | 1579.9 | 296.7 | 72.81 | 2.0 |
| scheme fold 100k x10 | 791.8 | 113.8 | 28.34 | 791.7 | 115.2 | 28.66 | 1982.0 | 338.9 | 83.72 | 2.9 |
| apply 500k | 560.1 | 66.8 | 16.92 | 560.1 | 66.8 | 16.48 | 1772.5 | 295.8 | 73.45 | 4.5 |
| dynamic-wind 200k | 616.2 | 111.5 | 27.83 | 616.3 | 109.3 | 27.23 | 2186.1 | 416.9 | 104.09 | 3.8 |
| parameterize 200k | 459.3 | 69.5 | 17.16 | 459.5 | 70.1 | 17.49 | 4141.0 | 799.8 | 199.45 | 11.4 |
| guard 200k | 771.6 | 129.4 | 32.17 | 771.7 | 129.4 | 32.29 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.1 | 39.0 | 9.66 | 329.2 | 38.5 | 9.66 | 1442.0 | 214.1 | 53.20 | 5.5 |
| native, 1 arg 1M | 385.1 | 45.7 | 11.37 | 385.1 | 45.9 | 11.32 | 1522.4 | 230.6 | 57.13 | 5.0 |
| native, 3 args 1M | 447.0 | 55.4 | 13.86 | 447.2 | 54.3 | 13.45 | 1669.0 | 254.0 | 63.13 | 4.7 |
| apply append 2000 lists x300 | 163.6 | 29.0 | 7.25 | 163.8 | 30.0 | 7.19 | 66904.0 | 10141.3 | 2520.62 | 350.7 |
| merge sort 20k ordered + reversed | 718.7 | 134.1 | 33.28 | 723.8 | 135.5 | 33.46 | 3680.4 | 716.5 | 177.06 | 5.3 |
| list-sort 20k ordered + reversed | 57.6 | 10.7 | 2.51 | 57.8 | 11.9 | 2.70 | 1222155.6 | 205449.6 | 50922.58 | 18880.0 |
| vector-find-median 100k random x5 | 1589.2 | 236.4 | 58.66 | 1589.5 | 236.9 | 58.72 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.1 | 85.3 | 20.76 | 316.4 | 85.8 | 20.43 | 113253.4 | 18965.5 | 4658.18 | 228.0 |
| string-split lines 5k x5 | 22.9 | 4.2 | 1.11 | 22.9 | 4.2 | 1.12 | 26.3 | 4.7 | 0.94 | 0.8 |
| words 5k lines x2 | 649.1 | 138.6 | 34.26 | 648.7 | 137.6 | 34.05 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.0 | 59.7 | 14.72 | 340.1 | 60.5 | 14.86 | 412.5 | 71.4 | 17.72 | 1.2 |
| string port table 3000 rows x10 | 304.5 | 55.7 | 13.66 | 304.3 | 56.2 | 13.83 | 1534.0 | 291.1 | 71.98 | 5.2 |
| records 500k | 794.7 | 113.1 | 27.92 | 794.9 | 112.1 | 27.80 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 640.3 | 80.5 | 20.01 | 640.0 | 80.3 | 20.01 | 4107.5 | 861.2 | 213.17 | 10.7 |
| hex numbers 200k | 737.4 | 113.9 | 27.88 | 737.7 | 114.0 | 28.37 | 1673.7 | 275.1 | 67.61 | 2.4 |
| hook fan-out 5 x100k | 616.3 | 101.6 | 25.10 | 616.4 | 101.7 | 25.19 | 2901.8 | 582.9 | 141.94 | 5.6 |
| error objects 200k | 857.7 | 157.0 | 38.55 | 858.7 | 156.9 | 39.49 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.5 | 36.8 | 9.23 | 173.5 | 37.2 | 9.23 | 212.4 | 41.7 | 10.38 | 1.1 |
| read 2000 data rows x10 | 194.2 | 37.5 | 9.30 | 195.6 | 37.8 | 9.30 | 1347.3 | 297.5 | 72.93 | 7.8 |
| write 2000 data rows x10 | 210.1 | 43.6 | 10.62 | 210.1 | 43.7 | 10.75 | 513.5 | 94.3 | 23.36 | 2.2 |
| call from Rust 100k | 39.6 | 5.3 | 1.45 | 39.6 | 6.0 | 1.50 | 146.0 | 23.0 | 5.74 | 3.8 |
| compile 2000 definitions | 431.5 | 110.6 | 26.50 | 433.0 | 110.8 | 26.84 | 8921.5 | 2154.6 | 519.42 | 19.3 |
| compile 1000 macro uses | 186.9 | 46.9 | 11.41 | 187.7 | 46.6 | 11.29 | 1365.7 | 255.6 | 62.08 | 5.5 |
| 1M live pairs, 3M churned | 1076.3 | 181.7 | 44.93 | 1076.0 | 182.7 | 45.58 | 6522.0 | 1034.4 | 255.29 | 5.6 |
| mapping, string keys | 280.1 | 58.3 | 14.46 | 280.1 | 58.9 | 14.56 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 101.5 | 23.5 | 5.79 | 101.6 | 23.1 | 5.64 | 140.2 | 34.0 | 6.63 | 1.2 |
| hashmap, symbol keys | 99.8 | 22.4 | 5.41 | 99.9 | 22.6 | 5.55 | 140.5 | 36.6 | 6.64 | 1.2 |
| set, string keys | 98.0 | 22.7 | 5.47 | 98.1 | 22.7 | 5.49 | 124.6 | 29.1 | 6.21 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 388.6 | 82.2 | 20.14 | 388.6 | 88.0 | 21.52 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 820.1 | 134.4 | 33.73 | 819.9 | 136.0 | 33.74 | n/a | n/a | n/a | n/a |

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
