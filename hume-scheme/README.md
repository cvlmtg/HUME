# hume-scheme

HUME's own Scheme interpreter. It implements R7RS-small, the current Scheme standard,
with two limits: a continuation can only escape, never be re-entered, and numbers are
64-bit integers and floats. [`docs/R7RS.md`](../docs/R7RS.md) has the target, the
design and the plan.

## Why it exists

HUME's plugins and configuration run on it. HUME has an interpreter of its own, and not
one maintained elsewhere, for two reasons.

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
  user isn't typing.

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

The bench measures hume-scheme against Steel, its baseline. Each workload in
`benches/vm/workloads.rs` runs on three engines:

- **eval**: typed into the interactive environment (the REPL).
- **program**: as a library an R7RS program imports.
- **Steel**: stock Steel 0.8.3, the baseline.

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
`src/` as committed with this table, 2026-12-11, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.4 | 0.1 | 0.02 | 0.6 | 0.1 | 0.03 | 956.9 | 235.0 | 58.86 | 1878.6 |
| fib 27 | 292.5 | 45.0 | 11.53 | 292.8 | 46.3 | 11.59 | 556.7 | 103.6 | 25.49 | 2.2 |
| tak 18 12 6 x10 | 286.1 | 45.3 | 11.23 | 286.2 | 44.5 | 11.04 | 651.8 | 128.2 | 31.63 | 2.9 |
| sum-loop 5M | 620.1 | 74.6 | 18.62 | 620.1 | 74.5 | 18.58 | 6701.3 | 1009.1 | 250.79 | 13.5 |
| queens 8 x5 | 99.6 | 23.5 | 5.95 | 99.6 | 23.0 | 5.80 | 526.3 | 99.8 | 23.84 | 4.1 |
| list map/reverse 300k | 549.9 | 101.9 | 27.70 | 549.9 | 104.8 | 28.53 | 1655.2 | 305.6 | 75.51 | 2.6 |
| closures 1M | 1280.2 | 229.5 | 56.87 | 1280.4 | 224.1 | 56.00 | 2507.6 | 434.2 | 108.25 | 1.9 |
| strings 100k | 152.5 | 23.8 | 4.63 | 152.2 | 23.2 | 4.90 | 284.1 | 47.1 | 11.49 | 2.3 |
| string-map 100k x10 | 437.1 | 55.1 | 13.77 | 437.1 | 56.5 | 14.12 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 760.2 | 139.6 | 34.57 | 760.2 | 138.5 | 34.34 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 757.1 | 111.0 | 27.48 | 757.2 | 112.3 | 28.10 | 22551.2 | 3356.4 | 833.67 | 29.7 |
| vectors 100k x20 | 943.8 | 118.9 | 29.46 | 943.7 | 119.3 | 29.56 | 7049.8 | 1109.0 | 274.87 | 9.3 |
| quicksort 100k | 1318.4 | 267.4 | 65.53 | 1318.5 | 266.6 | 64.83 | 9384.4 | 1775.3 | 439.18 | 6.8 |
| deep recursion 10k x100 | 463.2 | 68.9 | 17.22 | 463.3 | 76.3 | 19.18 | 972.0 | 143.2 | 35.55 | 1.9 |
| set! loop 2M | 288.0 | 59.3 | 14.84 | 288.1 | 59.3 | 14.80 | 5039.8 | 804.1 | 195.76 | 13.2 |
| conditionals 200k | 362.0 | 94.6 | 23.50 | 362.1 | 94.6 | 23.49 | 1565.4 | 298.9 | 74.03 | 3.2 |
| variadic + 1M | 345.1 | 38.9 | 9.79 | 345.1 | 38.9 | 9.73 | 1503.0 | 228.3 | 56.69 | 5.8 |
| keyword calls 100k x3 | 802.5 | 149.5 | 37.08 | 802.5 | 148.8 | 36.86 | 3615.8 | 638.7 | 158.93 | 4.3 |
| cadr 1M | 312.0 | 42.3 | 10.64 | 312.1 | 43.0 | 10.63 | 2616.7 | 513.9 | 126.72 | 11.9 |
| assoc 100 x200k | 999.1 | 131.6 | 32.30 | 999.2 | 131.2 | 31.87 | 11009.5 | 2132.7 | 527.10 | 16.5 |
| vector-for-each 100k x20 | 1502.0 | 237.1 | 58.79 | 1502.1 | 241.5 | 59.88 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1035.3 | 180.8 | 44.78 | 1034.6 | 181.5 | 44.65 | 19733.4 | 4173.0 | 1031.76 | 23.1 |
| fold 100k x10 | 797.7 | 145.1 | 36.46 | 797.6 | 145.6 | 35.99 | 1579.2 | 289.1 | 70.50 | 2.0 |
| scheme fold 100k x10 | 790.8 | 116.3 | 28.82 | 790.6 | 116.8 | 28.92 | 1980.5 | 340.7 | 83.89 | 2.9 |
| apply 500k | 559.6 | 67.0 | 16.65 | 559.6 | 67.5 | 16.72 | 1771.8 | 318.7 | 79.48 | 4.8 |
| dynamic-wind 200k | 610.8 | 110.5 | 27.23 | 610.9 | 110.2 | 27.16 | 2187.0 | 418.8 | 103.37 | 3.8 |
| parameterize 200k | 457.2 | 69.9 | 17.33 | 457.3 | 69.2 | 16.96 | 4142.7 | 791.7 | 195.41 | 11.5 |
| guard 200k | 774.0 | 130.5 | 32.26 | 774.3 | 132.1 | 32.74 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.0 | 38.7 | 9.58 | 329.1 | 39.0 | 9.53 | 1442.2 | 216.8 | 53.36 | 5.6 |
| native, 1 arg 1M | 385.1 | 45.3 | 11.32 | 385.1 | 44.9 | 11.12 | 1521.2 | 229.9 | 56.40 | 5.1 |
| native, 3 args 1M | 447.0 | 55.0 | 13.69 | 447.1 | 55.1 | 13.63 | 1669.1 | 256.1 | 63.05 | 4.6 |
| native keyword calls 100k x3 | 420.8 | 61.5 | 15.32 | 420.9 | 60.4 | 15.04 | n/a | n/a | n/a | n/a |
| apply append 2000 lists x300 | 163.6 | 29.0 | 7.11 | 163.7 | 29.7 | 7.26 | 66983.6 | 10004.8 | 2471.22 | 340.5 |
| merge sort 20k ordered + reversed | 717.9 | 134.9 | 33.23 | 722.6 | 135.8 | 33.25 | 3681.1 | 713.0 | 174.70 | 5.3 |
| list-sort 20k ordered + reversed | 57.4 | 10.9 | 2.59 | 57.5 | 11.4 | 2.58 | 1221971.1 | 205924.6 | 50914.07 | 19721.4 |
| vector-find-median 100k random x5 | 1592.2 | 236.7 | 58.63 | 1592.4 | 235.3 | 58.32 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.1 | 86.7 | 21.17 | 316.5 | 88.1 | 21.95 | 113244.5 | 18889.5 | 4667.82 | 212.6 |
| string-split lines 5k x5 | 22.2 | 4.0 | 1.14 | 22.2 | 4.3 | 1.15 | 26.2 | 5.3 | 0.94 | 0.8 |
| string-contains 200k | 164.2 | 23.4 | 5.88 | 164.3 | 23.4 | 5.75 | n/a | n/a | n/a | n/a |
| words 5k lines x2 | 648.4 | 138.1 | 34.24 | 648.5 | 138.1 | 34.22 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 340.1 | 59.5 | 14.64 | 340.0 | 59.3 | 14.55 | 412.5 | 70.9 | 17.23 | 1.2 |
| string port table 3000 rows x10 | 305.8 | 54.9 | 13.51 | 306.0 | 55.7 | 13.79 | 1532.6 | 285.4 | 70.73 | 5.1 |
| write-char 1M | 408.5 | 61.1 | 15.31 | 408.5 | 62.2 | 15.46 | 5717.7 | 1091.4 | 267.12 | 17.3 |
| records 500k | 793.7 | 112.2 | 27.71 | 793.8 | 112.5 | 27.65 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 639.7 | 80.3 | 19.94 | 639.8 | 80.1 | 19.89 | 4106.7 | 840.4 | 207.70 | 10.4 |
| hex numbers 200k | 740.1 | 115.8 | 28.41 | 740.2 | 116.6 | 28.85 | 1671.6 | 271.8 | 66.88 | 2.3 |
| hook fan-out 5 x100k | 615.4 | 101.5 | 25.08 | 615.1 | 101.8 | 25.06 | 2902.7 | 585.2 | 143.15 | 5.7 |
| error objects 200k | 932.1 | 172.5 | 42.28 | 932.2 | 174.4 | 43.20 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.4 | 36.1 | 9.04 | 173.5 | 37.7 | 9.26 | 212.8 | 43.4 | 10.70 | 1.2 |
| read 2000 data rows x10 | 198.1 | 37.2 | 9.12 | 199.8 | 38.5 | 9.36 | 1348.2 | 292.2 | 71.61 | 7.6 |
| read-bytevector! 4M | 4.2 | 0.8 | 0.30 | 4.3 | 1.1 | 0.31 | 12.2 | 3.8 | 0.66 | 2.1 |
| write 2000 data rows x10 | 209.0 | 42.9 | 10.66 | 209.0 | 44.3 | 10.93 | 514.5 | 94.0 | 23.01 | 2.1 |
| call from Rust 100k | 39.0 | 5.7 | 1.49 | 39.0 | 5.8 | 1.45 | 145.7 | 23.4 | 5.76 | 4.0 |
| compile 2000 definitions | 442.4 | 111.0 | 27.03 | 443.7 | 98.5 | 24.00 | 8939.6 | 2119.2 | 520.42 | 21.7 |
| compile 1000 macro uses | 187.4 | 47.4 | 11.67 | 188.3 | 41.6 | 10.26 | 1364.6 | 256.3 | 64.33 | 6.3 |
| 1M live pairs, 3M churned | 1073.8 | 177.8 | 44.00 | 1073.8 | 181.9 | 45.68 | 6520.3 | 997.3 | 246.52 | 5.4 |
| mapping, string keys | 279.7 | 57.8 | 14.24 | 280.0 | 58.0 | 14.25 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 102.1 | 23.7 | 5.78 | 102.2 | 23.7 | 5.74 | 140.5 | 35.6 | 6.79 | 1.2 |
| hashmap, symbol keys | 100.4 | 22.7 | 5.58 | 100.5 | 22.8 | 5.60 | 140.9 | 35.7 | 6.76 | 1.2 |
| hashmap constructor, 5 symbol keys x100k | 680.0 | 107.2 | 26.43 | 680.4 | 106.7 | 26.23 | 977.1 | 193.6 | 46.76 | 1.8 |
| set, string keys | 97.9 | 22.5 | 5.54 | 98.0 | 22.9 | 5.54 | 124.4 | 28.5 | 6.18 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 390.2 | 81.8 | 20.32 | 390.2 | 81.2 | 20.11 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 818.0 | 141.5 | 35.45 | 817.8 | 130.7 | 32.67 | n/a | n/a | n/a | n/a |

