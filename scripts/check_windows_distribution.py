"""Verify Windows release files and reject damaged copies without executing them."""
import argparse
from pathlib import Path
import struct
import sys
import tempfile

import pefile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import windows_package as package


def check(folder):
    app, setup = folder / "FlashTruth.exe", folder / package.INSTALLER
    package.validate(app)
    package.validate(setup, installer=True)
    if package.manifest([app, setup]) != (folder / "SHA256SUMS.txt").read_text():
        raise ValueError("Incorrect distribution manifest")
    data = app.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3c)[0]
    optional = pe + 24
    # Replace one real import in a disposable copy, keeping its RVA unchanged.
    dependency = b"VCRUNTIME140.dll"
    with pefile.PE(data=data, fast_load=True) as image:
        image.parse_data_directories(directories=[pefile.DIRECTORY_ENTRY["IMAGE_DIRECTORY_ENTRY_IMPORT"]])
        entry = next(item for item in image.DIRECTORY_ENTRY_IMPORT if len(item.dll) >= len(dependency))
        start = image.get_offset_from_rva(entry.struct.Name)
        end = start + len(entry.dll)
    # Mutate independent copies. Leave the public product marker intact in
    # the malformed header cases so a marker-only validator cannot pass.
    cases = {
        "runtime dependency": data[:start] + dependency.ljust(end - start, bytes(1)) + data[end:],
        "truncated": data[:pe + 24],
        "wrong machine": data[:pe + 4] + b"\x4c\x01" + data[pe + 6:],
        "missing resource directory": data[:optional + 128] + bytes(8) + data[optional + 136:],
        "stale product version": data.replace(package.PRODUCT.encode("utf-16le"),
                                              ("0" * len(package.PRODUCT)).encode("utf-16le")),
        "debug path": data + r"C:\Users\Fixture\app.pdb".encode("utf-16le"),
    }
    with tempfile.TemporaryDirectory() as root:
        copy = Path(root) / "app.exe"
        for name, contents in cases.items():
            copy.write_bytes(contents)
            try:
                package.validate(copy)
            except ValueError as error:
                if name == "runtime dependency" and "External Visual C++ runtime dependency" not in str(error):
                    raise
                print("Rejected", name)
            else:
                raise AssertionError(f"Accepted {name}")
    print("Verified both Windows packages and portable checksums")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    check(parser.parse_args().folder)
