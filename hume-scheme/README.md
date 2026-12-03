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
below check ([later steps](../docs/R7RS.md#later-steps)).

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

- **eval**: typed into the interactive environment (the REPL), with the embedder's
  native procedures defined.
- **program**: as a library an R7RS program imports.
- **Steel**: stock Steel 0.8.3, which runs HUME's scripting today.

Reading the table:

- **Mi**: millions of instructions retired per run. Compare these: they repeat from run
  to run and barely move with machine load.
- **ms**: the median run's wall time, which moves with load and battery. The last
  column, Steel's time over the program engine's, stays comparable.
- Each engine runs each workload five times (`RUNS` changes it) in a process of its own,
  less the cost of a process that only sets up. The startup row is one start, measured
  against a process with half as many starts.
- **n/a**: the engine cannot run the workload. Steel lacks something it uses, or the
  program engine lacks the embedder's natives.
- The hume-scheme engines must agree on every value, or the bench fails; a Steel value
  that differs is listed under the table. The counts come from macOS's
  `/usr/bin/time -l`, so the bench runs on macOS only.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-03, on mains power.

| workload | eval Mi | eval ms | program Mi | program ms | steel Mi | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.05 | 0.7 | 0.05 | 956.5 | 56.47 | 1233.2 |
| fib 27 | 311.3 | 13.52 | 311.6 | 13.13 | 555.5 | 25.22 | 1.9 |
| tak 18 12 6 x10 | 302.3 | 11.65 | 302.4 | 11.61 | 652.0 | 31.62 | 2.7 |
| sum-loop 5M | 935.1 | 56.06 | 935.2 | 56.38 | 6701.6 | 252.48 | 4.5 |
| queens 8 x5 | 111.1 | 7.44 | 111.1 | 7.35 | 526.2 | 23.75 | 3.2 |
| list map/reverse 300k | 612.7 | 30.19 | 612.6 | 30.65 | 1654.1 | 74.38 | 2.4 |
| closures 1M | 1521.3 | 65.13 | 1522.4 | 65.68 | 2509.0 | 107.66 | 1.6 |
| strings 100k | 150.9 | 5.47 | 151.2 | 5.48 | 284.6 | 11.44 | 2.1 |
| vectors 100k x20 | 1264.0 | 51.78 | 1264.1 | 52.14 | 7047.7 | 272.60 | 5.2 |
| quicksort 100k | 1585.6 | 83.83 | 1585.3 | 84.00 | 9374.9 | 433.68 | 5.2 |
| deep recursion 10k x100 | 537.2 | 22.40 | 537.4 | 21.36 | 973.4 | 35.35 | 1.7 |
| set! loop 2M | 554.1 | 32.29 | 554.1 | 31.36 | 5039.7 | 195.25 | 6.2 |
| variadic + 1M | 379.0 | 13.09 | 379.2 | 13.43 | 1503.0 | 56.13 | 4.2 |
| keyword calls 100k x3 | 827.6 | 36.32 | 827.7 | 36.62 | 3616.9 | 158.57 | 4.3 |
| cadr 1M | 374.1 | 14.16 | 374.1 | 15.47 | 2617.2 | 131.52 | 8.5 |
| assoc 100 x200k | 828.4 | 33.32 | 828.5 | 37.06 | 11009.8 | 516.85 | 13.9 |
| vector-for-each 100k x20 | 1490.2 | 58.01 | 1490.3 | 57.93 | n/a | n/a | n/a |
| map two lists 100k x10 | 1149.7 | 51.76 | 1148.4 | 50.34 | 19731.8 | 1028.38 | 20.4 |
| apply 500k | 528.0 | 18.35 | 528.1 | 18.63 | 1772.0 | 74.08 | 4.0 |
| dynamic-wind 200k | 603.7 | 26.15 | 603.3 | 24.99 | 2186.6 | 104.86 | 4.2 |
| parameterize 200k | 488.0 | 19.69 | 487.9 | 19.51 | 4140.7 | 195.65 | 10.0 |
| guard 200k | 826.0 | 36.59 | 826.3 | 39.60 | n/a | n/a | n/a |
| native, 0 args 1M | 368.1 | 13.00 | n/a | n/a | 1442.0 | 53.42 | n/a |
| native, 1 arg 1M | 428.0 | 16.93 | n/a | n/a | 1522.1 | 57.55 | n/a |
| native, 3 args 1M | 490.1 | 17.80 | n/a | n/a | 1669.2 | 62.22 | n/a |
| apply append 2000 lists x300 | 157.2 | 9.88 | 157.3 | 9.77 | 67090.1 | 2503.71 | 256.2 |
| merge sort 20k ordered + reversed | 827.2 | 41.45 | 826.5 | 41.09 | 3680.7 | 172.98 | 4.2 |
| split lines 5k x5 | 361.6 | 29.89 | 363.3 | 29.89 | 113228.4 | 4596.77 | 153.8 |
| words 5k lines x2 | 698.3 | 37.91 | 698.1 | 37.64 | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 385.9 | 18.22 | 386.0 | 18.34 | 412.4 | 17.52 | 1.0 |
| string port table 3000 rows x10 | 351.3 | 13.37 | 351.6 | 14.70 | 1533.4 | 73.60 | 5.0 |
| records 500k | 933.1 | 32.27 | 933.2 | 32.16 | n/a | n/a | n/a |
| assoc string keys 148 x50k | 549.9 | 21.77 | 550.0 | 21.81 | 4106.1 | 210.40 | 9.6 |
| hex numbers 200k | 889.6 | 33.52 | 889.5 | 33.46 | 1672.9 | 67.97 | 2.0 |
| hook fan-out 5 x100k | 646.3 | 29.52 | 646.4 | 29.50 | 2902.3 | 142.03 | 4.8 |
| error objects 200k | 908.6 | 40.54 | 909.7 | 41.70 | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.7 | 13.69 | 256.8 | 14.10 | 212.6 | 10.39 | 0.7 |
| read 2000 data rows x10 | 277.9 | 11.99 | 279.7 | 12.00 | 1346.6 | 72.72 | 6.1 |
| write 2000 data rows x10 | 189.1 | 8.57 | 189.1 | 8.67 | 513.3 | 23.52 | 2.7 |
| call from Rust 100k | 38.3 | 1.34 | 38.3 | 1.32 | 145.9 | 5.74 | 4.4 |
| compile 2000 definitions | 460.8 | 25.69 | 463.5 | 25.85 | 8923.5 | 499.06 | 19.3 |
| compile 1000 macro uses | 200.7 | 11.16 | 201.1 | 11.09 | 1365.7 | 61.02 | 5.5 |
| 1M live pairs, 3M churned | 1204.0 | 69.30 | 1203.3 | 69.53 | 6520.5 | 255.92 | 3.7 |
| mapping, string keys | 394.1 | 19.57 | 394.1 | 19.72 | n/a | n/a | n/a |
| hashmap, string keys | 120.7 | 6.48 | 120.8 | 6.45 | 140.4 | 6.71 | 1.0 |
| hashmap, symbol keys | 120.4 | 6.41 | 120.4 | 6.35 | 140.5 | 6.77 | 1.1 |
| set, string keys | 117.0 | 6.50 | 117.1 | 6.53 | 124.6 | 6.06 | 0.9 |
| write mapping, hashmap of 2000 data rows x10 | 501.7 | 23.53 | 501.2 | 23.97 | n/a | n/a | n/a |
| 20k live collections, 3M churned | 880.8 | 47.46 | 880.7 | 47.90 | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run,
except `equal?` on nested data, where Steel needs about 0.8 times as many. Past its
first 256 steps, hume-scheme's `equal?` keeps track of the containers it has compared,
so that it ends on circular data as R7RS requires. That bookkeeping is about two thirds
of the difference. The workloads Steel cannot run use `vector-for-each`, `char-alphabetic?`, `guard`,
`define-record-type` or SRFI 146's mappings, which stock Steel lacks.

Steel also keeps garbage longer: it collects only when 95% of its heap slots are taken,
however much memory they hold, so a dead object lingers for about 26,000 allocations. A
procedure that builds a 15 KiB vector per call holds 434 MiB by then. hume-scheme's
memory follows what is live: after 40 hashmap runs, Steel's process peaks at 422 MiB
and hume-scheme's at 22 MiB. Steel frees the runs' garbage when its engine is dropped,
about 1.8 ms per hashmap run, which its Mi column counts and its ms column does not.

## Checking for regressions

Run the bench on the table's machine and toolchain and compare the Mi columns. About 2%
is noise, and a change elsewhere in the crate can move a workload by up to 10% through
code layout alone, so re-run before trusting a small difference. When a change moves
the numbers on purpose, replace the table and its heading line.
