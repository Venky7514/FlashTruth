"""Build and validate the Windows distribution before copying it to dist."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = re.search(r'^version = "([0-9]+\.[0-9]+\.[0-9]+)"', (ROOT / "Cargo.toml").read_text(),
                    re.MULTILINE)[1]
PRODUCT = VERSION + "-beta.1"
INSTALLER = f"FlashTruth-{PRODUCT}-Setup.exe"


def private_paths():
    home = Path.home()
    paths = {home: "/user", ROOT: "/FlashTruth", Path(tempfile.gettempdir()): "/temp",
             Path(os.getenv("CARGO_HOME", home / ".cargo")): "/cargo",
             Path(os.getenv("RUSTUP_HOME", home / ".rustup")): "/rustup"}
    for key in ("CARGO_TARGET_DIR", "TEMP", "TMP", "USERPROFILE"):
        if os.getenv(key):
            paths.setdefault(Path(os.environ[key]).resolve(), "/local")
    return paths


def build():
    paths = private_paths()
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    paths[Path(sysroot)] = "/toolchain"
    # Rust uses the last matching prefix. Encoded flags preserve spaces in paths.
    flags = []
    for path, replacement in sorted(paths.items(), key=lambda item: len(str(item[0]))):
        for prefix in sorted({str(path), path.as_posix()}):
            flags.append(f"--remap-path-prefix={prefix}={replacement}")
    flags.append("-Cstrip=symbols")
    env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS=chr(31).join(flags))
    subprocess.run(["cargo", "build", "--locked", "--release", "-j", "2", "-p", "flashtruth",
                    "--target-dir", str(ROOT / "target")], env=env, cwd=ROOT, check=True)


def validate(path):
    data = path.read_bytes()
    if not data.startswith(b"MZ") or PRODUCT.encode("utf-16le") not in data:
        raise ValueError(f"{path.name} is missing the expected beta version resource")
    # Inspect both narrow strings and UTF-16LE. Never print matched private data.
    lowered = data.lower()
    markers = {":\\users\\", ":/users/", "/home/", "/users/", ".pdb"}
    for prefix in private_paths():
        if prefix.parent != prefix:
            markers.update([str(prefix), prefix.as_posix()])
    for marker in markers:
        for encoding in ("utf-8", "utf-16le"):
            if marker.lower().encode(encoding) in lowered:
                raise ValueError(f"{path.name} contains a possible local path or debug reference")


def sign(path, certificate):
    if not certificate:
        return
    # Pass input as data, never interpolate a path into the PowerShell program.
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", """
        $ErrorActionPreference = 'Stop'
        $cert = Get-Item -LiteralPath ("Cert:\\CurrentUser\\My\\" + $env:FT_CERT)
        $s = Set-AuthenticodeSignature -FilePath $env:FT_FILE -Certificate $cert -HashAlgorithm SHA256
        if ($s.Status -ne 'Valid') { throw "Signature verification failed" }
    """], env=dict(os.environ, FT_FILE=str(path), FT_CERT=certificate), check=True)


def manifest(files):
    return "".join(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in files)


def package(binary, output, certificate):
    nsis = shutil.which("makensis") or str(Path(os.getenv("ProgramFiles(x86)", "C:/Program Files (x86)"))
                                        / "NSIS" / "makensis.exe")
    with tempfile.TemporaryDirectory(prefix="flashtruth-package-") as tmp:
        stage = Path(tmp)
        app = stage / "FlashTruth.exe"
        setup = stage / INSTALLER
        shutil.copyfile(binary, app)
        validate(app)
        sign(app, certificate)
        if certificate:
            validate(app)
        switch = "/D" if os.name == "nt" else "-D"
        subprocess.run([nsis, f"{switch}VERSION={VERSION}", f"{switch}BINARY={app}",
                        f"{switch}OUTPUT={setup}", "packaging/windows.nsi"], cwd=ROOT, check=True)
        sign(setup, certificate)
        validate(setup)
        files = [app, setup]
        sums = stage / "SHA256SUMS.txt"
        sums.write_bytes(manifest(files).encode("ascii"))
        output.mkdir(parents=True, exist_ok=True)
        for artifact in [*files, sums]:
            shutil.copyfile(artifact, output / artifact.name)
        if manifest([output / f.name for f in files]) != (output / sums.name).read_text():
            raise ValueError("Staged files do not match the manifest")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--certificate", default="")
    parser.add_argument("--require-signature", action="store_true")
    options = parser.parse_args()
    if options.require_signature and not options.certificate:
        parser.error("A certificate thumbprint is required for signed distribution")
    if options.certificate and not re.fullmatch("[0-9a-fA-F]{40}", options.certificate):
        parser.error("Invalid certificate thumbprint")
    if not options.certificate:
        print("Unsigned beta build. No code-signing certificate supplied.", flush=True)
    if not options.no_build:
        build()
    package(ROOT / "target/release/flashtruth.exe", ROOT / "dist", options.certificate)
