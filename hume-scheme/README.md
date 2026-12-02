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
| startup | 0.5 | 0.02 | 0.7 | 0.03 | 960.0 | 51.66 | 1675.5 |
| fib 27 | 311.5 | 11.43 | 311.6 | 12.03 | 555.7 | 22.93 | 1.9 |
| tak 18 12 6 x10 | 302.3 | 10.49 | 302.4 | 10.80 | 650.4 | 28.13 | 2.6 |
| sum-loop 5M | 935.1 | 50.79 | 935.3 | 52.35 | 6701.4 | 229.87 | 4.4 |
| queens 8 x5 | 111.1 | 6.94 | 111.1 | 6.88 | 526.0 | 22.12 | 3.2 |
| list map/reverse 300k | 491.3 | 18.48 | 490.1 | 17.54 | 1654.7 | 69.49 | 4.0 |
| closures 1M | 1524.2 | 62.50 | 1524.3 | 63.02 | 2509.5 | 99.62 | 1.6 |
| strings 100k | 135.7 | 3.84 | 135.5 | 3.80 | 283.9 | 10.61 | 2.8 |
| vectors 100k x20 | 1264.0 | 47.05 | 1264.1 | 47.65 | 7047.6 | 253.13 | 5.3 |
| quicksort 100k | 1460.9 | 68.49 | 1452.0 | 69.86 | 9388.4 | 398.73 | 5.7 |
| deep recursion 10k x100 | 537.2 | 19.54 | 537.3 | 19.81 | 973.8 | 32.77 | 1.7 |
| set! loop 2M | 554.1 | 28.89 | 554.1 | 27.22 | 5039.0 | 177.75 | 6.5 |
| variadic + 1M | 379.0 | 12.26 | 379.1 | 11.86 | 1502.6 | 52.34 | 4.4 |
| keyword calls 100k x3 | 827.6 | 33.20 | 827.6 | 33.20 | 3616.8 | 147.53 | 4.4 |
| cadr 1M | 374.0 | 16.13 | 374.1 | 13.77 | 2616.9 | 118.63 | 8.6 |
| assoc 100 x200k | 828.4 | 37.61 | 828.5 | 30.34 | 11009.4 | 496.30 | 16.4 |
| vector-for-each 100k x20 | 1522.2 | 52.28 | 1522.3 | 51.26 | n/a | n/a | n/a |
| map two lists 100k x10 | 1061.2 | 40.02 | 1065.9 | 39.72 | 19730.9 | 951.89 | 24.0 |
| apply 500k | 528.6 | 17.41 | 528.6 | 17.58 | 1771.4 | 68.19 | 3.9 |
| dynamic-wind 200k | 614.4 | 23.69 | 614.5 | 23.77 | 2184.7 | 95.56 | 4.0 |
| parameterize 200k | 494.2 | 18.67 | 494.3 | 18.01 | 4140.7 | 181.09 | 10.1 |
| guard 200k | 838.8 | 34.03 | 839.0 | 34.13 | n/a | n/a | n/a |
| native, 0 args 1M | 368.0 | 11.89 | n/a | n/a | 1440.9 | 50.62 | n/a |
| native, 1 arg 1M | 428.0 | 14.89 | n/a | n/a | 1522.4 | 53.04 | n/a |
| native, 3 args 1M | 490.0 | 16.88 | n/a | n/a | 1669.3 | 58.96 | n/a |
| apply append 2000 lists x300 | 155.2 | 8.59 | 155.3 | 8.87 | 67185.3 | 2363.87 | 266.6 |
| merge sort 20k ordered + reversed | 807.9 | 38.25 | 803.0 | 36.84 | 3679.6 | 162.43 | 4.4 |
| split lines 5k x5 | 361.7 | 28.24 | 362.1 | 28.43 | 113229.8 | 4356.58 | 153.2 |
| words 5k lines x2 | 695.5 | 34.98 | 694.4 | 34.75 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 388.1 | 16.77 | 388.1 | 17.61 | 414.0 | 16.65 | 0.9 |
| string port table 3000 rows x10 | 352.7 | 13.06 | 352.7 | 12.90 | 1533.2 | 67.15 | 5.2 |
| records 500k | 934.2 | 31.55 | 934.2 | 31.29 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 549.9 | 19.95 | 550.0 | 20.30 | 4106.2 | 199.12 | 9.8 |
| hex numbers 200k | 892.2 | 32.37 | 892.4 | 32.33 | 1674.0 | 64.63 | 2.0 |
| hook fan-out 5 x100k | 648.3 | 27.92 | 648.4 | 27.53 | 2924.8 | 135.08 | 4.9 |
| error objects 200k | 922.7 | 39.91 | 923.0 | 39.59 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 257.5 | 13.26 | 257.6 | 12.78 | 213.0 | 9.87 | 0.8 |
| read 2000 data rows x10 | 279.6 | 11.30 | 278.5 | 10.96 | 1347.2 | 67.08 | 6.1 |
| write 2000 data rows x10 | 189.3 | 8.19 | 189.3 | 8.04 | 514.2 | 22.82 | 2.8 |
| call from Rust 100k | 38.9 | 1.28 | 38.9 | 1.27 | 145.7 | 6.79 | 5.4 |
| compile 2000 definitions | 460.3 | 24.96 | 463.1 | 24.89 | 8923.0 | 474.18 | 19.0 |
| compile 1000 macro uses | 201.3 | 10.79 | 201.8 | 10.83 | 1365.8 | 58.30 | 5.4 |
| 1M live pairs, 3M churned | 1171.6 | 61.45 | 1170.9 | 61.10 | 6524.6 | 248.04 | 4.1 |
| mapping, string keys | 406.8 | 20.15 | 406.7 | 20.01 | n/a | n/a | n/a |
| hashmap, string keys | 126.3 | 6.38 | 126.3 | 6.38 | 141.1 | 6.39 | 1.0 |
| hashmap, symbol keys | 125.2 | 6.31 | 125.4 | 6.27 | 140.1 | 6.46 | 1.0 |
| set, string keys | 120.4 | 6.20 | 120.5 | 6.27 | 125.3 | 5.94 | 0.9 |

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
