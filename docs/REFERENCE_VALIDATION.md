# Bounded reference validation

FlashTruth 0.3.0, benchmark method 4, optimized Linux x86-64 build. These are short development checks, **not calibrated device specifications or official STREAM benchmark results**. The memory comparison is based on a variant of the STREAM benchmark code with five iterations.

## Conditions

Compilation and other FlashTruth workloads had finished. The harness waited for exposed hwmon readings below 78 °C; FlashTruth retained its 85 °C safeguard. fio and FlashTruth ran sequentially against separate disposable files on the same ext4 volume: 4 MiB cyclic file, 64 KiB sequential reads, one thread, synchronous QD1, one second, matching direct/buffered flags, verification disabled for the throughput comparison. Preparation wrote at most 12 MiB in total. No measured write workload or raw device was used.

fio 3.41 was built from the upstream release archive. STREAM 5.10 source came from the University of Virginia and was compiled with `-O3 -fopenmp -DSTREAM_ARRAY_SIZE=8388608 -DNTIMES=5`, then run with `OMP_NUM_THREADS=1`. It used three 64 MiB arrays and passed its numerical validation. FlashTruth copied a 64 MiB working set for one second using one Rayon thread.

## Interpreting results

STREAM Copy counts both read and write traffic. Divide its reported rate by two to compare payload bytes. STREAM uses the best time after its first iteration. FlashTruth averages measured windows and includes Rayon dispatch. The blocking storage backend also includes worker communication, completion timing and histogram accounting.

Keep buffered pages resident for both tools. The harness uses `--invalidate=0` because fio can invalidate the cache when a cyclic workload loops. Small cached files measure cache behavior and cannot establish physical device throughput.

## Reproduce

Use `scripts/validate_reference.py` as described in BUILDING.md. Its exact commands, limits and normalization are in source. The tools are optional development dependencies, never runtime dependencies. Longer repeated runs, more queue models, devices and platforms are required before drawing broad performance conclusions.

Source provenance:

- [fio 3.41](https://github.com/axboe/fio/tree/fio-3.41): release archive SHA-256 `38f2c723eda1d94fd25c91dbad30da7a551a58840b7a6368eaee3daa700fb088`.
- [STREAM source](https://www.cs.virginia.edu/stream/FTP/Code/stream.c): SHA-256 `a52bae5e175bea3f7832112af9c085adab47117f7d2ce219165379849231692b`. Source is unmodified; the bounded compile-time settings above differ from full run-rule qualification.
- [fio cache-loop implementation](https://github.com/axboe/fio/blob/fio-3.41/io_u.c) and [fio options](https://github.com/axboe/fio/blob/fio-3.41/HOWTO.rst).
