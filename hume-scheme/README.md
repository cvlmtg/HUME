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
- **Mc**: millions of cycles per run, counted as Mi is. Two engines that retire the same
  instructions can take different times, and this column shows it.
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

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.5 | 0.1 | 0.02 | 0.7 | 0.1 | 0.03 | 960.2 | 230.8 | 53.95 | 1610.6 |
| fib 27 | 296.4 | 48.3 | 11.36 | 296.2 | 47.2 | 11.38 | 555.7 | 103.6 | 24.09 | 2.1 |
| tak 18 12 6 x10 | 288.9 | 43.1 | 10.41 | 289.1 | 42.1 | 10.02 | 651.4 | 130.2 | 30.34 | 3.0 |
| sum-loop 5M | 630.1 | 137.1 | 30.67 | 630.1 | 137.8 | 30.77 | 6701.9 | 1014.9 | 241.65 | 7.9 |
| queens 8 x5 | 101.4 | 23.3 | 5.43 | 101.5 | 23.5 | 5.38 | 526.5 | 98.1 | 23.03 | 4.3 |
| list map/reverse 300k | 559.8 | 103.1 | 26.29 | 559.6 | 101.1 | 25.81 | 1654.1 | 305.1 | 71.75 | 2.8 |
| closures 1M | 1463.6 | 263.7 | 61.04 | 1463.6 | 269.3 | 62.37 | 2508.1 | 437.9 | 103.02 | 1.7 |
| strings 100k | 145.6 | 23.5 | 4.83 | 145.9 | 23.6 | 4.89 | 283.7 | 48.3 | 11.23 | 2.3 |
| vectors 100k x20 | 962.0 | 121.9 | 29.52 | 962.1 | 122.4 | 29.51 | 7047.9 | 1108.9 | 263.27 | 8.9 |
| quicksort 100k | 1355.2 | 299.5 | 68.22 | 1355.4 | 299.6 | 68.14 | 9374.1 | 1787.8 | 422.66 | 6.2 |
| deep recursion 10k x100 | 469.2 | 66.8 | 16.18 | 469.3 | 67.3 | 16.13 | 973.6 | 144.6 | 34.86 | 2.2 |
| set! loop 2M | 294.1 | 55.6 | 13.05 | 294.1 | 55.7 | 12.83 | 5040.5 | 778.8 | 182.66 | 14.2 |
| conditionals 200k | 378.5 | 98.6 | 22.42 | 378.6 | 98.6 | 22.34 | 1566.4 | 302.4 | 70.99 | 3.2 |
| variadic + 1M | 351.1 | 48.6 | 11.78 | 351.2 | 49.2 | 11.75 | 1502.7 | 235.0 | 56.25 | 4.8 |
| keyword calls 100k x3 | 817.9 | 149.6 | 34.98 | 818.1 | 153.3 | 35.72 | 3617.5 | 645.6 | 152.22 | 4.3 |
| cadr 1M | 314.9 | 43.0 | 10.23 | 315.0 | 46.6 | 11.22 | 2616.8 | 521.6 | 123.72 | 11.0 |
| assoc 100 x200k | 811.5 | 135.5 | 30.90 | 811.7 | 147.9 | 31.81 | 11014.1 | 2173.3 | 515.36 | 16.2 |
| vector-for-each 100k x20 | 1476.6 | 224.0 | 53.58 | 1476.8 | 226.2 | 54.15 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1133.7 | 192.6 | 45.70 | 1132.3 | 197.1 | 46.41 | 19739.2 | 4214.3 | 1005.16 | 21.7 |
| apply 500k | 501.0 | 69.1 | 16.93 | 501.2 | 65.6 | 15.95 | 1772.3 | 301.1 | 71.74 | 4.5 |
| dynamic-wind 200k | 594.5 | 97.3 | 23.31 | 594.6 | 99.9 | 23.85 | 2186.8 | 422.1 | 100.49 | 4.2 |
| parameterize 200k | 478.5 | 76.5 | 18.72 | 478.5 | 74.7 | 18.16 | 4140.5 | 793.1 | 190.35 | 10.5 |
| guard 200k | 803.3 | 138.4 | 33.28 | 803.3 | 139.2 | 33.27 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.0 | 39.1 | 9.65 | n/a | n/a | n/a | 1443.2 | 220.3 | 52.50 | n/a |
| native, 1 arg 1M | 389.1 | 53.5 | 13.05 | n/a | n/a | n/a | 1522.3 | 234.7 | 56.49 | n/a |
| native, 3 args 1M | 451.1 | 60.7 | 14.54 | n/a | n/a | n/a | 1669.4 | 260.0 | 62.30 | n/a |
| apply append 2000 lists x300 | 155.1 | 40.5 | 9.22 | 154.8 | 40.8 | 9.49 | 66857.9 | 10128.1 | 2441.45 | 257.3 |
| merge sort 20k ordered + reversed | 731.5 | 142.5 | 33.84 | 730.7 | 142.5 | 33.67 | 3680.1 | 704.2 | 169.19 | 5.0 |
| split lines 5k x5 | 323.9 | 102.9 | 23.66 | 325.6 | 104.5 | 23.83 | 113232.0 | 18853.5 | 4507.67 | 189.2 |
| words 5k lines x2 | 673.6 | 155.7 | 37.27 | 673.6 | 157.2 | 37.23 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.9 | 70.0 | 16.77 | 341.0 | 70.4 | 16.49 | 411.8 | 71.7 | 17.27 | 1.0 |
| string port table 3000 rows x10 | 346.4 | 56.2 | 13.79 | 346.5 | 59.1 | 14.25 | 1532.4 | 286.5 | 69.57 | 4.9 |
| records 500k | 905.9 | 125.2 | 30.77 | 906.0 | 126.1 | 31.01 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 547.1 | 85.5 | 20.99 | 547.2 | 84.8 | 20.72 | 4106.7 | 840.1 | 203.91 | 9.8 |
| hex numbers 200k | 877.4 | 129.7 | 31.43 | 877.4 | 128.9 | 31.30 | 1672.9 | 275.6 | 66.08 | 2.1 |
| hook fan-out 5 x100k | 598.7 | 107.3 | 26.08 | 598.7 | 108.0 | 26.08 | 2902.3 | 582.6 | 139.64 | 5.4 |
| error objects 200k | 888.9 | 159.7 | 38.98 | 889.1 | 164.1 | 39.60 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.6 | 56.6 | 13.81 | 256.8 | 56.5 | 13.70 | 212.4 | 43.1 | 10.23 | 0.7 |
| read 2000 data rows x10 | 272.9 | 48.9 | 11.74 | 274.9 | 49.7 | 11.87 | 1348.5 | 294.2 | 70.73 | 6.0 |
| write 2000 data rows x10 | 189.2 | 34.9 | 8.43 | 189.2 | 34.9 | 8.33 | 514.5 | 95.9 | 23.04 | 2.8 |
| call from Rust 100k | 37.0 | 5.1 | 1.36 | 37.0 | 5.5 | 1.34 | 145.4 | 23.8 | 5.66 | 4.2 |
| compile 2000 definitions | 439.6 | 99.4 | 23.73 | 441.2 | 99.6 | 23.78 | 8928.3 | 2139.8 | 500.33 | 21.0 |
| compile 1000 macro uses | 191.8 | 42.7 | 10.32 | 191.9 | 43.4 | 10.36 | 1365.6 | 251.4 | 59.78 | 5.8 |
| 1M live pairs, 3M churned | 1090.4 | 199.7 | 48.32 | 1089.8 | 195.7 | 47.17 | 6521.6 | 992.0 | 243.12 | 5.2 |
| mapping, string keys | 278.3 | 58.3 | 14.11 | 278.3 | 58.2 | 14.08 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 115.0 | 25.3 | 6.01 | 115.0 | 25.5 | 6.13 | 140.8 | 35.3 | 6.63 | 1.1 |
| hashmap, symbol keys | 113.4 | 25.0 | 6.00 | 113.5 | 24.9 | 5.91 | 140.9 | 35.6 | 6.65 | 1.1 |
| set, string keys | 111.4 | 24.5 | 5.89 | 111.5 | 26.3 | 6.27 | 124.2 | 29.7 | 6.17 | 1.0 |
| write mapping, hashmap of 2000 data rows x10 | 501.7 | 98.4 | 23.79 | 501.2 | 98.5 | 23.73 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 828.0 | 134.1 | 33.54 | 827.9 | 134.5 | 32.96 | n/a | n/a | n/a | n/a |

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
