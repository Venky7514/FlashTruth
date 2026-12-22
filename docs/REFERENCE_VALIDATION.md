# Bounded reference validation

FlashTruth 0.3.1 beta, benchmark method 4, optimized Linux x86-64 build. These are short development checks, **not calibrated device specifications or official STREAM benchmark results**. The memory comparison is based on a variant of the STREAM benchmark code with five iterations.

## Conditions

Compilation and other FlashTruth workloads had finished. The harness waited for exposed hwmon readings below 78 °C; FlashTruth retained its 85 °C safeguard. fio and FlashTruth ran sequentially against separate disposable files on the same ext4 volume: 4 MiB cyclic file, 64 KiB sequential reads, one thread, synchronous QD1, one second, matching direct/buffered flags, verification disabled for the throughput comparison. Preparation wrote at most 12 MiB in total. No measured write workload or raw device was used.

fio 3.41 was built from the upstream release archive. STREAM 5.10 source came from the University of Virginia and was compiled with `-O3 -fopenmp -DSTREAM_ARRAY_SIZE=8388608 -DNTIMES=5`, then run with `OMP_NUM_THREADS=1`. It used three 64 MiB arrays and passed its numerical validation. FlashTruth copied a 64 MiB working set for one second using one Rayon thread.

## Interpreting results

STREAM Copy counts both read and write traffic. Divide its reported rate by two to compare payload bytes. STREAM uses the best time after its first iteration. FlashTruth averages measured windows and includes Rayon dispatch. The original threaded backend included a per-block completion channel. The updated Linux QD1 sequential and random read path uses positional reads in the worker and still includes completion timing, histogram accounting and monitoring. Reports identify it as `synchronous pread` so earlier threaded results are excluded from compatible overlays.

Keep buffered pages resident for both tools. The harness uses `--invalidate=0` because fio can invalidate the cache when a cyclic workload loops. Small cached files measure cache behavior and cannot establish physical device throughput.

## Linux beta comparison

The same laptop ran one bounded pass per build, pinned to one CPU. Each value compares FlashTruth with the reference measured in that pass.

| Measurement | Threaded baseline | Updated beta |
| --- | ---: | ---: |
| Buffered sequential read vs fio | 45.4% | 107.2% |
| Direct sequential read vs fio | 92.7% | 99.0% |
| Memory copy vs normalized STREAM | 83.9% | 78.3% |

The buffered read gap narrowed after removing the thread handoff for each block. The memory copy code was unchanged. These one-second observations show run-to-run variation and cannot establish a speed advantage or a regression.

## Reproduce

Use `scripts/validate_reference.py` as described in BUILDING.md. Its exact commands, limits and normalization are in source. The tools are optional development dependencies, never runtime dependencies. Longer repeated runs, more queue models, devices and platforms are required before drawing broad performance conclusions.

Source provenance:

- [fio 3.41](https://github.com/axboe/fio/tree/fio-3.41): release archive SHA-256 `38f2c723eda1d94fd25c91dbad30da7a551a58840b7a6368eaee3daa700fb088`.
- [STREAM source](https://www.cs.virginia.edu/stream/FTP/Code/stream.c): SHA-256 `a52bae5e175bea3f7832112af9c085adab47117f7d2ce219165379849231692b`. Source is unmodified; the bounded compile-time settings above differ from full run-rule qualification.
- [fio cache-loop implementation](https://github.com/axboe/fio/blob/fio-3.41/io_u.c) and [fio options](https://github.com/axboe/fio/blob/fio-3.41/HOWTO.rst).
