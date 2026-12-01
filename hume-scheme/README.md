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
`src/` at 1215fc7fe, 2026-12-01, on mains power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.02 | 0.7 | 0.03 | 959.1 | 52.32 | 1699.2 |
| fib 27 | 311.5 | 12.26 | 311.5 | 11.92 | 555.9 | 23.31 | 2.0 |
| tak 18 12 6 x10 | 301.6 | 10.62 | 301.9 | 10.69 | 652.8 | 29.26 | 2.7 |
| sum-loop 5M | 930.3 | 51.48 | 930.7 | 52.03 | 6702.4 | 235.78 | 4.5 |
| queens 8 x5 | 110.6 | 6.92 | 111.0 | 7.01 | 527.0 | 22.38 | 3.2 |
| list map/reverse 300k | 484.8 | 16.82 | 485.0 | 17.12 | 1653.8 | 68.81 | 4.0 |
| closures 1M | 1521.0 | 60.99 | 1521.1 | 59.45 | 2508.5 | 102.51 | 1.7 |
| strings 100k | 135.1 | 4.10 | 134.8 | 3.90 | 285.4 | 10.69 | 2.7 |
| vectors 100k x20 | 1259.9 | 47.57 | 1260.0 | 47.91 | 7048.3 | 257.33 | 5.4 |
| quicksort 100k | 1455.7 | 69.26 | 1447.2 | 70.16 | 9372.7 | 403.25 | 5.7 |
| deep recursion 10k x100 | 537.1 | 21.11 | 537.2 | 19.71 | 973.7 | 33.09 | 1.7 |
| set! loop 2M | 552.0 | 27.43 | 552.2 | 28.05 | 5040.4 | 179.10 | 6.4 |
| variadic + 1M | 378.0 | 12.36 | 378.1 | 12.31 | 1501.6 | 53.70 | 4.4 |
| keyword calls 100k x3 | 827.5 | 34.37 | 827.6 | 34.07 | 3615.9 | 150.08 | 4.4 |
| cadr 1M | 373.0 | 14.29 | 373.2 | 14.00 | 2617.0 | 118.49 | 8.5 |
| assoc 100 x200k | 837.0 | 29.10 | 837.2 | 32.50 | 11009.1 | 496.36 | 15.3 |
| vector-for-each 100k x20 | 1510.2 | 52.01 | 1510.3 | 51.34 | n/a | n/a | n/a |
| map two lists 100k x10 | 1049.1 | 41.69 | 1053.8 | 39.23 | 19731.6 | 969.86 | 24.7 |
| apply 500k | 521.5 | 17.19 | 521.6 | 16.91 | 1771.8 | 68.69 | 4.1 |
| dynamic-wind 200k | 611.6 | 24.24 | 611.6 | 23.85 | 2186.4 | 97.27 | 4.1 |
| parameterize 200k | 493.0 | 18.45 | 493.0 | 18.59 | 4141.2 | 186.28 | 10.0 |
| guard 200k | 828.3 | 33.98 | 828.5 | 34.14 | n/a | n/a | n/a |
| native, 0 args 1M | 367.0 | 12.24 | n/a | n/a | 1442.5 | 50.78 | n/a |
| native, 1 arg 1M | 427.1 | 14.93 | n/a | n/a | 1522.1 | 54.61 | n/a |
| native, 3 args 1M | 489.1 | 17.15 | n/a | n/a | 1668.8 | 60.89 | n/a |
| apply append 2000 lists x300 | 154.0 | 9.21 | 154.1 | 9.18 | 67213.7 | 2423.09 | 264.0 |
| merge sort 20k ordered + reversed | 806.3 | 38.20 | 801.5 | 37.95 | 3679.5 | 163.76 | 4.3 |
| split lines 5k x5 | 360.2 | 28.56 | 360.7 | 28.38 | 113261.3 | 4441.59 | 156.5 |
| words 5k lines x2 | 694.0 | 35.97 | 692.3 | 36.45 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 386.0 | 17.61 | 386.1 | 18.02 | 408.4 | 16.82 | 0.9 |
| string port table 3000 rows x10 | 351.4 | 13.60 | 351.6 | 13.24 | 1532.9 | 68.94 | 5.2 |
| records 500k | 933.1 | 31.57 | 932.8 | 32.08 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 565.0 | 20.56 | 565.1 | 20.36 | 4106.5 | 200.72 | 9.9 |
| hex numbers 200k | 890.3 | 32.43 | 890.8 | 32.97 | 1674.0 | 65.91 | 2.0 |
| hook fan-out 5 x100k | 644.6 | 28.35 | 644.7 | 28.84 | 2901.4 | 138.76 | 4.8 |
| error objects 200k | 911.6 | 41.40 | 912.1 | 39.26 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 253.7 | 13.45 | 253.8 | 13.55 | 213.0 | 10.12 | 0.7 |
| read 2000 data rows x10 | 277.7 | 11.84 | 277.9 | 11.65 | 1349.0 | 69.11 | 5.9 |
| write 2000 data rows x10 | 186.7 | 8.29 | 186.5 | 8.12 | 516.1 | 22.73 | 2.8 |
| call from Rust 100k | 38.8 | 1.26 | 38.8 | 1.41 | 146.3 | 5.65 | 4.0 |
| compile 2000 definitions | 457.9 | 24.35 | 460.5 | 24.17 | 8934.5 | 514.70 | 21.3 |
| compile 1000 macro uses | 199.9 | 10.57 | 200.5 | 10.69 | 1365.7 | 59.76 | 5.6 |
| 1M live pairs, 3M churned | 1161.5 | 63.86 | 1161.8 | 63.82 | 6522.9 | 245.55 | 3.8 |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`.

hume-scheme starts in well under a millisecond, where a Steel engine takes about 55
ms on mains power and 90 ms on battery. On every workload both engines run,
hume-scheme retires fewer instructions, with one exception: `equal?` on nested data,
where Steel retires about 0.8 times as many. The workloads Steel cannot run call
`vector-for-each`, `char-alphabetic?`, `guard` or `define-record-type`, which stock
Steel does not define. The two `write`s print the same rows as texts of different
lengths.

## Checking for regressions

Run the bench on the same machine and toolchain as the table, and compare the
instruction columns. About 2% is noise, and a change elsewhere in the crate can move a
workload by up to 10% through code layout alone, so re-run before reading a small
difference. When a change moves the numbers on purpose, replace the table and its
heading line.
