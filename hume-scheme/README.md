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
it. Its skip list names each excluded case and the reason.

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
are the same from run to run for one binary and barely move with machine load. The
counts come from macOS's `/usr/bin/time -l`, so the table runs on macOS only. `RUNS`
sets the runs per process. `n/a` marks a workload an engine cannot run: Steel lacks
some of the procedures or syntax it uses, and the program engine has no embedder natives. The
two hume-scheme engines must return the same value, or the bench fails. A Steel value
that differs is listed under the table.

Apple M4 Pro, macOS, rustc 1.100.0, HUME's ship profile (LTO, one codegen unit);
`src/` at 032f29a1d, 2026-11-25.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms |
|---|--:|--:|--:|--:|--:|--:|
| startup | 0.7 | 0.03 | 0.9 | 0.04 | 1022.7 | 55.29 |
| fib 27 | 320.4 | 15.67 | 320.5 | 14.92 | 555.1 | 24.87 |
| tak 18 12 6 x10 | 310.0 | 13.26 | 310.0 | 12.46 | 651.5 | 30.79 |
| sum-loop 5M | 935.1 | 53.54 | 935.2 | 53.36 | 6701.6 | 248.62 |
| queens 8 x5 | 113.9 | 7.51 | 113.9 | 7.34 | 526.7 | 23.44 |
| list map/reverse 300k | 611.8 | 21.01 | 611.7 | 21.04 | 1653.4 | 71.98 |
| closures 1M | 1600.1 | 67.26 | 1601.4 | 67.29 | 2508.7 | 105.82 |
| strings 100k | 140.6 | 4.03 | 140.2 | 4.02 | 284.5 | 10.94 |
| vectors 100k x20 | 1493.4 | 57.10 | 1493.5 | 57.02 | 7049.0 | 272.98 |
| quicksort 100k | 1682.6 | 86.58 | 1682.2 | 86.56 | 9382.8 | 422.16 |
| deep recursion 10k x100 | 552.2 | 26.35 | 552.3 | 25.66 | 973.0 | 35.10 |
| set! loop 2M | 554.1 | 31.99 | 554.1 | 29.79 | 5039.4 | 187.45 |
| variadic + 1M | 383.0 | 14.94 | 383.1 | 14.89 | 1502.0 | 56.41 |
| cadr 1M | 366.0 | 15.51 | 366.1 | 15.82 | 2618.2 | 125.49 |
| assoc 100 x200k | 2091.0 | 81.57 | 2091.0 | 81.61 | 11009.2 | 524.18 |
| vector-for-each 100k x20 | 1559.4 | 57.07 | 1559.5 | 57.00 | n/a | n/a |
| map two lists 100k x10 | 1366.0 | 59.17 | 1366.3 | 58.83 | 19735.5 | 1016.39 |
| apply 500k | 635.6 | 23.19 | 635.7 | 23.38 | 1772.7 | 72.50 |
| dynamic-wind 200k | 686.4 | 25.56 | 686.3 | 25.89 | 2186.2 | 102.49 |
| parameterize 200k | 531.9 | 20.21 | 532.5 | 19.98 | 4141.0 | 193.54 |
| guard 200k | 915.4 | 37.27 | 915.9 | 37.28 | n/a | n/a |
| native, 0 args 1M | 471.1 | 18.26 | n/a | n/a | 1443.4 | 52.08 |
| native, 1 arg 1M | 542.0 | 20.44 | n/a | n/a | 1522.2 | 56.23 |
| native, 3 args 1M | 630.0 | 23.14 | n/a | n/a | 1669.2 | 62.97 |
| apply append 2000 lists x300 | 262.5 | 12.23 | 262.7 | 12.24 | 67099.0 | 2465.10 |
| merge sort 20k ordered + reversed | 929.2 | 44.26 | 929.3 | 45.33 | 3679.0 | 170.03 |
| split lines 5k x5 | 668.2 | 34.23 | 668.6 | 35.77 | 113232.4 | 4565.54 |
| words 5k lines x2 | 798.1 | 40.02 | 797.2 | 40.36 | n/a | n/a |
| string->list round trip 5k lines x4 | 606.9 | 25.37 | 607.4 | 25.62 | 412.0 | 17.30 |
| string port table 3000 rows x10 | 374.7 | 16.57 | 374.8 | 16.58 | 1534.0 | 71.73 |
| records 500k | 1192.5 | 43.04 | 1192.7 | 43.57 | n/a | n/a |
| assoc string keys 148 x50k | 1140.0 | 37.39 | 1140.0 | 37.06 | 4106.5 | 204.52 |
| hex numbers 200k | 897.0 | 32.80 | 897.6 | 32.88 | 1672.7 | 67.82 |
| hook fan-out 5 x100k | 730.5 | 33.05 | 730.6 | 33.40 | 2903.1 | 141.32 |
| error objects 200k | 1023.1 | 44.35 | 1022.1 | 44.55 | n/a | n/a |
| equal? 500 hunks x250 | 506.0 | 27.59 | 505.8 | 27.86 | 212.5 | 9.99 |
| read 2000 data rows x10 | 301.6 | 12.10 | 301.8 | 12.32 | 1348.4 | 71.04 |
| write 2000 data rows x10 | 291.3 | 15.16 | 292.0 | 14.74 | 514.8 | 23.01 |
| call from Rust 100k | 45.4 | 1.54 | 45.4 | 1.55 | 145.5 | 5.65 |
| compile 2000 definitions | 447.1 | 24.01 | 447.6 | 23.64 | 8947.1 | 502.96 |
| compile 1000 macro uses | 202.4 | 10.27 | 200.5 | 10.24 | 1365.3 | 59.87 |
| 1M live pairs, 3M churned | 1430.4 | 75.71 | 1430.8 | 77.13 | 6520.8 | 252.69 |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`.

hume-scheme starts in well under a millisecond, where a Steel engine takes about 55
ms. On every workload both engines run, hume-scheme retires fewer instructions, with
two exceptions: the `string->list` round trip and `equal?` on nested data, where Steel
retires about 0.7 and 0.4 times as many. The workloads Steel cannot run call
`vector-for-each`, `char-alphabetic?`, `guard` or `define-record-type`, which stock
Steel does not define. The two `write`s print the same rows as texts of different
lengths.

## Checking for regressions

Run the bench on the same machine and toolchain as the table, and compare the
instruction columns. About 2% is noise, and a change elsewhere in the crate can move a
workload by up to 10% through code layout alone, so re-run before reading a small
difference. When a change moves the numbers on purpose, replace the table and its
heading line.
