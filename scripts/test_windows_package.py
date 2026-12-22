"""Offline checks for distribution privacy and portable checksums."""
import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "package", Path(__file__).resolve().parents[1] / "packaging/windows_package.py")
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)


class PackageTests(unittest.TestCase):
    def test_manifest_is_portable_and_complete(self):
        with tempfile.TemporaryDirectory() as tmp:
            files = [Path(tmp) / name for name in ("FlashTruth.exe", package.INSTALLER)]
            for file in files:
                file.write_bytes(file.name.encode())
            self.assertEqual(package.manifest(files), "".join(
                hashlib.sha256(f.name.encode()).hexdigest() + "  " + f.name + "\n" for f in files))

    def test_rejects_private_and_stale_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "app.exe"
            prefix = b"MZ" + package.PRODUCT.encode("utf-16le")
            app.write_bytes(prefix)
            package.validate(app)
            for bad in [r"C:\Users\Example\src", "/home/example/src", "app.PDB", str(package.ROOT)]:
                for encoding in ("utf-8", "utf-16le"):
                    with self.subTest(bad=bad, encoding=encoding), self.assertRaises(ValueError):
                        app.write_bytes(prefix + bad.encode(encoding))
                        package.validate(app)
            app.write_bytes(b"MZold")
            with self.assertRaises(ValueError):
                package.validate(app)

    def test_build_flags_are_scoped_and_preserve_spaces(self):
        with patch.object(package.subprocess, "check_output", return_value="SDK With Spaces"), \
                patch.object(package.subprocess, "run") as run:
            package.build()
        flags = run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"].split(chr(31))
        self.assertIn("--remap-path-prefix=SDK With Spaces=/toolchain", flags)
        self.assertIn("-Cstrip=symbols", flags)
        self.assertTrue(any(str(package.ROOT) in flag for flag in flags))

    def test_no_build_rejects_leaks_before_packaging(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(package.subprocess, "run") as run:
            app = Path(tmp) / "app.exe"
            app.write_bytes(b"MZ" + package.PRODUCT.encode("utf-16le") + b"C:/Users/Example")
            with self.assertRaises(ValueError):
                package.package(app, Path(tmp) / "out", "")
            run.assert_not_called()
            self.assertFalse((Path(tmp) / "out").exists())
