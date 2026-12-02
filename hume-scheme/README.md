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
and the median run's wall time. Instructions retired are the number to compare: they
are the same from run to run for one binary and barely move with machine load. Wall
times move together with the machine's state, such as running on battery, so the last
column divides Steel's time by the program engine's, which stays comparable across
runs. The startup row gives the instructions of one start, net of a process that
starts half as many times (200 for hume-scheme, 5 for Steel), and the median start:
one start is too small to measure against the cost of a process. The counts come from
macOS's `/usr/bin/time -l`, so the table runs on macOS only. `RUNS` sets the runs per
process. `n/a` marks a workload an engine cannot run: Steel lacks
some of the procedures or syntax it uses, and the program engine has no embedder natives. The
two hume-scheme engines must return the same value, or the bench fails. A Steel value
that differs is listed under the table.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-03, on mains power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.05 | 0.7 | 0.04 | 957.9 | 55.42 | 1236.2 |
| fib 27 | 311.3 | 13.43 | 311.6 | 12.54 | 555.7 | 24.73 | 2.0 |
| tak 18 12 6 x10 | 302.4 | 11.42 | 302.5 | 11.23 | 652.8 | 31.25 | 2.8 |
| sum-loop 5M | 935.2 | 52.68 | 935.3 | 53.06 | 6701.5 | 246.56 | 4.6 |
| queens 8 x5 | 111.0 | 7.17 | 111.1 | 7.34 | 526.0 | 23.23 | 3.2 |
| list map/reverse 300k | 489.6 | 19.03 | 489.7 | 19.90 | 1655.1 | 72.77 | 3.7 |
| closures 1M | 1524.5 | 63.97 | 1524.8 | 64.15 | 2508.9 | 106.71 | 1.7 |
| strings 100k | 135.8 | 4.74 | 135.6 | 5.00 | 284.9 | 11.10 | 2.2 |
| vectors 100k x20 | 1264.1 | 51.61 | 1264.2 | 51.05 | 7049.1 | 270.64 | 5.3 |
| quicksort 100k | 1460.8 | 74.65 | 1452.4 | 74.28 | 9375.0 | 425.13 | 5.7 |
| deep recursion 10k x100 | 537.2 | 21.16 | 537.3 | 21.20 | 973.7 | 35.85 | 1.7 |
| set! loop 2M | 554.1 | 30.85 | 554.5 | 30.21 | 5040.8 | 193.52 | 6.4 |
| variadic + 1M | 379.1 | 13.00 | 379.1 | 12.82 | 1502.6 | 54.90 | 4.3 |
| keyword calls 100k x3 | 827.6 | 35.40 | 828.1 | 36.57 | 3617.0 | 155.03 | 4.2 |
| cadr 1M | 374.1 | 14.07 | 374.2 | 13.98 | 2618.8 | 126.09 | 9.0 |
| assoc 100 x200k | 828.4 | 38.64 | 828.5 | 32.79 | 11010.9 | 511.15 | 15.6 |
| vector-for-each 100k x20 | 1522.4 | 57.64 | 1522.5 | 58.74 | n/a | n/a | n/a |
| map two lists 100k x10 | 1059.5 | 46.91 | 1064.0 | 44.68 | 19733.4 | 1000.72 | 22.4 |
| apply 500k | 530.0 | 18.68 | 530.2 | 18.60 | 1771.6 | 71.26 | 3.8 |
| dynamic-wind 200k | 614.2 | 25.06 | 614.4 | 25.34 | 2187.4 | 101.69 | 4.0 |
| parameterize 200k | 494.0 | 19.32 | 494.1 | 19.92 | 4141.3 | 193.43 | 9.7 |
| guard 200k | 836.4 | 35.88 | 836.7 | 35.58 | n/a | n/a | n/a |
| native, 0 args 1M | 368.1 | 13.25 | n/a | n/a | 1442.2 | 52.57 | n/a |
| native, 1 arg 1M | 428.1 | 16.71 | n/a | n/a | 1522.8 | 56.21 | n/a |
| native, 3 args 1M | 490.1 | 18.16 | n/a | n/a | 1669.1 | 62.14 | n/a |
| apply append 2000 lists x300 | 155.8 | 9.26 | 155.9 | 9.59 | 67226.6 | 2523.41 | 263.1 |
| merge sort 20k ordered + reversed | 807.7 | 40.50 | 803.0 | 40.00 | 3678.4 | 169.92 | 4.2 |
| split lines 5k x5 | 362.1 | 28.55 | 362.2 | 28.87 | 113239.2 | 4551.37 | 157.7 |
| words 5k lines x2 | 695.4 | 38.20 | 694.0 | 38.17 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 388.2 | 18.30 | 388.3 | 17.96 | 412.4 | 17.66 | 1.0 |
| string port table 3000 rows x10 | 352.5 | 13.44 | 352.5 | 13.49 | 1534.4 | 70.89 | 5.3 |
| records 500k | 934.1 | 32.14 | 934.5 | 32.09 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 550.0 | 21.23 | 550.1 | 22.20 | 4108.3 | 199.32 | 9.0 |
| hex numbers 200k | 892.3 | 33.97 | 892.7 | 33.49 | 1672.7 | 66.92 | 2.0 |
| hook fan-out 5 x100k | 648.4 | 30.02 | 648.5 | 29.80 | 2902.1 | 142.36 | 4.8 |
| error objects 200k | 920.4 | 40.36 | 921.0 | 40.69 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.7 | 14.10 | 256.8 | 13.89 | 212.1 | 10.30 | 0.7 |
| read 2000 data rows x10 | 278.6 | 12.04 | 278.7 | 12.11 | 1348.6 | 72.14 | 6.0 |
| write 2000 data rows x10 | 189.5 | 8.72 | 189.4 | 8.55 | 514.1 | 22.74 | 2.7 |
| call from Rust 100k | 38.9 | 1.33 | 38.9 | 1.31 | 145.6 | 5.74 | 4.4 |
| compile 2000 definitions | 462.0 | 27.38 | 462.6 | 26.33 | 8941.0 | 506.63 | 19.2 |
| compile 1000 macro uses | 201.3 | 11.10 | 202.8 | 11.64 | 1365.0 | 64.28 | 5.5 |
| 1M live pairs, 3M churned | 1167.4 | 65.92 | 1168.0 | 65.74 | 6520.7 | 243.87 | 3.7 |
| mapping, string keys | 391.5 | 19.60 | 391.5 | 19.61 | n/a | n/a | n/a |
| hashmap, string keys | 125.0 | 6.63 | 125.3 | 6.70 | 140.2 | 6.61 | 1.0 |
| hashmap, symbol keys | 124.6 | 6.50 | 124.7 | 6.52 | 139.9 | 6.58 | 1.0 |
| set, string keys | 121.3 | 6.68 | 121.5 | 6.59 | 124.7 | 6.11 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 498.9 | 24.08 | 498.9 | 24.10 | n/a | n/a | n/a |
| 20k live collections, 3M churned | 893.6 | 48.88 | 893.9 | 49.28 | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`.

hume-scheme starts in well under a millisecond, where a Steel engine takes about 55
ms on mains power and 90 ms on battery. On every workload both engines run,
hume-scheme retires fewer instructions, with one exception: `equal?` on nested data,
where Steel retires about 0.8 times as many. The workloads Steel cannot run call
`vector-for-each`, `char-alphabetic?`, `guard`, `define-record-type` or SRFI 146's
mappings, which stock Steel does not define. The two `write`s print the same rows as
texts of different lengths.

Steel also keeps garbage longer. Its mutable objects, such as the vectors `make-vector`
returns, live in heap slots, and it collects only when 95% of its slots are taken,
however much memory the objects hold. A dead object keeps what it references until
then, about 26,000 slot allocations later. A procedure that builds a 15 KiB vector on
each call holds 434 MiB once that point is reached, and one that builds a 156 KiB
vector holds 4 GiB. hume-scheme collects when its live bytes pass a threshold, so its
memory follows what is live: after 40 runs of a hashmap workload, Steel's process peaks
at 422 MiB and hume-scheme's at 24 MiB. Steel frees what the runs leave when its engine
is dropped, about 1.8 ms per hashmap run, which its Mi column counts and its ms column
does not.

## Checking for regressions

Run the bench on the same machine and toolchain as the table, and compare the
instruction columns. About 2% is noise, and a change elsewhere in the crate can move a
workload by up to 10% through code layout alone, so re-run before reading a small
difference. When a change moves the numbers on purpose, replace the table and its
heading line.
