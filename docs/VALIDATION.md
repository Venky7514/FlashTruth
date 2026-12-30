# Release validation

FlashTruth 0.3.1 uses benchmark method 4. These checks cover functional behavior within small resource limits. They cannot establish hardware stability or calibrated benchmark performance.

## Automated checks

Formatting, strict Clippy, 88 default Linux Rust tests and the optimized Linux workspace build passed. The beta core and engine libraries cross compiled for Windows GNU LLVM. Both Linux package payloads matched the tested binary. Earlier packaging checks covered the Linux desktop launch and Windows installer build. See [build instructions](../BUILDING.md) for platform dependencies.

Two opt in Linux release suites covered all 47 workloads and 17 edge cases. Assertions included live units, graphics frame times, mixed I/O write accounting, JSON reopening and comparison, active cancellation, parent disconnection, budget rejection and cleanup. These used one second phases, one CPU thread, 20% intensity, 8 MiB memory settings and at most 4 MiB of write reservations per file test. Storage ran on tmpfs.

The 50% mixed control uses seed 2, QD2 and 4 KiB blocks. IOCP and io_uring request a read and a write in the first pair. Check actual completed operation counts separately from preparation writes. A one sided run at a requested ratio between 0% and 100% reports an incomplete mix and cannot qualify both directions. Keep the observation even when a retry passes.

For imported mixed I/O reports, remove the directional metadata and limitations in a disposable copy. Check explicit all read and all written samples, a read followed by a write in separate intervals, and a missing write counter. Only verified mixes should enter comparisons, overlays or scaling. Intentional 0% and 100% reads are single direction controls. Confirm the warning still allows inspection of the excluded row. At 200% scale in an 820 × 600 window, check the Export label and scroll through the graph to the result cards.

## Additional Linux checks

Run the scripts individually after building the release executable. Wait for compilation to finish and the system to cool. Keep generated reports private. They can contain hardware and sensor information.

| Script | Coverage | Passed |
| --- | --- | ---: |
| `scripts/qualify_laptop.py` | Nine discrete GPU cases, software Vulkan compute and six ext4/tmpfs cases | 16 |
| `scripts/qualify_low_space.py` | Free space reserve rejection and actual ENOSPC in disposable RAM backed mount namespaces | 2 |
| `scripts/qualify_worker_limits.py` | Invalid settings, thermal rejection, mixed I/O, uneven block sizes, file preservation and unavailable adapter selection | 24 |

The GPU and filesystem suite requires starting readings below 60 °C and stops at 70 °C. It requests 10% intensity and caps each file case at 4 MiB. The worker thermal rejection check only runs when a sensor already reads at least 40 °C. Never heat a system to trigger it. The low space suite needs unprivileged user and mount namespaces. It does not fill the host drive.

For independent comparisons, see the [fio and STREAM procedure](REFERENCE_VALIDATION.md).

## Windows distribution checks

In a fresh Windows profile, test the exact packaged executable on a normal desktop and in a guest without working OpenGL. The Windows launcher tries OpenGL, Direct3D 12 and Vulkan in separate child processes, in that order. Identify the window by its renderer child PID. Each attempt has 30 seconds to render the initial overview and acknowledge readiness. A failed startup may advance to the next backend. After the launcher authorizes interaction, an unexpected exit must never restart a session. Verify a final native diagnostic when every backend fails. Check both installed and portable binaries with virtual graphics on and off. For Vulkan qualification, verify the staging upload and first frames in both MSVC and GNU builds. Capture stderr for device loss or queue errors. Check that the UI actually paints and responds, and that a single short memory run and its preferences survive restart. A graphics diagnostic alone does not count as a successful launch. Keep worker adapter checks separate from UI rendering.

In the fresh profile, run a one second Memory read from the installed desktop app and wait for worker cleanup. Confirm that no new `%TEMP%\flashtruth-session-*` directory or `%LOCALAPPDATA%\FlashTruth\FlashTruth\data\recovery\*.json` record remains. Keep `ownership.key`. Check stderr for error 145, restart the app and verify that the result is restored without a recovery warning. Repeat with cancellation and confirm the last successful result is unchanged.

On the disposable hosted runner, verify installer testing with a missing per user Uninstall parent and with an existing parent. The fixture may initialize missing ancestors. It must refuse an existing FlashTruth registration and preserve unrelated entries.

The Python suite includes nine packaging tests for privacy, build flags, rejection of stale or unsafe inputs and portable checksums. The Windows CI workflow packages with the same command used locally. It tests copies with a VC runtime import, truncated headers, wrong architecture, missing resources, stale version and embedded debug paths. A separate test on a disposable GitHub hosted runner checks metadata, SHA256 digests, installed file identity, shortcut creation, registry values, refusal of an occupied custom folder, rollback after simulated registration failure, user file preservation and removal. It starts the installed worker with invalid input and verifies the parser response without starting a benchmark. Confirm the MSVC package in a clean Windows Sandbox without a preinstalled Visual C++ Redistributable before release. The upgrade fixture uses the current payload with an older registration version. It does not qualify migration from every historical release. A run of this workflow is required to confirm the new installer on Windows.

## GPU guard regression tests

Run `python -m unittest discover -s scripts` on either platform. These tests use simulated driver and worker output. The Windows qualification script accepts fractional temperatures, checks every reported card against the ceiling and requires NVML telemetry for the selected GPU index. It rejects ambiguous names and index changes. A native run is still needed to verify driver and adapter behavior.

## Native Windows smoke qualification

