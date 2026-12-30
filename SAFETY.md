# Safety model

Storage benchmarks never open raw block devices for writing. They create unpredictable, exclusively owned temporary directories and new files. Existing user files are not used as benchmark targets. Preparation counts against the per test hard write budget. Atomic reservations prevent concurrent workers within a test from exceeding it. Native statvfs / GetDiskFreeSpaceEx queries check the selected filesystem (including mounts omitted by disk enumeration) and preserve at least 1 GiB of free capacity before allocation. Linux RAM backed filesystems receive an explicit measurement limitation. The desktop defaults to the user’s home directory, with the target shown before any storage run. External concurrent writers can still exhaust the filesystem; I/O errors stop the test and trigger cleanup.

All file based runs require a concrete confirmation showing maximum total host writes, number of tests and target directory. Large totals or sustained write selection receive an intensive write warning. Normal profiles exclude sustained writes. A read test still writes preparation data, so its budget is disclosed. Combined stress is explicitly selected and can affect system responsiveness.

Memory allocation is bounded and checked against available memory. Temperature checks use OS reported sensors and the lower of the user ceiling and reported critical temperature. Any sensor crossing that ceiling stops the run; the hottest sensor need not belong to the tested component. Missing readings are disclosed and no thermal protection is claimed when unavailable. No power limits, voltage, clocks, fans, firmware settings or OS configuration are changed.

Cancellation is cooperative between batches/I/O operations. Blocked calls may require subprocess termination after five seconds. A device driver stuck in uninterruptible kernel sleep may delay actual process exit and cleanup. Closing the app terminates active workers asynchronously. The parent owns the outer temporary directory and removes it after child exit, covering worker crashes.

Crash recovery uses a private HMAC with SHA256 ownership journal, random marker, canonical directory identity and a shared worker lease. Startup and the Settings recovery button remove only authenticated directories with matching identity and no active lease. Invalid or replaced entries are left untouched. The journal contains cleanup paths, never benchmark history. Do not delete its authentication key while abandoned files need recovery.

Unix workers run in their own process group; Windows workers belong to a kill on close Job Object. Helper executables inherit this containment. Cancellation and parent cleanup terminate descendants before removing owned files. If a process is stuck in uninterruptible kernel I/O, cleanup can be delayed by the OS.

Linux NVMe uses read only Get Log Page; ATA uses only SMART READ DATA / READ THRESHOLDS through SG_IO. Windows uses the NVMe storage property query and WMI SMART providers. Raw ATA values remain explicitly vendor specific; no vendor counter units are guessed. No elevation is requested. Permission failures are shown as unavailable.

VRAM tests reserve at most 80% of an available device budget and one quarter of available host RAM; missing budget information imposes a 256 MiB cap. Driver residency and OS reserved physical memory cannot be established by this test. Combined stress checks the sum of selected resource estimates before starting all workers. Available capacity can change after this check; allocation and device failures are reported.

No destructive storage, extended stress or thermal tests run automatically at startup or in ordinary CI. Optional FFmpeg/rustc workloads use deterministic input and output pipes, no network or output files, a 64 MiB output cap and 60 second helper deadline. Only installed tools are used; the application never installs them.

The latest completed run is automatically saved as one local JSON snapshot in the application data folder. It includes hardware details and measurements. Clear it in Settings before sharing a device. Manual exports are separate.

Results exports exclude usernames, hostnames, serial numbers and identifying mount paths by design. GPU/CPU model names, driver versions and nonidentifying system details remain for reproducibility. Exported reports are user controlled files. HTML escapes imported text and has no external resources or scripts.

Streaming filesystem workloads (method 4) reserve preparation, a 4 KiB warm up and measured output against the same cap. Compression reserves an upper bound for gzip expansion rather than risking an over budget encoded stream. Large file sizes do not allocate equally large RAM buffers. Small file count is explicit (default 4,096); completed batches are verified before owned files are removed. Native Windows property queries and optional NVML calls are read only; no power, fan, clock or driver configuration is changed.
