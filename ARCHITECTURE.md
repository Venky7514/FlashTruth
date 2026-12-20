# Architecture

The workspace has three crates rather than many tightly coupled miniature crates:

- `flashtruth-core`: benchmark identity/configuration, errors, cancellation, hardware discovery, isolated platform health parsing, statistics, diagnostics, reports and units. It has no UI dependency.
- `flashtruth-engines`: storage, CPU, memory, GPU and real-world workloads plus shared monitoring and measurement aggregation. WGSL sources are embedded from `shaders/`.
- `flashtruth` (`desktop/`): egui/eframe application, native dialogs, preferences and subprocess lifecycle.

Each benchmark implements the shared `Benchmark` execution contract through Engine. Typed Test/Config/Job describe identity, compatibility options and bounded resources. Engine validates configuration and memory limits before dispatch. Unsupported adapters or workloads are structured errors, not fabricated results. Workloads own setup/warm-up, execution and output validation. RAII handles resource cleanup. Engine attaches deterministic findings to completed results.

The desktop launches the **same executable** with a private worker switch. One JSON Job is written to stdin, followed only by an optional cancellation command. Workers stream line-delimited Phase/Sample/Telemetry/Complete/Skipped/Failed/Cancelled events through stdout. Diagnostics use stderr. The UI performs discovery, dialog I/O and report file I/O on threads and receives events over channels. Rendering never executes benchmark workloads.

Normal queues are FIFO, with one worker at a time. Combined stress is an explicit exception, with every selected worker admitted together after an aggregate resource check. The desktop owns a unique outer temporary directory; each file workload owns an inner directory. Cancellation is cooperative first. A watchdog terminates a worker after five seconds if it cannot return from a blocked driver call. Cleanup waits for process exit before removing the outer directory. Worker crashes leave the desktop session usable; errors stop the remaining queue rather than silently producing incomplete profiles.

Result histories live only in RAM. TOML preferences contain configuration/profile/scale, not results or mount paths. JSON is a versioned, explicit export format with a 64 MiB import limit. CSV exposes time-window measurements. HTML is self-contained with inline SVG and escaped text. PNG in the desktop exports the explicitly selected benchmark, without silently truncating the session. Library exports reject more than 128 curves. Reports are written to sibling temporary files and atomically replaced only after success; JSON exports larger than the import limit are rejected before replacement. No database is used for history; the SQLite benchmark creates an in-memory temporary database only.

Unsafe code is confined to aligned allocation, runtime-dispatched SSE2, Linux io_uring / Windows IOCP submission and lifetime management, firmware/health reads, DXGI and Job Object bindings. Native async requests retain buffers until every outstanding request drains. An unrecoverable ring error intentionally leaks the bounded process-local buffers until worker exit rather than free memory the kernel could still access. Each boundary documents its lifetime, bounds and platform assumptions. Windows direct-I/O flags use the standard library's OpenOptions extension. macOS is not a supported release target yet.

Recovery uses authenticated core-owned directory records and OS file locks. The parent and worker hold shared leases; cleanup requires an exclusive lease and revalidated identity. The recovery key and claims are the only persistent operational state besides preferences.

Monitoring samples CPU activity, available memory and temperatures in the worker. It subtracts that worker and its descendants from total CPU usage to estimate competing activity; it exports no process names. This is local measurement data, not network telemetry. Combined loads explicitly mark their configuration so isolated comparisons cannot be presented as compatible. Stress outcomes retain elapsed duration, reported errors and partial samples on cancellation/failure.

Optional offline tools are isolated behind a bounded pipe runner. GPU integrity and real-world workloads use the same cancellation, thermal and reporting contracts as all other benchmarks. Windows metadata uses read-only WMI, firmware and storage APIs; Linux uses documented sysfs and ioctl interfaces. Missing fields remain optional.
