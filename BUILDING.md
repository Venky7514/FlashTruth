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

`bash packaging/linux.sh` builds a release executable, a filesystem archive and a Debian package under `dist/`. `--no-build` packages an existing release. Verify the archive and Debian package with `(cd dist && sha256sum -c SHA256SUMS)`. This script never installs anything. Build on the oldest Linux distribution you intend to support: the resulting executable inherits that build host’s glibc requirement.

Windows builds embed the FlashTruth icon and version resources. Use the Windows SDK resource compiler with MSVC, or MinGW windres with Windows GNU. Set `RC` to the resource compiler executable if automatic discovery fails.

For distribution, install NSIS and Python 3.10+ on PATH. Use a Python virtual environment for the pinned build-time PE reader. Run these commands from PowerShell at the repository root.

```powershell
python -m pip install --only-binary=:all: --require-hashes -r packaging/requirements-windows.txt
./packaging/windows.ps1
python scripts/check_windows_distribution.py dist
```

The script uses locked dependencies, strips symbols, and remaps build paths only for the Cargo process. It stages a standalone `FlashTruth.exe`, a per-user `FlashTruth-0.3.1-beta.1-Setup.exe` and a portable `SHA256SUMS.txt` under `dist/`. The beta uses Windows file version 0.3.1.1 and product version 0.3.1-beta.1. It shares the existing FlashTruth installation directory, Start menu shortcut and uninstall registration. Use a disposable Windows profile for installation tests.

`-NoBuild` reuses the executable from `target/release`. It checks the PE architecture, GUI subsystem, icon group, numeric and text version resources, and scans for local paths and debug references. MSVC builds disable PDB output and incremental linking. A privacy rejection reports a rule, encoding and byte offset for string matches without printing the matched data. Keep the scan enabled when troubleshooting. If rejected, rebuild with the normal packaging command. This targeted scan cannot prove the absence of all sensitive data. Review the two executables and the manifest before publication.

The installer accepts an empty destination or the registered installation with its existing files. New installations record ownership in the installation directory and the per-user registry. The uninstaller checks both records before removing its files. Older installations without an ownership marker require the original matching registration and executables. Use the original uninstaller first if moving to another directory.

Local evaluation builds are unsigned by default. For production distribution use a Windows SDK Developer Prompt with SignTool and supply `-RequireSignature -CertificateThumbprint <thumbprint> -TimestampUrl <HTTPS-RFC3161-URL>`. Use a trusted code-signing certificate from the current user's personal store and an approved timestamp service. The script signs and timestamps a staging copy before embedding it, then signs and timestamps the installer. Verification failures and missing timestamp warnings block output. Do not publish an unsigned build as a signed release.

Optional FFmpeg and Rust executables on PATH enable the video/compilation workloads. They are not required for other benchmarks and are never installed by FlashTruth. Builds record compiler/tool versions in results where relevant.


## Opt-in reference validation

Build [fio 3.41](https://github.com/axboe/fio/releases/tag/fio-3.41) and the official [STREAM](https://www.cs.virginia.edu/stream/) C benchmark outside the repository. For the documented bounded comparison, compile STREAM with `-O3 -fopenmp -DSTREAM_ARRAY_SIZE=8388608 -DNTIMES=5`, then run:

```sh
python3 scripts/validate_reference.py --fio /absolute/path/to/fio --stream /absolute/path/to/stream
```

The harness uses one-second read-only fio workloads, at most 12 MiB total file preparation, one-thread FlashTruth copy/read tests and three 64 MiB STREAM arrays. Run only after compilation finishes and the machine has cooled. It saves actual normalized ratios under `target/`; results are not asserted identical because algorithms and aggregation differ. These tools are development references and are never application dependencies. See [reference validation](docs/REFERENCE_VALIDATION.md).
