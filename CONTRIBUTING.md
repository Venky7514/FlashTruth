# Contributing

Keep measurements real, bounded, reproducible and explicit about limitations. Do not add networking, telemetry, accounts, persistent benchmark history, a separate CLI, synthetic user-facing results or arbitrary aggregate scores.

Run formatting, Clippy with warnings denied, all workspace tests and the optimized workspace build. Hardware-dependent smoke tests must remain opt-in, short and write-bounded. Never run sustained write or extended stress tests on a contributor's machine without explicit selection. Do not raise thermal ceilings merely to make a test pass.

Add numerical tests for statistics and unit conversions, malformed input cases for parsers, cancellation/cleanup tests for resource ownership, and output checks for every new kernel. Increment benchmark versions when workload or timing semantics change. Record operation counts, working sets, threading, synchronization and timing windows in BENCHMARK_METHODOLOGY.md.

Unsafe code needs an explanation of bounds, alignment, lifetimes and platform guarantees plus a safe public interface. Unsupported hardware should return a structured error. A buffer allocation or unavailable sensor must never fabricate a hardware value.

Before publishing a release, validate on physical Windows and Linux systems with integrated/discrete GPUs, multiple filesystems, removable drives and permission-limited sessions. Exercise device removal, worker crash, cancellation during preparation and full-disk failures. Compare storage against equivalent fio settings and memory kernels against an established bandwidth tool. Document discrepancies rather than calibrating results to expected numbers.
