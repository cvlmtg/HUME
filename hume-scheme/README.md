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
below check ([plan](../docs/R7RS.md#plan)).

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

- **eval**: typed into the interactive environment (the REPL).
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
- **n/a**: the engine cannot run the workload: Steel lacks something it uses.
- The hume-scheme engines must agree on every value, or the bench fails; a Steel value
  that differs is listed under the table. The counts come from macOS's
  `/usr/bin/time -l`, so the bench runs on macOS only.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile (LTO, one codegen unit);
`src/` as committed with this table, 2026-12-07, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.6 | 0.1 | 0.03 | 0.7 | 0.1 | 0.04 | 955.7 | 232.0 | 58.58 | 1516.5 |
| fib 27 | 292.4 | 45.4 | 11.42 | 292.9 | 46.7 | 11.58 | 555.0 | 102.8 | 25.47 | 2.2 |
| tak 18 12 6 x10 | 286.1 | 43.2 | 11.04 | 286.2 | 43.2 | 10.85 | 652.1 | 131.0 | 32.47 | 3.0 |
| sum-loop 5M | 620.0 | 73.1 | 18.15 | 620.1 | 73.9 | 18.30 | 6701.0 | 1022.0 | 253.01 | 13.8 |
| queens 8 x5 | 99.6 | 23.1 | 5.80 | 99.7 | 23.6 | 5.91 | 525.7 | 96.9 | 23.93 | 4.1 |
| list map/reverse 300k | 550.4 | 101.2 | 27.33 | 550.4 | 103.7 | 28.36 | 1653.5 | 296.3 | 73.23 | 2.6 |
| closures 1M | 1280.0 | 226.6 | 55.93 | 1280.1 | 228.8 | 57.00 | 2508.2 | 448.9 | 108.09 | 1.9 |
| strings 100k | 152.4 | 22.3 | 4.59 | 152.1 | 22.4 | 4.57 | 283.8 | 46.3 | 11.17 | 2.4 |
| string-map 100k x10 | 434.1 | 56.7 | 14.04 | 434.2 | 56.9 | 14.09 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 759.2 | 137.2 | 33.82 | 759.2 | 137.2 | 33.97 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 757.1 | 112.1 | 27.80 | 757.2 | 113.4 | 28.24 | 22551.6 | 3315.4 | 821.65 | 29.1 |
| vectors 100k x20 | 943.8 | 119.0 | 29.29 | 943.9 | 117.3 | 29.09 | 7047.0 | 1112.0 | 274.98 | 9.5 |
| quicksort 100k | 1321.0 | 266.4 | 65.21 | 1320.5 | 266.1 | 65.15 | 9373.6 | 1767.9 | 436.05 | 6.7 |
| deep recursion 10k x100 | 463.2 | 67.3 | 16.79 | 463.3 | 70.1 | 17.28 | 974.2 | 142.7 | 35.31 | 2.0 |
| set! loop 2M | 288.1 | 59.5 | 14.81 | 288.1 | 59.7 | 14.82 | 5038.9 | 786.1 | 190.14 | 12.8 |
| conditionals 200k | 362.6 | 95.0 | 23.48 | 362.7 | 94.1 | 23.25 | 1565.9 | 300.4 | 73.94 | 3.2 |
| variadic + 1M | 345.1 | 37.9 | 9.47 | 345.1 | 39.2 | 9.72 | 1502.7 | 233.1 | 57.18 | 5.9 |
| keyword calls 100k x3 | 802.4 | 152.5 | 37.83 | 802.6 | 153.2 | 37.95 | 3617.1 | 642.9 | 159.20 | 4.2 |
| cadr 1M | 312.1 | 41.6 | 10.42 | 312.2 | 41.3 | 10.37 | 2617.9 | 519.8 | 128.56 | 12.4 |
| assoc 100 x200k | 999.7 | 134.4 | 33.16 | 999.8 | 128.4 | 31.03 | 11009.0 | 2134.0 | 527.92 | 17.0 |
| vector-for-each 100k x20 | 1488.0 | 245.1 | 60.31 | 1488.1 | 239.6 | 59.24 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1039.1 | 184.3 | 45.89 | 1038.5 | 184.6 | 45.96 | 19731.3 | 4172.1 | 1030.10 | 22.4 |
| fold 100k x10 | 795.7 | 142.3 | 35.36 | 795.6 | 144.3 | 35.52 | 1581.6 | 326.2 | 80.66 | 2.3 |
| scheme fold 100k x10 | 790.8 | 117.2 | 29.05 | 790.7 | 117.0 | 28.92 | 1980.0 | 336.1 | 84.42 | 2.9 |
| apply 500k | 560.0 | 68.7 | 17.11 | 560.1 | 67.1 | 16.59 | 1771.1 | 297.9 | 73.37 | 4.4 |
| dynamic-wind 200k | 611.0 | 105.4 | 26.11 | 611.1 | 107.3 | 26.44 | 2186.3 | 421.5 | 102.09 | 3.9 |
| parameterize 200k | 457.2 | 70.7 | 17.51 | 457.3 | 70.5 | 17.27 | 4141.4 | 800.2 | 196.38 | 11.4 |
| guard 200k | 768.4 | 131.1 | 32.63 | 768.5 | 131.5 | 32.56 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.0 | 37.7 | 9.41 | 329.1 | 38.0 | 9.42 | 1442.4 | 215.3 | 53.13 | 5.6 |
| native, 1 arg 1M | 385.0 | 45.3 | 11.26 | 385.1 | 44.9 | 11.06 | 1521.6 | 231.0 | 57.12 | 5.2 |
| native, 3 args 1M | 447.0 | 53.9 | 13.40 | 447.1 | 54.9 | 13.57 | 1668.4 | 259.7 | 64.16 | 4.7 |
| native keyword calls 100k x3 | 414.6 | 60.0 | 14.97 | 414.6 | 61.9 | 15.13 | n/a | n/a | n/a | n/a |
| apply append 2000 lists x300 | 164.7 | 29.1 | 7.18 | 164.8 | 29.7 | 7.28 | 66658.4 | 10063.7 | 2487.98 | 342.0 |
| merge sort 20k ordered + reversed | 719.7 | 135.6 | 34.06 | 724.4 | 135.8 | 33.55 | 3679.7 | 701.7 | 173.08 | 5.2 |
| list-sort 20k ordered + reversed | 57.5 | 11.2 | 2.56 | 57.6 | 11.6 | 2.57 | 1221914.8 | 205483.6 | 50829.22 | 19775.3 |
| vector-find-median 100k random x5 | 1589.1 | 236.3 | 58.53 | 1589.3 | 236.3 | 58.58 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.2 | 85.2 | 20.74 | 316.6 | 84.9 | 20.60 | 113229.5 | 18824.6 | 4640.34 | 225.2 |
| string-split lines 5k x5 | 23.1 | 4.0 | 1.14 | 23.0 | 4.5 | 1.11 | 26.2 | 4.7 | 0.94 | 0.8 |
| words 5k lines x2 | 648.8 | 137.8 | 34.07 | 648.6 | 138.3 | 33.99 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 344.2 | 60.7 | 14.97 | 344.4 | 61.0 | 14.93 | 409.8 | 71.5 | 17.51 | 1.2 |
| string port table 3000 rows x10 | 308.0 | 55.3 | 13.69 | 307.7 | 55.7 | 13.68 | 1534.1 | 287.4 | 70.68 | 5.2 |
| records 500k | 791.8 | 111.6 | 27.50 | 791.9 | 109.6 | 26.82 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 639.9 | 81.2 | 20.10 | 640.0 | 81.0 | 20.04 | 4106.9 | 849.0 | 209.90 | 10.5 |
| hex numbers 200k | 741.3 | 113.4 | 27.99 | 741.9 | 115.7 | 28.90 | 1671.9 | 270.4 | 67.02 | 2.3 |
| hook fan-out 5 x100k | 617.1 | 103.3 | 25.67 | 617.2 | 104.7 | 26.27 | 2902.1 | 583.5 | 143.29 | 5.5 |
| error objects 200k | 855.8 | 158.0 | 38.91 | 856.7 | 160.0 | 39.62 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.5 | 35.9 | 8.96 | 173.5 | 36.1 | 8.95 | 213.0 | 42.3 | 10.28 | 1.1 |
| read 2000 data rows x10 | 198.5 | 37.6 | 9.27 | 199.9 | 37.9 | 9.28 | 1347.8 | 300.8 | 73.75 | 7.9 |
| write 2000 data rows x10 | 210.0 | 42.8 | 10.65 | 210.0 | 42.3 | 10.42 | 513.4 | 95.4 | 23.58 | 2.3 |
| call from Rust 100k | 39.9 | 5.7 | 1.49 | 39.9 | 6.0 | 1.47 | 145.7 | 23.5 | 5.72 | 3.9 |
| compile 2000 definitions | 434.4 | 100.4 | 24.47 | 435.0 | 110.2 | 26.85 | 8922.2 | 2082.3 | 510.45 | 19.0 |
| compile 1000 macro uses | 188.1 | 43.8 | 10.78 | 189.1 | 43.6 | 10.75 | 1366.0 | 262.5 | 64.53 | 6.0 |
| 1M live pairs, 3M churned | 1079.6 | 190.2 | 46.70 | 1079.4 | 196.0 | 47.98 | 6520.2 | 1029.7 | 251.97 | 5.3 |
| mapping, string keys | 280.0 | 57.6 | 14.18 | 280.0 | 58.2 | 14.38 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 102.2 | 23.2 | 5.69 | 102.3 | 23.6 | 5.72 | 140.0 | 34.8 | 6.66 | 1.2 |
| hashmap, symbol keys | 100.5 | 22.7 | 5.54 | 100.6 | 23.0 | 5.56 | 140.6 | 36.1 | 6.73 | 1.2 |
| set, string keys | 98.0 | 22.6 | 5.54 | 98.2 | 22.9 | 5.54 | 124.3 | 28.6 | 6.12 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 389.0 | 84.9 | 20.91 | 388.6 | 84.8 | 20.89 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 823.2 | 134.7 | 33.45 | 823.4 | 137.3 | 34.35 | n/a | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

Steel's `sort` runs a quicksort when its ordering is a closure, which takes quadratic time
on ordered input: that is the list-sort row's steel column.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run.
On nested data, hume-scheme's `equal?` keeps track of some of the containers it has
compared after its first 256 steps, so that it ends on circular data as R7RS requires,
and it still needs about 0.8 times Steel's instructions. The workloads Steel cannot run use `vector-for-each`, `string-map`,
`string-fold`, `char-alphabetic?`, `guard`, `define-record-type` or SRFI 146's mappings,
which stock Steel lacks.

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
