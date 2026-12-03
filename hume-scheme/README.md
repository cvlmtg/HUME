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
| startup | 0.5 | 0.1 | 0.03 | 0.7 | 0.1 | 0.04 | 958.1 | 233.0 | 57.78 | 1625.8 |
| fib 27 | 296.3 | 48.5 | 12.03 | 296.3 | 48.4 | 12.11 | 554.1 | 103.2 | 25.34 | 2.1 |
| tak 18 12 6 x10 | 289.0 | 43.6 | 10.87 | 289.1 | 42.2 | 10.49 | 650.3 | 131.1 | 32.51 | 3.1 |
| sum-loop 5M | 630.1 | 137.6 | 33.05 | 630.2 | 137.9 | 33.50 | 6704.6 | 1017.8 | 251.58 | 7.5 |
| queens 8 x5 | 101.5 | 23.5 | 5.72 | 101.6 | 24.3 | 5.69 | 524.6 | 98.0 | 24.08 | 4.2 |
| list map/reverse 300k | 559.6 | 106.4 | 27.67 | 559.4 | 103.4 | 27.49 | 1656.1 | 303.8 | 74.69 | 2.7 |
| closures 1M | 1463.5 | 260.3 | 64.26 | 1463.9 | 262.3 | 64.72 | 2509.5 | 441.1 | 108.63 | 1.7 |
| strings 100k | 145.7 | 23.0 | 4.99 | 146.1 | 23.5 | 5.11 | 283.7 | 48.1 | 11.76 | 2.3 |
| vectors 100k x20 | 962.0 | 126.0 | 30.93 | 962.2 | 123.1 | 30.51 | 7046.7 | 1111.3 | 274.55 | 9.0 |
| quicksort 100k | 1355.6 | 300.3 | 72.49 | 1354.9 | 299.2 | 71.94 | 9375.1 | 1784.6 | 440.68 | 6.1 |
| deep recursion 10k x100 | 469.3 | 77.2 | 19.28 | 469.3 | 67.2 | 16.64 | 973.5 | 145.7 | 36.13 | 2.2 |
| set! loop 2M | 294.1 | 55.9 | 13.75 | 294.2 | 55.7 | 13.60 | 5040.0 | 790.1 | 191.50 | 14.1 |
| conditionals 200k | 378.7 | 97.8 | 23.97 | 378.4 | 98.1 | 23.84 | 1566.3 | 302.7 | 74.69 | 3.1 |
| variadic + 1M | 351.1 | 48.6 | 12.10 | 351.2 | 48.5 | 12.11 | 1503.0 | 236.2 | 57.95 | 4.8 |
| keyword calls 100k x3 | 817.7 | 149.5 | 36.64 | 817.8 | 163.6 | 40.02 | 3617.4 | 649.1 | 160.00 | 4.0 |
| cadr 1M | 315.1 | 43.3 | 10.85 | 315.1 | 42.8 | 10.50 | 2617.3 | 525.8 | 130.05 | 12.4 |
| assoc 100 x200k | 811.7 | 137.3 | 32.82 | 812.1 | 147.5 | 36.64 | 11012.0 | 2171.6 | 536.01 | 14.6 |
| vector-for-each 100k x20 | 1476.3 | 225.3 | 56.10 | 1476.4 | 226.7 | 55.99 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1131.5 | 189.7 | 47.06 | 1130.3 | 193.0 | 47.55 | 19736.0 | 4319.3 | 1064.19 | 22.4 |
| apply 500k | 501.1 | 68.3 | 17.03 | 501.2 | 68.7 | 17.08 | 1771.1 | 305.1 | 74.95 | 4.4 |
| dynamic-wind 200k | 594.7 | 96.7 | 23.88 | 594.8 | 97.1 | 24.10 | 2226.8 | 427.8 | 104.19 | 4.3 |
| parameterize 200k | 478.2 | 73.9 | 18.43 | 478.2 | 73.1 | 18.27 | 4140.5 | 799.3 | 197.72 | 10.8 |
| guard 200k | 803.2 | 136.8 | 33.79 | 803.3 | 136.7 | 33.80 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.1 | 39.7 | 9.94 | n/a | n/a | n/a | 1442.1 | 223.4 | 55.29 | n/a |
| native, 1 arg 1M | 389.1 | 53.5 | 13.26 | n/a | n/a | n/a | 1520.9 | 232.4 | 57.63 | n/a |
| native, 3 args 1M | 451.1 | 60.3 | 14.85 | n/a | n/a | n/a | 1669.2 | 259.5 | 63.88 | n/a |
| apply append 2000 lists x300 | 154.7 | 40.2 | 9.82 | 154.8 | 40.9 | 9.86 | 67059.4 | 10080.2 | 2492.46 | 252.8 |
| merge sort 20k ordered + reversed | 731.5 | 144.1 | 35.43 | 730.8 | 142.9 | 35.04 | 3680.4 | 705.9 | 173.28 | 4.9 |
| split lines 5k x5 | 324.3 | 103.7 | 24.60 | 325.6 | 103.8 | 24.97 | 113251.7 | 18892.4 | 4658.88 | 186.6 |
| words 5k lines x2 | 674.1 | 152.3 | 37.48 | 674.3 | 153.2 | 37.50 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.5 | 71.1 | 17.51 | 340.9 | 69.7 | 17.15 | 414.2 | 74.6 | 18.12 | 1.1 |
| string port table 3000 rows x10 | 346.6 | 57.4 | 14.15 | 346.7 | 58.7 | 14.40 | 1534.1 | 288.0 | 71.03 | 4.9 |
| records 500k | 907.1 | 128.1 | 31.77 | 907.0 | 127.0 | 31.42 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 547.1 | 84.6 | 21.08 | 547.3 | 85.6 | 21.26 | 4106.3 | 834.5 | 206.47 | 9.7 |
| hex numbers 200k | 877.0 | 128.0 | 32.04 | 877.2 | 128.4 | 31.47 | 1673.5 | 276.3 | 67.69 | 2.2 |
| hook fan-out 5 x100k | 599.1 | 108.7 | 26.91 | 598.9 | 107.5 | 26.64 | 2902.7 | 585.7 | 143.90 | 5.4 |
| error objects 200k | 889.0 | 160.5 | 39.78 | 889.1 | 157.3 | 38.94 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 256.7 | 57.4 | 14.15 | 256.7 | 57.4 | 14.29 | 214.4 | 43.0 | 10.58 | 0.7 |
| read 2000 data rows x10 | 213.1 | 39.7 | 9.80 | 213.3 | 40.7 | 9.88 | 1348.1 | 294.9 | 72.22 | 7.3 |
| write 2000 data rows x10 | 192.3 | 35.3 | 8.72 | 192.3 | 35.3 | 8.67 | 514.2 | 93.4 | 23.17 | 2.7 |
| call from Rust 100k | 37.0 | 5.6 | 1.40 | 37.0 | 5.3 | 1.38 | 146.6 | 24.4 | 5.69 | 4.1 |
| compile 2000 definitions | 438.8 | 100.6 | 24.50 | 444.5 | 103.1 | 24.84 | 8948.8 | 2181.1 | 531.95 | 21.4 |
| compile 1000 macro uses | 191.0 | 44.0 | 10.60 | 191.3 | 43.1 | 10.68 | 1365.0 | 266.2 | 65.36 | 6.1 |
| 1M live pairs, 3M churned | 1088.8 | 199.1 | 48.70 | 1088.5 | 194.8 | 48.77 | 6522.6 | 990.4 | 245.08 | 5.0 |
| mapping, string keys | 278.3 | 58.6 | 14.59 | 278.3 | 58.3 | 14.41 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 114.9 | 25.5 | 6.30 | 115.0 | 26.1 | 6.28 | 140.7 | 35.4 | 6.87 | 1.1 |
| hashmap, symbol keys | 113.3 | 25.2 | 6.12 | 113.4 | 25.2 | 6.28 | 140.4 | 35.8 | 6.67 | 1.1 |
| set, string keys | 111.3 | 26.1 | 6.46 | 111.4 | 25.1 | 6.11 | 124.1 | 28.8 | 6.16 | 1.0 |
| write mapping, hashmap of 2000 data rows x10 | 364.4 | 70.3 | 17.32 | 364.0 | 68.8 | 17.02 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 828.1 | 134.3 | 32.92 | 827.9 | 135.0 | 34.11 | n/a | n/a | n/a | n/a |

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
