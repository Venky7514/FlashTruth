#!/usr/bin/env bash
# Build the ordinary Linux application package; never installs or changes the host.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
if [[ ${1:-} != --no-build ]]; then cargo build --locked --release -p flashtruth; fi
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/root/usr/bin" "$stage/root/usr/share/applications" "$stage/root/usr/share/icons/hicolor/scalable/apps" "$stage/root/usr/share/doc/flashtruth" "$stage/control" dist
install -m755 target/release/flashtruth "$stage/root/usr/bin/flashtruth"
install -m644 assets/flashtruth.desktop "$stage/root/usr/share/applications/"
install -m644 assets/flashtruth.svg "$stage/root/usr/share/icons/hicolor/scalable/apps/"
install -m644 LICENSE QUICKSTART.txt README.md SAFETY.md BENCHMARK_METHODOLOGY.md BUILDING.md ARCHITECTURE.md CONTRIBUTING.md "$stage/root/usr/share/doc/flashtruth/"
mkdir -p "$stage/root/usr/share/doc/flashtruth/docs"
install -m644 docs/STATUS.md docs/VALIDATION.md docs/REQUIREMENTS_AUDIT.md docs/REFERENCE_VALIDATION.md "$stage/root/usr/share/doc/flashtruth/docs/"
arch=$(uname -m)
tar --owner=0 --group=0 --numeric-owner -czf "dist/flashtruth-${version}-linux-${arch}.tar.gz" -C "$stage/root" .
case "$arch" in x86_64) debarch=amd64;; aarch64) debarch=arm64;; *) echo "Archive created; no Debian architecture mapping for $arch";exit 0;;esac
glibc_min=$(readelf -V target/release/flashtruth | sed -n 's/.*Name: GLIBC_\([0-9][0-9.]*\).*/\1/p' | sort -V | tail -1)
libc_dependency="libc6"
if [[ -n "$glibc_min" ]]; then libc_dependency="libc6 (>= $glibc_min)"; fi
cat > "$stage/control/control" <<CONTROL
Package: flashtruth
Version: $version
Section: utils
Priority: optional
Architecture: $debarch
Maintainer: FlashTruth contributors
Depends: $libc_dependency, libgcc-s1, libstdc++6, libxkbcommon0, libwayland-client0, libx11-6, libgl1
Description: Offline hardware benchmarking and diagnostics
 Native desktop benchmarks with bounded storage writes, local health readings,
 sustained performance graphs, stress tests and exportable reports.
CONTROL
printf '2.0\n' > "$stage/debian-binary"
tar --owner=0 --group=0 --numeric-owner -czf "$stage/control.tar.gz" -C "$stage/control" .
tar --owner=0 --group=0 --numeric-owner -czf "$stage/data.tar.gz" -C "$stage/root" .
output="$PWD/dist/flashtruth_${version}_${debarch}.deb"
(cd "$stage" && ar r "$output" debian-binary control.tar.gz data.tar.gz)
(cd dist && sha256sum "flashtruth-${version}-linux-${arch}.tar.gz" "flashtruth_${version}_${debarch}.deb" > SHA256SUMS)
