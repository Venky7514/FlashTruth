# FlashTruth

[Start here](QUICKSTART.txt) for your first test, a guide to the graphs and examples of how to interpret results.

An offline, native Rust hardware measurement utility for Linux and Windows. FlashTruth measures real workloads and automatically keeps the last successful run on this device. Open Results to review it after restarting, or use Settings → Clear saved run to remove the snapshot. Export reports to keep older runs. There are no accounts, network services, telemetry, leaderboards or overall scores.

**Version 0.3.1** includes 47 real benchmark workloads, native Linux and Windows backends, and offline reports. See the [feature coverage](docs/REQUIREMENTS_AUDIT.md), [implementation status](docs/STATUS.md) and [validation](docs/VALIDATION.md) for coverage and remaining physical platform qualification. Measurements are observations, not device specifications or guarantees of hardware stability.

## Build and run

Install the current stable Rust toolchain and the native dependencies in [BUILDING.md](BUILDING.md), then:

```sh
cargo run --release -p flashtruth
```

Use release builds for benchmarking. The only user facing application is the native desktop executable. Its internal subprocess protocol is not a supported CLI product.

## Available functionality

* Overview, Benchmarks, Stress Tests, Health, Results and Settings screens, high DPI scaling, live interactive Truth Curves, cancellable subprocess workers, sequential profile queues and explicitly selected combined load.
* Live and recorded charts show phase markers, units, available temperatures and CPU clocks. Storage charts can use completed writes as the horizontal axis. JSON and HTML also preserve sessions containing only failures or cancellations.
* File only sequential, random and mixed storage tests, synchronization latency, sustained cyclic writes, aligned direct I/O on Linux/Windows with explicit buffered fallback, QD 1 to 64 via Linux io_uring, Windows IOCP or a labelled concurrent thread fallback, individual completion latency histograms, hard write budgets including preparation, authenticated crash recoverable temporary directories, and verification. Cache recovery and controlled read/write interference reuse one prepared file and a shared budget.
* Integer, floating point, SSE2 dot product where supported, matrix, sorting, compression/decompression, SHA256, branch and cache sensitive CPU tests.
* Streaming gzip file compression/extraction, full configured size transfers, and configurable small file workloads (4,096 files by default), with budgeted warm up and content verification.
* Memory read/write/copy, dependent randomized pointer chasing, allocation and memory integrity. Thread, working set, block size and queue depth experiment sequences.
* wgpu FP32/FP16 arithmetic (when supported), matrix multiplication, host/device transfers, buffer bandwidth, reduction, and an original fixed resolution instanced 3D scene with GPU timestamps where available. Software adapters are explicitly identified. VRAM integrity verifies every byte of a bounded GPU allocation with address dependent patterns.
* Deterministic offline JSON, text, image, in memory SQLite, file copy, small file and combined productivity workloads. Optional installed FFmpeg and rustc enable validated lossless video encoding and offline compilation; the other tests do not require them.
* Real CPU/RAM/filesystem/GPU discovery, OS exposed thermal sensors, SMBIOS module data, negotiated PCIe links, GPU memory budgets where exposed, battery readings, and read only NVMe/ATA health on Linux and Windows when permitted.
* Confidence intervals, repeat consistency, clock/temperature correlations, background CPU observations, phase annotations, evidence based diagnostics, session comparison, JSON/CSV/self contained HTML/PNG exports and JSON import. Identifying volume names and mount paths are redacted from exports.

Quick, Standard and Deep select explicit test lists and budgets; displayed estimates are calculated from each workload’s phases, duration, repetitions and recovery idle. Setup adds time. Sustained writes, recovery/interference experiments, VRAM integrity and stress tests require explicit selection. Every file based run presents its maximum write budget for confirmation, even read tests because they prepare data.

## Verification

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

The normal tests use tiny bounded files. The ignored full workload smoke test is explicitly opt in and uses one second tests and at most 4 MiB host writes per file test:

```sh
cargo test --release -p flashtruth --test worker_protocol all_real_workloads -- --ignored --nocapture --test-threads=1
```

Do not run benchmarks while compiling. The smoke test requires an actual supported GPU adapter and can stop on thermal safeguards.

See [validation results](docs/VALIDATION.md).

Read [methodology](BENCHMARK_METHODOLOGY.md), [safety](SAFETY.md), [architecture](ARCHITECTURE.md), [platform status](docs/STATUS.md) and [contribution guidance](CONTRIBUTING.md) before interpreting or changing benchmarks.

Licensed under MIT.