- write 2000 data rows x10: hume-scheme returns `1670480`, Steel `1743820`: the same
  rows, written as texts of different lengths.

Steel's `sort` runs a quicksort when its ordering is a closure, which takes quadratic time
on ordered input: that is the list-sort row's steel column.

hume-scheme starts in well under a millisecond, Steel in about 55 ms on mains power and
90 ms on battery. hume-scheme retires fewer instructions on every workload both run.
On nested data, hume-scheme's `equal?` keeps track of some of the containers it has
compared after its first 256 steps, so that it ends on circular data as R7RS requires,
and it still needs about 0.8 times Steel's instructions. The workloads Steel cannot run use
`vector-for-each`, `string-map`, `string-fold`, `string-contains`, `char-alphabetic?`,
`guard`, `define-record-type` or SRFI 146's mappings, which stock Steel lacks.

Steel also keeps garbage longer: it collects only when 95% of its heap slots are taken,
however much memory they hold, so a dead object lingers for about 26,000 allocations. A
procedure that builds a 15 KiB vector per call holds 434 MiB by then. hume-scheme's
memory follows what is live: after 40 hashmap runs, Steel's process peaks at 422 MiB
and hume-scheme's at 22 MiB. Steel frees the runs' garbage when its engine is dropped,
about 1.8 ms per hashmap run, which its Mi and Mc columns count and its ms column does
not.

