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
`src/` as committed with this table, 2026-12-02, on mains power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.02 | 0.7 | 0.03 | 958.5 | 54.21 | 1727.9 |
| fib 27 | 311.5 | 12.74 | 311.6 | 12.27 | 555.5 | 24.53 | 2.0 |
| tak 18 12 6 x10 | 302.7 | 11.12 | 302.4 | 11.22 | 652.8 | 30.04 | 2.7 |
| sum-loop 5M | 935.1 | 52.08 | 935.2 | 51.96 | 6700.7 | 246.31 | 4.7 |
| queens 8 x5 | 111.0 | 7.15 | 111.1 | 6.92 | 525.6 | 22.68 | 3.3 |
| list map/reverse 300k | 488.3 | 17.59 | 488.4 | 17.92 | 1654.0 | 72.54 | 4.0 |
| closures 1M | 1524.0 | 65.93 | 1524.3 | 65.64 | 2509.5 | 103.87 | 1.6 |
| strings 100k | 135.6 | 4.05 | 135.5 | 4.06 | 283.9 | 11.06 | 2.7 |
| vectors 100k x20 | 1263.9 | 50.53 | 1264.1 | 50.14 | 7048.0 | 269.51 | 5.4 |
| quicksort 100k | 1460.8 | 71.51 | 1452.5 | 72.09 | 9373.8 | 421.03 | 5.8 |
| deep recursion 10k x100 | 537.2 | 20.65 | 537.3 | 20.91 | 972.2 | 34.46 | 1.6 |
| set! loop 2M | 554.5 | 29.86 | 554.2 | 29.73 | 5040.3 | 182.59 | 6.1 |
| variadic + 1M | 379.1 | 12.57 | 379.1 | 12.77 | 1502.2 | 55.78 | 4.4 |
| keyword calls 100k x3 | 828.0 | 34.86 | 827.8 | 35.41 | 3618.0 | 153.95 | 4.3 |
| cadr 1M | 374.1 | 13.94 | 374.1 | 14.09 | 2616.9 | 123.62 | 8.8 |
| assoc 100 x200k | 828.4 | 36.61 | 828.5 | 36.61 | 11010.6 | 517.16 | 14.1 |
| vector-for-each 100k x20 | 1522.3 | 55.64 | 1522.3 | 58.38 | n/a | n/a | n/a |
| map two lists 100k x10 | 1061.2 | 42.26 | 1065.9 | 41.85 | 19733.2 | 1003.82 | 24.0 |
| apply 500k | 528.5 | 18.02 | 528.6 | 18.65 | 1771.6 | 71.94 | 3.9 |
| dynamic-wind 200k | 614.5 | 24.73 | 614.6 | 24.58 | 2186.7 | 99.96 | 4.1 |
| parameterize 200k | 494.3 | 18.61 | 494.5 | 19.57 | 4142.2 | 191.92 | 9.8 |
| guard 200k | 838.6 | 36.13 | 839.2 | 38.46 | n/a | n/a | n/a |
| native, 0 args 1M | 368.0 | 12.42 | n/a | n/a | 1442.1 | 53.31 | n/a |
| native, 1 arg 1M | 428.1 | 15.60 | n/a | n/a | 1522.5 | 55.86 | n/a |
| native, 3 args 1M | 490.0 | 17.48 | n/a | n/a | 1670.1 | 62.69 | n/a |
| apply append 2000 lists x300 | 155.2 | 9.46 | 155.3 | 9.16 | 67196.2 | 2434.86 | 265.7 |
| merge sort 20k ordered + reversed | 807.7 | 39.36 | 803.0 | 38.73 | 3684.0 | 166.72 | 4.3 |
| split lines 5k x5 | 361.8 | 28.08 | 362.3 | 28.12 | 113243.8 | 4508.68 | 160.3 |
| words 5k lines x2 | 696.1 | 36.62 | 694.4 | 36.61 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 388.0 | 18.05 | 388.1 | 17.62 | 410.9 | 17.27 | 1.0 |
| string port table 3000 rows x10 | 352.7 | 13.59 | 353.1 | 13.44 | 1533.4 | 70.92 | 5.3 |
| records 500k | 934.1 | 32.66 | 934.2 | 31.66 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 550.3 | 20.96 | 550.0 | 21.07 | 4106.3 | 206.02 | 9.8 |
| hex numbers 200k | 892.2 | 33.48 | 892.3 | 32.98 | 1671.8 | 65.76 | 2.0 |
| hook fan-out 5 x100k | 648.3 | 29.06 | 648.4 | 28.84 | 2901.7 | 139.04 | 4.8 |
| error objects 200k | 922.5 | 41.56 | 922.6 | 41.25 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 257.9 | 13.40 | 257.7 | 13.59 | 211.7 | 10.47 | 0.8 |
| read 2000 data rows x10 | 278.2 | 11.95 | 278.5 | 11.93 | 1348.3 | 69.88 | 5.9 |
| write 2000 data rows x10 | 189.3 | 8.37 | 189.3 | 8.32 | 514.5 | 22.20 | 2.7 |
| call from Rust 100k | 38.9 | 1.26 | 38.9 | 1.30 | 144.9 | 5.64 | 4.3 |
| compile 2000 definitions | 460.8 | 25.64 | 463.0 | 26.49 | 8941.7 | 492.75 | 18.6 |
| compile 1000 macro uses | 200.1 | 10.97 | 200.7 | 11.06 | 1366.0 | 59.05 | 5.3 |
| 1M live pairs, 3M churned | 1165.5 | 61.38 | 1165.4 | 61.92 | 6522.1 | 242.48 | 3.9 |
| mapping, string keys | 406.6 | 20.51 | 406.6 | 20.54 | n/a | n/a | n/a |
| hashmap, string keys | 126.2 | 6.63 | 126.3 | 6.57 | 140.1 | 6.58 | 1.0 |
| hashmap, symbol keys | 125.2 | 6.41 | 125.3 | 6.53 | 140.1 | 6.60 | 1.0 |
| set, string keys | 120.3 | 6.10 | 120.4 | 6.25 | 124.2 | 5.78 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 536.2 | 26.26 | 536.0 | 26.35 | n/a | n/a | n/a |
| 20k live collections, 3M churned | 895.6 | 45.72 | 895.8 | 46.04 | n/a | n/a | n/a |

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
