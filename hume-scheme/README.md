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
`src/` as committed with this table, 2026-12-10, on mains power.

| workload | eval Mi | eval Mc | eval ms | program Mi | program Mc | program ms | steel Mi | steel Mc | steel ms | steel ÷ program ms |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| startup | 0.4 | 0.1 | 0.03 | 0.6 | 0.1 | 0.04 | 957.3 | 236.5 | 56.55 | 1598.7 |
| fib 27 | 292.5 | 46.6 | 11.52 | 292.8 | 46.2 | 11.42 | 555.3 | 102.6 | 25.02 | 2.2 |
| tak 18 12 6 x10 | 286.1 | 44.2 | 11.00 | 286.2 | 44.0 | 10.94 | 651.7 | 127.5 | 30.86 | 2.8 |
| sum-loop 5M | 620.0 | 73.6 | 18.29 | 620.3 | 74.8 | 18.55 | 6700.9 | 1007.0 | 248.02 | 13.4 |
| queens 8 x5 | 99.5 | 22.9 | 5.61 | 99.6 | 23.3 | 5.61 | 526.0 | 96.6 | 23.55 | 4.2 |
| list map/reverse 300k | 549.8 | 102.2 | 26.89 | 550.0 | 101.2 | 26.59 | 1654.0 | 300.0 | 73.51 | 2.8 |
| closures 1M | 1280.2 | 222.4 | 54.27 | 1280.2 | 223.1 | 54.40 | 2508.8 | 441.3 | 106.80 | 2.0 |
| strings 100k | 152.4 | 22.7 | 4.59 | 152.2 | 22.8 | 4.60 | 284.3 | 48.1 | 11.50 | 2.5 |
| string-map 100k x10 | 437.0 | 55.2 | 13.73 | 437.1 | 55.6 | 13.77 | n/a | n/a | n/a | n/a |
| string-fold 100k x10 | 760.1 | 133.6 | 32.65 | 760.2 | 136.0 | 33.29 | n/a | n/a | n/a | n/a |
| string-ref loop 100k x10 | 756.9 | 110.8 | 27.27 | 757.1 | 109.8 | 27.19 | 22551.7 | 3303.8 | 809.00 | 29.8 |
| vectors 100k x20 | 943.7 | 119.3 | 29.15 | 944.0 | 118.4 | 29.21 | 7047.6 | 1096.3 | 269.81 | 9.2 |
| quicksort 100k | 1317.2 | 265.3 | 64.19 | 1316.8 | 266.4 | 64.29 | 9382.5 | 1772.7 | 434.96 | 6.8 |
| deep recursion 10k x100 | 463.1 | 68.6 | 17.04 | 463.3 | 68.0 | 16.67 | 973.0 | 144.6 | 35.77 | 2.1 |
| set! loop 2M | 288.0 | 59.5 | 14.47 | 288.1 | 59.6 | 14.43 | 5039.3 | 779.7 | 187.08 | 13.0 |
| conditionals 200k | 362.0 | 92.8 | 22.37 | 362.1 | 94.1 | 22.70 | 1565.7 | 299.9 | 73.36 | 3.2 |
| variadic + 1M | 345.1 | 40.0 | 9.82 | 345.1 | 38.7 | 9.46 | 1502.3 | 228.4 | 56.05 | 5.9 |
| keyword calls 100k x3 | 802.4 | 148.4 | 36.11 | 802.4 | 148.7 | 36.31 | 3616.3 | 660.1 | 160.17 | 4.4 |
| cadr 1M | 312.0 | 41.4 | 10.37 | 312.2 | 42.0 | 10.41 | 2617.1 | 521.1 | 127.11 | 12.2 |
| assoc 100 x200k | 999.1 | 126.8 | 30.63 | 999.2 | 127.7 | 30.76 | 11009.8 | 2127.9 | 522.20 | 17.0 |
| vector-for-each 100k x20 | 1502.0 | 235.8 | 57.98 | 1502.1 | 236.6 | 58.30 | n/a | n/a | n/a | n/a |
| map two lists 100k x10 | 1035.2 | 178.0 | 43.41 | 1034.4 | 181.6 | 44.81 | 19732.2 | 4192.0 | 1025.80 | 22.9 |
| fold 100k x10 | 797.7 | 140.4 | 34.48 | 797.8 | 146.7 | 35.84 | 1580.3 | 300.1 | 74.30 | 2.1 |
| scheme fold 100k x10 | 791.0 | 118.1 | 29.15 | 790.8 | 117.3 | 29.00 | 1981.2 | 328.4 | 80.94 | 2.8 |
| apply 500k | 559.6 | 69.1 | 17.22 | 559.6 | 69.6 | 17.34 | 1771.9 | 309.9 | 75.32 | 4.3 |
| dynamic-wind 200k | 611.2 | 107.4 | 26.45 | 611.3 | 108.4 | 26.62 | 2185.9 | 424.6 | 102.91 | 3.9 |
| parameterize 200k | 457.6 | 70.4 | 17.22 | 457.7 | 70.4 | 17.35 | 4140.8 | 790.3 | 194.58 | 11.2 |
| guard 200k | 774.3 | 132.0 | 32.63 | 774.5 | 131.8 | 32.48 | n/a | n/a | n/a | n/a |
| native, 0 args 1M | 329.0 | 39.1 | 9.76 | 329.1 | 39.0 | 9.62 | 1442.4 | 218.3 | 53.69 | 5.6 |
| native, 1 arg 1M | 385.0 | 44.7 | 11.09 | 385.1 | 45.7 | 11.15 | 1522.2 | 227.8 | 56.46 | 5.1 |
| native, 3 args 1M | 447.0 | 55.5 | 14.00 | 447.1 | 54.4 | 13.45 | 1670.4 | 256.8 | 62.55 | 4.7 |
| native keyword calls 100k x3 | 420.9 | 61.1 | 15.16 | 421.0 | 60.8 | 15.03 | n/a | n/a | n/a | n/a |
| apply append 2000 lists x300 | 163.6 | 28.9 | 7.05 | 163.7 | 29.3 | 7.11 | 66940.8 | 10174.1 | 2486.98 | 349.8 |
| merge sort 20k ordered + reversed | 717.9 | 135.0 | 33.01 | 722.6 | 135.3 | 33.22 | 3681.0 | 710.1 | 172.43 | 5.2 |
| list-sort 20k ordered + reversed | 57.5 | 10.8 | 2.51 | 57.6 | 11.1 | 2.51 | 1221892.0 | 206368.2 | 50976.18 | 20318.0 |
| vector-find-median 100k random x5 | 1592.3 | 236.8 | 58.72 | 1592.5 | 241.3 | 59.89 | n/a | n/a | n/a | n/a |
| split lines 5k x5 | 318.2 | 85.4 | 20.96 | 316.5 | 85.3 | 20.69 | 113232.9 | 18818.6 | 4644.90 | 224.5 |
| string-split lines 5k x5 | 22.3 | 4.1 | 1.15 | 22.2 | 4.3 | 1.15 | 25.8 | 4.8 | 0.96 | 0.8 |
| string-contains 200k | 164.2 | 22.9 | 5.75 | 164.3 | 23.3 | 5.77 | n/a | n/a | n/a | n/a |
| words 5k lines x2 | 648.7 | 137.6 | 34.04 | 648.6 | 138.8 | 34.31 | n/a | n/a | n/a | n/a |
| string->list round trip 5k lines x4 | 339.8 | 59.7 | 14.63 | 340.1 | 59.9 | 14.67 | 411.1 | 73.1 | 17.94 | 1.2 |
| string port table 3000 rows x10 | 305.9 | 54.8 | 13.51 | 305.6 | 55.0 | 13.52 | 1533.6 | 295.0 | 73.13 | 5.4 |
| write-char 1M | 408.5 | 62.3 | 15.55 | 408.5 | 62.0 | 15.34 | 5718.2 | 1128.4 | 278.24 | 18.1 |
| records 500k | 793.7 | 111.7 | 27.63 | 793.8 | 112.4 | 27.65 | n/a | n/a | n/a | n/a |
| assoc string keys 148 x50k | 639.8 | 81.2 | 20.21 | 639.8 | 80.0 | 19.81 | 4106.5 | 826.8 | 204.98 | 10.3 |
| hex numbers 200k | 740.1 | 113.5 | 27.86 | 740.2 | 115.8 | 28.45 | 1672.5 | 275.6 | 68.00 | 2.4 |
| hook fan-out 5 x100k | 615.0 | 101.1 | 24.97 | 615.1 | 102.5 | 25.31 | 2901.5 | 589.4 | 143.16 | 5.7 |
| error objects 200k | 932.2 | 172.5 | 42.63 | 932.3 | 172.5 | 42.39 | n/a | n/a | n/a | n/a |
| equal? 500 hunks x250 | 173.4 | 35.8 | 8.95 | 173.5 | 36.9 | 9.12 | 212.5 | 41.7 | 10.25 | 1.1 |
| read 2000 data rows x10 | 198.1 | 37.2 | 9.18 | 199.5 | 37.8 | 9.26 | 1347.0 | 289.6 | 71.01 | 7.7 |
| read-bytevector! 4M | 4.2 | 0.7 | 0.28 | 4.3 | 1.0 | 0.27 | 10.2 | 3.3 | 0.62 | 2.3 |
| write 2000 data rows x10 | 209.0 | 43.7 | 10.79 | 209.0 | 44.0 | 10.85 | 514.0 | 92.7 | 22.71 | 2.1 |
| call from Rust 100k | 39.0 | 5.5 | 1.46 | 39.0 | 6.4 | 1.54 | 145.4 | 24.2 | 5.75 | 3.7 |
| compile 2000 definitions | 443.6 | 112.9 | 27.49 | 446.6 | 99.7 | 24.24 | 8948.1 | 2088.3 | 510.30 | 21.1 |
| compile 1000 macro uses | 190.0 | 48.0 | 11.91 | 189.8 | 42.1 | 10.42 | 1366.8 | 252.6 | 61.74 | 5.9 |
| 1M live pairs, 3M churned | 1073.7 | 178.0 | 44.27 | 1073.4 | 179.1 | 44.50 | 6521.0 | 1004.9 | 247.56 | 5.6 |
| mapping, string keys | 279.9 | 57.7 | 14.16 | 279.9 | 57.5 | 14.12 | n/a | n/a | n/a | n/a |
| hashmap, string keys | 102.0 | 23.4 | 5.75 | 102.2 | 23.8 | 5.70 | 139.5 | 34.8 | 6.82 | 1.2 |
| hashmap, symbol keys | 100.3 | 22.8 | 5.65 | 100.5 | 23.0 | 5.58 | 140.5 | 35.8 | 6.69 | 1.2 |
| set, string keys | 97.9 | 22.8 | 5.57 | 98.0 | 22.7 | 5.55 | 125.1 | 28.8 | 6.07 | 1.1 |
| write mapping, hashmap of 2000 data rows x10 | 390.2 | 82.7 | 20.37 | 389.9 | 82.5 | 20.37 | n/a | n/a | n/a | n/a |
| 20k live collections, 3M churned | 816.8 | 130.9 | 33.02 | 816.6 | 133.3 | 32.56 | n/a | n/a | n/a | n/a |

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
