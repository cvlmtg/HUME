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

Apple M4 Pro, macOS, rustc 1.100.0, HUME's ship profile (LTO, one codegen unit);
`src/` at 7ed3b613e, 2026-11-30, on mains power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 1.0 | 0.06 | 1.0 | 0.07 | 1022.5 | 57.14 | 816.3 |
| fib 27 | 320.6 | 13.00 | 320.8 | 12.87 | 556.0 | 25.88 | 2.0 |
| tak 18 12 6 x10 | 309.3 | 11.53 | 309.4 | 11.82 | 651.0 | 31.43 | 2.7 |
| sum-loop 5M | 910.1 | 54.99 | 910.5 | 54.49 | 6699.9 | 247.53 | 4.5 |
| queens 8 x5 | 113.9 | 7.54 | 114.0 | 7.65 | 525.8 | 23.83 | 3.1 |
| list map/reverse 300k | 602.2 | 21.02 | 602.5 | 20.01 | 1655.2 | 73.96 | 3.7 |
| closures 1M | 1604.1 | 77.90 | 1603.9 | 75.63 | 2510.1 | 110.69 | 1.5 |
| strings 100k | 140.5 | 4.05 | 140.2 | 4.00 | 283.5 | 11.40 | 2.9 |
| vectors 100k x20 | 1509.8 | 63.17 | 1509.6 | 63.70 | 7048.7 | 272.29 | 4.3 |
| quicksort 100k | 1675.3 | 96.50 | 1685.3 | 87.91 | 9374.7 | 430.24 | 4.9 |
| deep recursion 10k x100 | 550.2 | 22.20 | 550.3 | 22.25 | 972.7 | 35.39 | 1.6 |
| set! loop 2M | 544.1 | 31.38 | 544.5 | 30.23 | 5040.9 | 188.67 | 6.2 |
| variadic + 1M | 342.0 | 12.96 | 342.1 | 12.44 | 1501.2 | 57.05 | 4.6 |
| cadr 1M | 365.0 | 14.34 | 365.4 | 14.57 | 2615.2 | 127.34 | 8.7 |
| assoc 100 x200k | 2095.8 | 81.99 | 2095.6 | 82.20 | 11009.3 | 526.73 | 6.4 |
| vector-for-each 100k x20 | 1567.6 | 54.72 | 1568.0 | 56.88 | n/a | n/a | n/a |
| map two lists 100k x10 | 1344.5 | 57.41 | 1345.7 | 57.53 | 19733.6 | 1033.68 | 18.0 |
| apply 500k | 597.6 | 22.22 | 597.6 | 22.44 | 1773.7 | 72.65 | 3.2 |
| dynamic-wind 200k | 681.1 | 27.44 | 680.9 | 26.20 | 2270.7 | 108.41 | 4.1 |
| parameterize 200k | 514.9 | 18.67 | 514.6 | 20.78 | 4142.7 | 195.98 | 9.4 |
| guard 200k | 888.1 | 39.17 | 888.2 | 38.27 | n/a | n/a | n/a |
| native, 0 args 1M | 464.0 | 17.91 | n/a | n/a | 1443.4 | 52.02 | n/a |
| native, 1 arg 1M | 535.0 | 21.82 | n/a | n/a | 1522.3 | 56.50 | n/a |
| native, 3 args 1M | 619.4 | 24.05 | n/a | n/a | 1667.6 | 63.34 | n/a |
| apply append 2000 lists x300 | 259.4 | 12.33 | 259.5 | 12.35 | 66915.4 | 2485.80 | 201.3 |
| merge sort 20k ordered + reversed | 933.9 | 45.86 | 933.5 | 45.53 | 3679.8 | 171.16 | 3.8 |
| split lines 5k x5 | 670.9 | 36.74 | 670.9 | 33.41 | 113240.1 | 4627.09 | 138.5 |
| words 5k lines x2 | 810.4 | 43.88 | 810.3 | 43.45 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 600.5 | 25.33 | 601.1 | 25.18 | 412.1 | 17.54 | 0.7 |
| string port table 3000 rows x10 | 363.1 | 14.44 | 363.2 | 14.64 | 1533.5 | 72.59 | 5.0 |
| records 500k | 1182.2 | 41.24 | 1182.4 | 40.89 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 1141.9 | 37.39 | 1141.6 | 37.80 | 4106.1 | 204.59 | 5.4 |
| hex numbers 200k | 909.2 | 34.50 | 909.4 | 34.58 | 1672.3 | 66.29 | 1.9 |
| hook fan-out 5 x100k | 726.2 | 33.87 | 726.3 | 33.91 | 2903.6 | 141.75 | 4.2 |
| error objects 200k | 994.3 | 42.95 | 994.8 | 43.08 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 506.1 | 27.55 | 505.8 | 27.57 | 212.1 | 10.15 | 0.4 |
| read 2000 data rows x10 | 284.1 | 12.12 | 284.2 | 12.33 | 1376.6 | 72.29 | 5.9 |
| write 2000 data rows x10 | 290.8 | 15.57 | 290.8 | 15.33 | 513.7 | 23.08 | 1.5 |
| call from Rust 100k | 42.0 | 1.52 | 42.0 | 1.50 | 145.3 | 5.77 | 3.8 |
| compile 2000 definitions | 469.8 | 24.90 | 470.7 | 24.97 | 8955.9 | 509.80 | 20.4 |
| compile 1000 macro uses | 204.1 | 10.61 | 204.3 | 10.92 | 1366.4 | 64.66 | 5.9 |
| 1M live pairs, 3M churned | 1408.2 | 75.84 | 1398.1 | 76.70 | 6523.9 | 247.69 | 3.2 |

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
