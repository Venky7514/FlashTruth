# Contributing to FlashTruth

Contributors are welcome to report issues, join discussions, review code and submit pull requests. **Only [@Venky7514](https://github.com/Venky7514), the repository owner, merges changes and manages official FlashTruth releases.**

## Submit a change

1. Fork the repository and create a branch from `main` in your fork.
2. Make a focused change and add or update relevant tests.
3. Open a pull request against `Venky7514/FlashTruth:main`. Explain the change, list the checks you ran and flag anything you could not test. Remove personal paths and device identifiers from logs and screenshots.
4. Address review comments by pushing updates to your fork. Leave the final review and merge to @Venky7514.

Do not push directly to the upstream repository, merge pull requests or enable auto merge. Passing CI does not authorize a merge. The owner alone selects release versions, manages upstream tags, signs and publishes official packages, and creates, edits or deletes GitHub releases. CI artifacts are for testing only.

## Engineering guidelines

Keep measurements real, bounded, reproducible and explicit about limitations. Do not add networking, telemetry, accounts, unbounded benchmark history, a separate CLI, synthetic user facing results or arbitrary aggregate scores.

Run formatting, Clippy with warnings denied, all workspace tests and the optimized workspace build. Run hardware smoke tests only by explicit choice. Keep them short and limit writes. Never run sustained write or extended stress tests on a contributor's machine without explicit selection. Do not raise thermal ceilings merely to make a test pass.

Add numerical tests for statistics and unit conversions, malformed input cases for parsers, cancellation/cleanup tests for resource ownership, and output checks for every new kernel. Increment benchmark versions when workload or timing semantics change. Record operation counts, working sets, threading, synchronization and timing windows in BENCHMARK_METHODOLOGY.md.

Unsafe code needs an explanation of bounds, alignment, lifetimes and platform guarantees plus a safe public interface. Unsupported hardware should return a structured error. A buffer allocation or unavailable sensor must never fabricate a hardware value.

## Release checks for the owner

Before publishing a release, validate on physical Windows and Linux systems with integrated/discrete GPUs, multiple filesystems, removable drives and permission limited sessions. Exercise device removal, worker crash, cancellation during preparation and full disk failures. Compare storage against equivalent fio settings and memory kernels against an established bandwidth tool. Document discrepancies rather than calibrating results to expected numbers.
