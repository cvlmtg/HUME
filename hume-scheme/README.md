# hume-scheme

HUME's own Scheme interpreter: R7RS-small, except that a continuation can only escape
(no re-entry) and numbers are 64-bit integers and floats. The conformance target, the
design and the step plan are in [`docs/R7RS.md`](../docs/R7RS.md).

## Why it exists

HUME's plugins and configuration run on Steel. This crate is there for two reasons.

- **An experiment.** A Scheme written from the report up: reader, hygienic macro
  expander, compiler, register VM and garbage collector, in safe Rust with no
  dependency past `std` and `rustc-hash`. It is also a way to learn how each of those
  parts works.
- **Control.** When a bug turns up in an interpreter someone else maintains, HUME waits
  for an upstream release or carries a patched copy until one comes. With its own
  interpreter, HUME fixes the bug when it finds it, and can shape the embedding API
  around what the editor needs.

Moving HUME's scripting onto it is one of the later steps in
[`docs/R7RS.md`](../docs/R7RS.md#later-steps). That move makes sense only if it costs
no speed, which is what the benchmarks below check.

## Tests

```
cargo test -p hume-scheme
```

Each module has unit tests next to it. `tests/r7rs/` holds chibi-scheme's R7RS test
suite, split one file per report section, and `tests/conformance/` runs every form of
it. Its skip list names each excluded case and the reason. `tests/srfi/` holds
chibi-scheme's tests of the SRFI libraries, which the same runner evaluates.

## Benchmarks

```
cargo bench -p hume-scheme --bench vm
```

The bench answers one question: is hume-scheme fast enough that moving HUME onto it
costs no speed? It is not a contest. Its second use is as the regression reference:
the table below records where each workload stands.

Each workload in `benches/vm/workloads.rs` runs on three engines:

- **eval**: the workload's definitions evaluated in the REPL environment, with the
  embedder's natives defined.
- **program**: the definitions as a library that an R7RS program imports.
- **Steel**: stock Steel 0.8.3, the interpreter HUME's scripting runs on today.

Each engine runs each workload in a process of its own, five times. The table gives
the instructions retired per run (Mi, millions), net of a process that only sets up,
and the fastest run's wall time. Instructions retired are the number to compare: they
are the same from run to run for one binary and barely move with machine load. Wall
times move together with the machine's state, such as running on battery, so the last
column divides Steel's time by the program engine's, which stays comparable across
runs. The startup row gives the instructions of one start, net of a process that
starts half as many times (200 for hume-scheme, 5 for Steel), and the fastest start:
one start is too small to measure against the cost of a process. The counts come from
macOS's `/usr/bin/time -l`, so the table runs on macOS only. `RUNS` sets the runs per
process. `n/a` marks a workload an engine cannot run: Steel lacks
some of the procedures or syntax it uses, and the program engine has no embedder natives. The
two hume-scheme engines must return the same value, or the bench fails. A Steel value
that differs is listed under the table.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-02, on battery power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.06 | 0.7 | 0.07 | 955.0 | 88.70 | 1231.9 |
| fib 27 | 311.3 | 20.32 | 311.6 | 20.50 | 555.7 | 38.88 | 1.9 |
| tak 18 12 6 x10 | 302.3 | 18.30 | 302.4 | 18.04 | 651.3 | 49.58 | 2.7 |
| sum-loop 5M | 935.1 | 86.14 | 935.4 | 87.14 | 6702.5 | 397.32 | 4.6 |
| queens 8 x5 | 111.1 | 12.01 | 111.1 | 11.58 | 526.7 | 36.51 | 3.2 |
| list map/reverse 300k | 488.3 | 31.54 | 488.6 | 28.96 | 1654.2 | 113.98 | 3.9 |
| closures 1M | 1524.7 | 104.41 | 1524.3 | 103.50 | 2508.8 | 167.10 | 1.6 |
| strings 100k | 135.7 | 6.39 | 135.7 | 6.44 | 285.1 | 17.79 | 2.8 |
| vectors 100k x20 | 1264.0 | 79.57 | 1264.3 | 79.47 | 7048.1 | 425.63 | 5.4 |
| quicksort 100k | 1462.9 | 115.97 | 1455.4 | 117.82 | 9378.8 | 658.77 | 5.6 |
| deep recursion 10k x100 | 537.2 | 33.32 | 537.3 | 33.13 | 973.6 | 54.60 | 1.6 |
| set! loop 2M | 554.1 | 47.28 | 554.1 | 47.33 | 5040.1 | 285.21 | 6.0 |
| variadic + 1M | 379.0 | 20.14 | 379.1 | 20.29 | 1501.5 | 85.57 | 4.2 |
| keyword calls 100k x3 | 827.6 | 56.95 | 827.7 | 56.64 | 3617.3 | 243.99 | 4.3 |
| cadr 1M | 374.1 | 22.88 | 374.1 | 21.71 | 2616.6 | 194.18 | 8.9 |
| assoc 100 x200k | 828.6 | 50.83 | 828.5 | 50.34 | 11010.7 | 817.46 | 16.2 |
| vector-for-each 100k x20 | 1522.5 | 90.88 | 1522.3 | 89.91 | n/a | n/a | n/a |
| map two lists 100k x10 | 1059.7 | 68.40 | 1064.0 | 67.11 | 19733.9 | 1587.74 | 23.7 |
| apply 500k | 530.3 | 28.90 | 530.1 | 28.87 | 1772.1 | 112.54 | 3.9 |
| dynamic-wind 200k | 614.3 | 38.85 | 614.3 | 39.89 | 2186.0 | 157.78 | 4.0 |
| parameterize 200k | 494.0 | 30.15 | 494.1 | 30.61 | 4140.8 | 299.99 | 9.8 |
| guard 200k | 836.4 | 56.29 | 837.0 | 57.23 | n/a | n/a | n/a |
| native, 0 args 1M | 368.0 | 20.06 | n/a | n/a | 1442.7 | 83.52 | n/a |
| native, 1 arg 1M | 428.0 | 23.92 | n/a | n/a | 1522.4 | 86.45 | n/a |
| native, 3 args 1M | 490.0 | 29.78 | n/a | n/a | 1670.1 | 97.18 | n/a |
| apply append 2000 lists x300 | 156.2 | 15.31 | 155.9 | 14.80 | 66599.1 | 3826.27 | 258.6 |
| merge sort 20k ordered + reversed | 807.7 | 63.51 | 803.2 | 61.87 | 3686.6 | 264.98 | 4.3 |
| split lines 5k x5 | 361.8 | 49.38 | 362.2 | 49.35 | 113248.6 | 7124.32 | 144.4 |
| words 5k lines x2 | 695.2 | 57.51 | 694.0 | 57.95 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 388.5 | 28.25 | 388.3 | 29.10 | 411.0 | 26.93 | 0.9 |
| string port table 3000 rows x10 | 352.8 | 21.46 | 352.7 | 20.96 | 1533.2 | 109.77 | 5.2 |
| records 500k | 934.6 | 49.42 | 934.7 | 49.98 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 550.0 | 33.22 | 550.3 | 33.81 | 4108.9 | 321.56 | 9.5 |
| hex numbers 200k | 892.2 | 52.44 | 893.0 | 52.74 | 1674.5 | 105.74 | 2.0 |
| hook fan-out 5 x100k | 648.9 | 47.83 | 649.0 | 47.35 | 2904.1 | 219.03 | 4.6 |
| error objects 200k | 920.4 | 61.38 | 920.9 | 61.85 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.8 | 21.67 | 256.8 | 21.65 | 211.7 | 15.94 | 0.7 |
| read 2000 data rows x10 | 278.5 | 19.17 | 278.6 | 19.01 | 1360.6 | 110.55 | 5.8 |
| write 2000 data rows x10 | 189.4 | 13.36 | 189.5 | 12.54 | 512.9 | 36.46 | 2.9 |
| call from Rust 100k | 39.0 | 2.03 | 38.8 | 2.06 | 145.4 | 9.10 | 4.4 |
| compile 2000 definitions | 461.2 | 39.19 | 464.1 | 41.22 | 8921.7 | 772.60 | 18.7 |
| compile 1000 macro uses | 200.6 | 17.16 | 201.4 | 17.00 | 1365.1 | 100.16 | 5.9 |
| 1M live pairs, 3M churned | 1167.7 | 100.25 | 1168.2 | 100.13 | 6520.8 | 377.84 | 3.8 |
| mapping, string keys | 391.4 | 30.33 | 391.7 | 30.34 | n/a | n/a | n/a |
| hashmap, string keys | 125.0 | 10.23 | 125.1 | 10.22 | 140.6 | 10.19 | 1.0 |
| hashmap, symbol keys | 124.7 | 10.13 | 124.8 | 10.14 | 140.8 | 10.16 | 1.0 |
| set, string keys | 121.4 | 10.32 | 121.5 | 10.33 | 124.1 | 9.30 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 498.9 | 37.23 | 498.6 | 37.05 | n/a | n/a | n/a |
| 20k live collections, 3M churned | 893.3 | 72.87 | 893.6 | 72.86 | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`.

hume-scheme starts in well under a millisecond, where a Steel engine takes about 55
ms on mains power and 90 ms on battery. On every workload both engines run,
hume-scheme retires fewer instructions, with one exception: `equal?` on nested data,
where Steel retires about 0.8 times as many. The workloads Steel cannot run call
`vector-for-each`, `char-alphabetic?`, `guard`, `define-record-type` or SRFI 146's
mappings, which stock Steel does not define. The two `write`s print the same rows as
texts of different lengths.

## Checking for regressions

Run the bench on the same machine and toolchain as the table, and compare the
instruction columns. About 2% is noise, and a change elsewhere in the crate can move a
workload by up to 10% through code layout alone, so re-run before reading a small
difference. When a change moves the numbers on purpose, replace the table and its
heading line.
