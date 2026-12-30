# Implementation coverage and platform qualification

**Version 0.3.1** adds measured write curves, live metric selection, frame time samples and stricter storage confirmation. See [REQUIREMENTS_AUDIT.md](REQUIREMENTS_AUDIT.md) for the coverage matrix; native Windows and broader physical device qualification remain.

Version 0.3 implements all 47 listed test variants as real workloads. Capability dependent tests return an explicit unsupported result when the adapter, driver or optional local tool cannot support them. The desktop contains no simulated result path or placeholder feature controls.

## Implemented additions

* Streaming file gzip compression/extraction, full size transfers with fixed buffers, configurable thousands file datasets, warm up and SHA256 verification.
* Per test explanations, keyboard navigation/cancellation, AccessKit support and multi scale rendering tests.
* Windows cache/storage/TRIM/memory error/performance limit/PCIe providers and optional Linux NVML memory/temperature/clock event discovery.
* Windows overlapped IOCP storage, cancellation and completion draining; Linux io_uring and labelled blocking fallback.
* Shared file, budget limited cache recovery and controlled read/write interference; candidate write cache boundary and post drop statistics with causal caveats.
* HMAC authenticated crash recovery records, directory identity checks and active worker leases; process group/Job Object descendant containment.
* Allocated VRAM integrity with full byte coverage and address dependent patterns; conservative budget limits and explicit physical residency limitations.
* Complete sphere occluder shadow queries in the deterministic scene.
* SMBIOS modules/speeds/reported channels, PCIe link comparisons on Linux, DXGI memory budgets on Windows, battery/power data and read only NVMe/ATA SMART queries.
* Moving block confidence intervals, repeat intervals, clock/temperature correlations, local background CPU estimates and fitted cache transitions.
* Optional offline FFV1 video encoding, Rust compilation and combined productivity.
* Stress outcome/error ledger, partial cancelled observations, all selected combined loads and proportional duty control.
* Phase annotations, same chart temperature/performance axes and cumulative data X coordinates, compatible multi series overlays, block size/thread/QD/working set views, selected benchmark PNG export and atomic report writes.
* Linux archive/Debian packaging and per user Windows NSIS installer, with optional certificate based signing.

## Deliberate measurement limits

RAM and VRAM integrity checks within the operating system cannot inspect memory reserved by the OS/firmware or prove absolute stability. VRAM residency may be managed by the driver. Firmware module/channel information, SMART access, GPU budgets and temperatures depend on exposed interfaces and permissions. Missing information remains unavailable; no hardware capability, vendor counter unit or temperature is invented.

Cyclic file tests estimate effective write cache behavior in the tested range, not physical SLC capacity. Storage budgets can end a phase early. Phase means and interleaved workloads must be interpreted with the recorded configuration. Optional executable versions affect workload comparability. Signing requires an actual publisher certificate.

## Remaining physical qualification

Windows 10/11 native launch, MSVC release/installer testing, DX12 and discrete GPU execution; device specific unbuffered/IOCP behavior; SATA/HDD/SD/USB and removable drive disconnection; low space races and restricted permissions; manufacturer health counter interpretation; high DPI/accessibility review across platforms; long duration stress behavior; and broader reference tool performance equivalence (bounded fio/STREAM comparisons are documented). Linux cross compilation verifies Windows code and linking, not Windows execution.

See [VALIDATION.md](VALIDATION.md) for checks actually performed. No physical qualification is claimed from a build or a short smoke test.
