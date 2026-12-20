# Release validation

FlashTruth 0.3.1 uses benchmark method 4. These checks cover functional behavior within small resource limits. They cannot establish hardware stability or calibrated benchmark performance.

## Automated checks

Formatting, strict Clippy, 64 default tests and the optimized Linux workspace build passed. Windows GNU Clippy and cross-compilation passed. Both Linux package payloads matched the tested binary, the packaged Linux desktop launched, and the Windows installer was built. See [build instructions](../BUILDING.md) for platform dependencies.

Two opt-in Linux release suites covered all 47 workloads and 13 edge cases. Assertions included live units, graphics frame times, mixed I/O write accounting, JSON reopening and comparison, active cancellation, parent disconnection, budget rejection and cleanup. These used one-second phases, one CPU thread, 20% intensity, 8 MiB memory settings and at most 4 MiB of write reservations per file test. Storage ran on tmpfs.

## Additional Linux checks

Run the scripts individually after building the release executable. Wait for compilation to finish and the system to cool. Keep generated reports private. They can contain hardware and sensor information.

| Script | Coverage | Passed |
| --- | --- | ---: |
| `scripts/qualify_laptop.py` | Nine discrete GPU cases, software Vulkan compute and six ext4/tmpfs cases | 16 |
| `scripts/qualify_low_space.py` | Free-space reserve rejection and actual ENOSPC in disposable RAM-backed mount namespaces | 2 |
| `scripts/qualify_worker_limits.py` | Invalid settings, thermal rejection, mixed I/O, uneven block sizes, file preservation and unavailable adapter selection | 24 |

The GPU and filesystem suite requires starting readings below 60 °C and stops at 70 °C. It requests 10% intensity and caps each file case at 4 MiB. The worker thermal rejection check only runs when a sensor already reads at least 40 °C. Never heat a system to trigger it. The low-space suite needs unprivileged user and mount namespaces. It does not fill the host drive.

For independent comparisons, see the [fio and STREAM procedure](REFERENCE_VALIDATION.md).

## Outstanding qualification

Native Windows launch, MSVC linking, installation and removal, DX12, physical drive disconnection, additional device and filesystem combinations, sensor calibration, screen readers, multi-monitor layouts and extended stability still require dedicated validation.