## Editor benchmarks against v0.23.0

The editor benches that run plugin Scheme (`colorizer`, `markdown_lists`,
`markdown_preview`, `markdown_tables` and `on_paste`, criterion) compare HEAD, which
runs scripts on hume-scheme, with the v0.23.0 tag, which ran them on Steel 0.8.3 with
HUME's patches. Unlike the stock Steel of the table above, that Steel sorts with a Scheme
ordering by merge sort, and its compiler's two slowest passes do less work. The
`markdown_lists` rows that turn the plugin off are left out. Each cell is the median of
one criterion run, in the unit that reads best.

Apple M4 Pro, macOS, rustc 1.100.1, HUME's ship profile, 2026-12-10, on mains power.

The two sides were built in separate worktrees and run one after the other. All 89
benches timed on both are more than 10% faster at HEAD. Most of them run more than
twice as fast.

The `on_paste` rows have no v0.23.0 time. v0.23.0's bench starts timing before the file's
first parse lands, and the parse never catches up with its loop, so it times an editor
with no syntax tree to update. HEAD's bench waits for the parse, as a real session
has it, so the two cannot be compared.

The `long_lines` rows size each line by the colorizer's render budget, which each side
reads from its own plugin: 7,100 characters at v0.23.0 and 12,000 at HEAD. Per character,
HEAD walks a long line about 2.2 times as fast, as on the `minified` rows.

