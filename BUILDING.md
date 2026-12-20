# Building FlashTruth

Use current stable Rust (edition 2024; development toolchain 1.100.1). Cargo.lock pins compatible dependencies: eframe 0.38, egui_plot 0.39, wgpu 30 and sysinfo 0.40. wgpu 30 is used consistently rather than introducing an additional backend version.

## Linux

A C/C++ linker, pkg-config, graphics driver, X11 or Wayland and libxkbcommon are needed. Debian/Ubuntu packages:

```sh
sudo apt-get install build-essential pkg-config libxkbcommon-dev libwayland-dev libx11-dev libxi-dev libxcursor-dev libxrandr-dev libgl1-mesa-dev
cargo build --locked --release --workspace
./target/release/flashtruth
```

File dialogs use the desktop's XDG portal. Install an appropriate xdg-desktop-portal backend for your compositor. Basic benchmarking works without elevated permissions. GPU benchmarks need a Vulkan, GL or other wgpu-supported driver. The UI uses OpenGL; GPU benchmarking uses a separate wgpu device in a subprocess.

On Arch Linux use the matching base-devel, pkgconf, libxkbcommon, wayland, libx11, libxi, libxcursor, libxrandr, mesa and desktop portal packages. Dependencies are build/system prerequisites, not bundled background services.

## Windows 10/11

Install stable Rust with the `x86_64-pc-windows-msvc` target and Visual Studio C++ Build Tools / Windows SDK:

```powershell
cargo build --locked --release --workspace
.\target\release\flashtruth.exe
```

The executable launches without a console window. Direct I/O uses the native unbuffered file flag, with aligned buffers and offsets. Device/driver-specific validation is still required. GPU backend availability depends on installed drivers.

## Offline use

The compiled application requires no internet connection. Initial dependency download needs network access; use `cargo vendor` and a Cargo source replacement if an offline build is required. No web browser or web server is embedded.

## Development

Run formatting, Clippy, workspace tests and a release build as shown in README. CI runs those checks on Linux and Windows and packages the native application. Local Windows execution cannot be substituted by Linux compilation; successful CI and physical-machine validation are release gates.

## Native packages

`bash packaging/linux.sh` builds a release executable, a filesystem archive and a Debian package under `dist/`. `--no-build` packages an existing release. This script never installs anything. Build on the oldest Linux distribution you intend to support: the resulting executable inherits that build host’s glibc requirement.

On Windows, install NSIS, then run `./packaging/windows.ps1`. The installer is per-user, creates a Start menu shortcut and uninstaller, and does not request administration or create services/startup tasks. `-NoBuild` packages an existing release. `-CertificateThumbprint <thumbprint>` signs the executable and installer with an existing certificate in the current user’s certificate store. Without it, the package is unsigned; no certificate or publisher identity is fabricated. Release signing and timestamp policy remain the publisher’s responsibility.

Optional FFmpeg and Rust executables on PATH enable the video/compilation workloads. They are not required for other benchmarks and are never installed by FlashTruth. Builds record compiler/tool versions in results where relevant.


## Opt-in reference validation

Build [fio 3.41](https://github.com/axboe/fio/releases/tag/fio-3.41) and the official [STREAM](https://www.cs.virginia.edu/stream/) C benchmark outside the repository. For the documented bounded comparison, compile STREAM with `-O3 -fopenmp -DSTREAM_ARRAY_SIZE=8388608 -DNTIMES=5`, then run:

```sh
python3 scripts/validate_reference.py --fio /absolute/path/to/fio --stream /absolute/path/to/stream
```

The harness uses one-second read-only fio workloads, at most 12 MiB total file preparation, one-thread FlashTruth copy/read tests and three 64 MiB STREAM arrays. Run only after compilation finishes and the machine has cooled. It saves actual normalized ratios under `target/`; results are not asserted identical because algorithms and aggregation differ. These tools are development references and are never application dependencies. See [reference validation](docs/REFERENCE_VALIDATION.md).