The supplied 0.3.1 package passed a limited smoke test on Windows 11 Pro (build 26300, x86_64, NTFS). The supplied installer and executable were unsigned. The installed executable matched the supplied standalone binary by SHA256. The tested installer SHA256 was `2a73331cfa1eb8ffe943a842b9c0616a92e4f81e6305b69793cce31509932191`.

| Check | Result |
| --- | --- |
| Installation and launch | Silent NSIS install exited successfully under a standard account. The per user uninstall entry showed 0.3.1 and the Start menu shortcut launched the installed app. |
| UI and benchmark | Memory read completed with live samples, a results graph and zero reported host writes. The NTFS result and its graph reopened from the saved run after exiting and relaunching. |
| NTFS storage | The confirmation showed the selected test directory and a 2 MiB cap. Dismissing it left the directory untouched. The confirmed sequential read completed using direct I/O and native IOCP at queue depth 2 with 4 KiB blocks. It reported exactly 1 MiB of preparation writes and removed its temporary files. A preexisting sentinel in the test directory was unchanged. |
| Active cancellation | The installed worker was sent `cancel` after its first sequential read I/O sample. It emitted one `Cancelled` terminal event and exited in 0.4 seconds after the command. The worker directory was empty and the saved result was unchanged. This test used a 1 MiB write cap. |
| Reports | JSON reopened as an imported report and self comparison showed a 0.0% difference. CSV contained both runs and their sample units, HTML contained both results, and the selected graph decoded as a 1200 × 300 PNG. |
| GPU discovery | Vulkan and DX12 enumerated both the Intel UHD Graphics and NVIDIA GeForce RTX 3050 Laptop GPU. GPU workloads were deferred. FlashTruth reported no readable temperatures, and `nvidia-smi` reported 67 °C at 0% utilization throughout a 30 second cooldown with FlashTruth closed, above the below 60 °C start criterion used for hardware GPU qualification. |
| Uninstall | Silent NSIS uninstall exited successfully and removed the install directory, Start menu shortcut and HKCU uninstall entry. The saved result, preferences and exported reports were unchanged by uninstall. |

The completed workloads used one second runs, one configured CPU thread, 10% requested duty, an 8 MiB memory setting and a 69 °C configured ceiling. Active cancellation used a two second maximum measurement phase. The two file based checks had a combined cap of 3 MiB of benchmark host writes. FlashTruth did not report usable thermal readings for this run. Treat these results as functional checks only.

### Windows NVIDIA follow up

The Windows sensor implementation now queries the optional System32 NVML driver for each NVIDIA GPU. It skips devices that cannot supply a reading. The supplied 0.3.1 binaries predate this source change.

On the RTX 3050 Laptop GPU, three consecutive sensor queries returned 66 °C, matching the surrounding `nvidia-smi` readings. A Windows GNU preview worker configured with a 40 °C ceiling refused a memory job before measurement and identified NVIDIA GPU 0 (NVML). All 37 Windows core library tests passed.

On 22 December 2026, the first DX12 attempt started at 59 °C and the external guard stopped it at 60 °C. After further cooling, the rebuilt Windows GNU preview passed both one second `GpuCompute` checks at 10% requested intensity. Each run had a fresh preflight reading and a 60 °C worker ceiling.

| Backend | Start | Observed peak | Valid samples | Benchmark host writes | Result |
| --- | ---: | ---: | ---: | ---: | --- |
| Vulkan | 57 °C | 58 °C | 4 | 0 bytes | Pass |
| DX12 retry | 57 °C | 58 °C | 4 | 0 bytes | Pass |

Both completed runs reported the requested adapter and backend, returned positive finite measurements and NVML telemetry, and left the worker directory empty.

After a native build finishes and the machine cools, use the exact adapter name reported by `nvidia-smi` with the rebuilt executable. For example, in PowerShell run

```powershell
python scripts/qualify_windows_gpu.py .\target\debug\flashtruth.exe "NVIDIA GeForce RTX 3050 Laptop GPU"
```

The check requests one second of compute at 10% intensity on DX12 and Vulkan, with a fresh temperature check before each worker. It requires all reported NVIDIA GPUs to be below 60 °C, sets the worker ceiling to 60 °C and checks the selected backend, samples, NVML telemetry and zero benchmark host writes. Use `--backend Vulkan` or `--backend Dx12` to run one case. Preview builds are suitable for functional checks only.

### Installed optimized Windows build

On 22 December 2026 the Windows GNU optimized 0.3.1 rebuild with NVML support was packaged with NSIS 3.12. The per user installation registered version 0.3.1 and its uninstaller. The installed binary matched the optimized executable byte for byte. Launching from the Start menu showed NVIDIA GPU 0 (NVML) at 64 °C, matching the driver reading at launch.

After cooldown, the installed executable passed both one second compute checks on the RTX 3050 Laptop GPU with 10% requested intensity and a 60 °C ceiling. Each worker had a separate temperature preflight, returned valid NVML telemetry and left its temporary directory empty.

| Backend | Start | Observed peak | Valid samples | Benchmark host writes |
| --- | ---: | ---: | ---: | ---: |
| DX12 | 58 °C | 59 °C | 4 | 0 bytes |
| Vulkan | 57 °C | 58 °C | 4 | 0 bytes |

The tested executable SHA256 was `6904796f9ca3e2a1856f4ce97e44767ef853fe160cf2fe054446e01e7d166800`. The installer SHA256 was `e9fd4751523c3f7fba0883a8805a1f82d5066a1cce0cd8a7116d8944b08e9b4b`.

## Outstanding qualification

Native MSVC linking, Windows GPU workloads beyond compute, physical drive disconnection, additional device and filesystem combinations, sensor calibration, screen readers, multi monitor layouts and extended stability still require dedicated validation.