| benchmark | v0.23.0 (patched Steel) | HEAD (hume-scheme) | v0.23.0 ÷ HEAD |
|---|--:|--:|--:|
| colorizer/render/hex/200x60 | 455 µs | 142 µs | 3.21 |
| colorizer/render/hex/80x25 | 204 µs | 64.8 µs | 3.15 |
| colorizer/render/long_lines/200x60 | 2.96 ms | 2.28 ms | 1.30 |
| colorizer/render/long_lines/80x25 | 2.95 ms | 2.28 ms | 1.29 |
| colorizer/render/minified_1000/200x60 | 441 µs | 193 µs | 2.29 |
| colorizer/render/minified_1000/80x25 | 440 µs | 193 µs | 2.28 |
| colorizer/render/minified_16000/200x60 | 6.76 ms | 3.04 ms | 2.23 |
| colorizer/render/minified_16000/80x25 | 6.72 ms | 3.07 ms | 2.19 |
| colorizer/render/minified_2000/200x60 | 855 µs | 380 µs | 2.25 |
| colorizer/render/minified_2000/80x25 | 862 µs | 378 µs | 2.28 |
| colorizer/render/minified_4000/200x60 | 1.72 ms | 762 µs | 2.25 |
| colorizer/render/minified_4000/80x25 | 1.7 ms | 763 µs | 2.22 |
| colorizer/render/minified_500/200x60 | 246 µs | 110 µs | 2.24 |
| colorizer/render/minified_500/80x25 | 244 µs | 110 µs | 2.22 |
| colorizer/render/minified_8000/200x60 | 3.36 ms | 1.52 ms | 2.22 |
| colorizer/render/minified_8000/80x25 | 3.35 ms | 1.52 ms | 2.21 |
| colorizer/render/oklch/200x60 | 1.22 ms | 512 µs | 2.38 |
| colorizer/render/oklch/80x25 | 513 µs | 212 µs | 2.43 |
| colorizer/render/prose/200x60 | 109 µs | 26.4 µs | 4.12 |
| colorizer/render/prose/80x25 | 56.8 µs | 14 µs | 4.07 |
| colorizer/render/screen_100/200x60 | 113 µs | 29 µs | 3.90 |
| colorizer/render/screen_100/80x25 | 38.9 µs | 10.5 µs | 3.71 |
| colorizer/render/screen_120/200x60 | 114 µs | 31.1 µs | 3.67 |
| colorizer/render/screen_120/80x25 | 39.6 µs | 11 µs | 3.60 |
| colorizer/render/screen_160/200x60 | 120 µs | 34.4 µs | 3.48 |
| colorizer/render/screen_160/80x25 | 33.2 µs | 9.75 µs | 3.41 |
| colorizer/render/screen_200/200x60 | 73.1 µs | 23.4 µs | 3.12 |
| colorizer/render/screen_200/80x25 | 33.5 µs | 10.3 µs | 3.26 |
| colorizer/render/screen_80/200x60 | 110 µs | 27.4 µs | 4.01 |
| colorizer/render/screen_80/80x25 | 38.6 µs | 9.97 µs | 3.87 |
| colorizer/render_then_frame/hex/200x60 | 514 µs | 201 µs | 2.55 |
| colorizer/render_then_frame/hex/80x25 | 229 µs | 89 µs | 2.57 |
| colorizer/render_then_frame/long_lines/200x60 | 3.24 ms | 2.57 ms | 1.26 |
| colorizer/render_then_frame/long_lines/80x25 | 3.16 ms | 2.58 ms | 1.22 |
| colorizer/render_then_frame/minified_1000/200x60 | 471 µs | 216 µs | 2.18 |
| colorizer/render_then_frame/minified_1000/80x25 | 470 µs | 217 µs | 2.17 |
| colorizer/render_then_frame/minified_16000/200x60 | 7.16 ms | 3.46 ms | 2.07 |
| colorizer/render_then_frame/minified_16000/80x25 | 7.18 ms | 3.44 ms | 2.08 |
| colorizer/render_then_frame/minified_2000/200x60 | 913 µs | 432 µs | 2.12 |
| colorizer/render_then_frame/minified_2000/80x25 | 915 µs | 425 µs | 2.15 |
| colorizer/render_then_frame/minified_4000/200x60 | 1.82 ms | 858 µs | 2.12 |
| colorizer/render_then_frame/minified_4000/80x25 | 1.81 ms | 850 µs | 2.13 |
| colorizer/render_then_frame/minified_500/200x60 | 284 µs | 143 µs | 1.99 |
| colorizer/render_then_frame/minified_500/80x25 | 282 µs | 143 µs | 1.97 |
| colorizer/render_then_frame/minified_8000/200x60 | 3.56 ms | 1.7 ms | 2.09 |
| colorizer/render_then_frame/minified_8000/80x25 | 3.56 ms | 1.69 ms | 2.10 |
| colorizer/render_then_frame/oklch/200x60 | 1.28 ms | 568 µs | 2.25 |
| colorizer/render_then_frame/oklch/80x25 | 546 µs | 237 µs | 2.30 |
| colorizer/render_then_frame/prose/200x60 | 182 µs | 96.6 µs | 1.89 |
| colorizer/render_then_frame/prose/80x25 | 89.4 µs | 44.5 µs | 2.01 |
| colorizer/render_then_frame/screen_100/200x60 | 216 µs | 125 µs | 1.72 |
| colorizer/render_then_frame/screen_100/80x25 | 64.9 µs | 34.6 µs | 1.87 |
| colorizer/render_then_frame/screen_120/200x60 | 230 µs | 146 µs | 1.58 |
| colorizer/render_then_frame/screen_120/80x25 | 68.5 µs | 38.6 µs | 1.77 |
| colorizer/render_then_frame/screen_160/200x60 | 269 µs | 183 µs | 1.47 |
| colorizer/render_then_frame/screen_160/80x25 | 59.9 µs | 34.6 µs | 1.73 |
| colorizer/render_then_frame/screen_200/200x60 | 170 µs | 117 µs | 1.46 |
| colorizer/render_then_frame/screen_200/80x25 | 65.1 µs | 40.2 µs | 1.62 |
| colorizer/render_then_frame/screen_80/200x60 | 193 µs | 107 µs | 1.80 |
| colorizer/render_then_frame/screen_80/80x25 | 60 µs | 30.3 µs | 1.98 |
| colorizer/scroll_render_then_frame/hex/200x60 | 866 µs | 515 µs | 1.68 |
| colorizer/scroll_render_then_frame/hex/80x25 | 414 µs | 253 µs | 1.64 |
| colorizer/scroll_render_then_frame/oklch/200x60 | 3.42 ms | 1.53 ms | 2.23 |
| colorizer/scroll_render_then_frame/oklch/80x25 | 1.46 ms | 663 µs | 2.20 |
| markdown_lists/enter/end/ordered/200 | 2.51 ms | 1.17 ms | 2.16 |
| markdown_lists/enter/end/ordered/50 | 768 µs | 387 µs | 1.98 |
| markdown_lists/enter/end/uniform/200 | 2.37 ms | 1.2 ms | 1.99 |
| markdown_lists/enter/end/uniform/50 | 746 µs | 396 µs | 1.88 |
| markdown_lists/enter/top/ordered/200 | 6.72 ms | 5.39 ms | 1.25 |
| markdown_lists/enter/top/ordered/50 | 1.24 ms | 852 µs | 1.46 |
| markdown_lists/enter/top/uniform/200 | 2.48 ms | 1.3 ms | 1.91 |
| markdown_lists/enter/top/uniform/50 | 770 µs | 416 µs | 1.85 |
| markdown_lists/undo/top/ordered/200 | 10.7 ms | 7.54 ms | 1.42 |
| markdown_lists/undo/top/ordered/50 | 2.06 ms | 1.26 ms | 1.64 |
| markdown_lists/undo/top/uniform/200 | 1.67 ms | 957 µs | 1.74 |
| markdown_lists/undo/top/uniform/50 | 508 µs | 286 µs | 1.78 |
| markdown_preview/render/prose/200x60 | 1.58 ms | 790 µs | 2.00 |
| markdown_preview/render/prose/80x25 | 352 µs | 188 µs | 1.87 |
| markdown_preview/render/tall_table/200x60 | 21.8 ms | 9.05 ms | 2.41 |
| markdown_preview/render/tall_table/80x25 | 21.7 ms | 9 ms | 2.41 |
| markdown_preview/render_then_frame/prose/200x60 | 1.62 ms | 835 µs | 1.94 |
| markdown_preview/render_then_frame/prose/80x25 | 362 µs | 201 µs | 1.80 |
| markdown_preview/render_then_frame/tall_table/200x60 | 22.5 ms | 9.8 ms | 2.30 |
| markdown_preview/render_then_frame/tall_table/80x25 | 22.7 ms | 9.78 ms | 2.32 |
| markdown_tables/around_column/1000 | 46.2 ms | 32.7 ms | 1.41 |
| markdown_tables/around_column/200 | 5.79 ms | 3.15 ms | 1.84 |
| markdown_tables/cell/far/3000 | 276 µs | 124 µs | 2.22 |
| markdown_tables/column/1000 | 35.8 ms | 25.4 ms | 1.41 |
| markdown_tables/column/200 | 4.43 ms | 2.34 ms | 1.90 |
| on_paste/markdown/10k/1 | — | 421 µs | — |
| on_paste/markdown/10k/200 | — | 51.2 ms | — |
| on_paste/markdown/short/1 | — | 32.3 µs | — |
| on_paste/markdown/short/200 | — | 2.05 ms | — |
| on_paste/markdown/url/1 | — | 31.4 µs | — |
| on_paste/markdown/url/200 | — | 2.05 ms | — |
| on_paste/none/10k/1 | — | 160 µs | — |
| on_paste/none/10k/200 | — | 1.82 ms | — |
| on_paste/none/short/1 | — | 12.4 µs | — |
| on_paste/none/short/200 | — | 1.07 ms | — |
| on_paste/one_unchanged/10k/1 | — | 163 µs | — |
| on_paste/one_unchanged/10k/200 | — | 2.05 ms | — |
| on_paste/one_unchanged/short/1 | — | 16.6 µs | — |
| on_paste/one_unchanged/short/200 | — | 1.21 ms | — |
| on_paste/three_unchanged/short/1 | — | 17.2 µs | — |
| on_paste/three_unchanged/short/200 | — | 1.36 ms | — |

## Checking for regressions

Run the bench on the table's machine and toolchain and compare the Mi columns. About 2%
is noise, and a change elsewhere in the crate can move a workload by up to 10% through
code layout alone, so re-run before trusting a small difference. Mc follows time more
closely and moves more: about 5% between builds on most rows, and up to 20% on the rows
that mostly call, so read it across several rows. `ROWS=<text>` runs the workloads whose
name contains the text and `ENGINES=eval,program` leaves Steel out. When a change moves
the numbers on purpose, replace the table and its heading line.
