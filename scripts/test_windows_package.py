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
            with self.assertRaises(ValueError):
                package.validate(app)
            for bad in [r"C:\Users\Example\src", "/home/example/src", "app.PDB", str(package.ROOT)]:
                for encoding in ("utf-8", "utf-16le"):
                    with self.subTest(bad=bad, encoding=encoding):
                        with self.assertRaisesRegex(ValueError, "Privacy check failed") as error:
                            package.scan_private(prefix + bad.encode(encoding))
                        self.assertIn(f"encoding={encoding}, offset=", str(error.exception))
                        if bad == "app.PDB":
                            expected = len(prefix) + len("app".encode(encoding))
                            self.assertIn(f"offset={expected})", str(error.exception))
                        self.assertNotIn(bad, str(error.exception))
            app.write_bytes(b"MZold")
            with self.assertRaises(ValueError):
                package.validate(app)

    def test_build_flags_are_scoped_and_preserve_spaces(self):
        with patch.object(package.subprocess, "check_output", side_effect=["host: x86_64-pc-windows-gnu", "SDK With Spaces"]), \
                patch.object(package.subprocess, "run") as run:
            package.build()
        flags = run.call_args.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"].split(chr(31))
        self.assertIn("--remap-path-prefix=SDK With Spaces=/toolchain", flags)
        self.assertIn("-Cstrip=symbols", flags)
        self.assertNotIn("-Clink-arg=/DEBUG:NONE", flags)
        self.assertTrue(any(str(package.ROOT) in flag for flag in flags))

    def test_msvc_disables_debug_output(self):
        with patch.dict(package.os.environ, {"CARGO_BUILD_TARGET":"x86_64-pc-windows-msvc"}), \
                patch.object(package.subprocess, "check_output", side_effect=["host: x86_64-pc-windows-msvc", "SDK"]), \
                patch.object(package.subprocess, "run") as run:
            package.build()
        env = run.call_args.kwargs["env"]
        args = run.call_args.args[0]
        self.assertEqual(args[args.index("--target")+1], "x86_64-pc-windows-msvc")
        self.assertIn("-Ctarget-feature=+crt-static", env["CARGO_ENCODED_RUSTFLAGS"].split(chr(31)))
        self.assertEqual(env["CARGO_PROFILE_RELEASE_DEBUG"], "false")
        self.assertIn("-Clink-arg=/DEBUG:NONE", env["CARGO_ENCODED_RUSTFLAGS"].split(chr(31)))

    def test_codeview_blocks_even_without_a_pdb_suffix(self):
        from types import SimpleNamespace as Fields
        pe = Fields(FILE_HEADER=Fields(Machine=0x8664), OPTIONAL_HEADER=Fields(Magic=0x20b, Subsystem=2),
                    is_exe=lambda: True, is_dll=lambda: False,
                    DIRECTORY_ENTRY_DEBUG=[Fields(struct=Fields(Type=2))])
        with self.assertRaisesRegex(ValueError, "codeview-debug-directory"):
            package.check_resources(pe, False)

    def test_no_build_rejects_leaks_before_packaging(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(package.subprocess, "run") as run:
            app = Path(tmp) / "app.exe"
            app.write_bytes(b"MZ" + package.PRODUCT.encode("utf-16le") + b"C:/Users/Example")
            with self.assertRaises(ValueError):
                package.package(app, Path(tmp) / "out", "")
            run.assert_not_called()
            self.assertFalse((Path(tmp) / "out").exists())

    def test_signed_release_needs_certificate_and_timestamp(self):
        for cert, url in [("", ""), ("bad", "https://example.invalid"),
                          ("a" * 40, ""), ("a" * 40, "http://example.invalid")]:
            with self.assertRaises(ValueError):
                package.validate_signing(cert, url, True)
        package.validate_signing("a" * 40, "https://example.invalid", True)

    def test_timestamp_and_signature_verification_are_mandatory(self):
        with patch.object(package.shutil, "which", return_value="signtool.exe"), \
                patch.object(package.subprocess, "run") as run:
            package.sign(Path("local beta.exe"), "a" * 40, "https://example.invalid")
        signing, verifying = run.call_args_list
        self.assertIn("/tr", signing.args[0])
        self.assertIn("/tw", verifying.args[0])
        self.assertTrue(signing.kwargs["check"] and verifying.kwargs["check"])

    def test_runtime_dependencies_in_normal_and_delayed_imports(self):
        from types import SimpleNamespace as Fields
        for name in ("DIRECTORY_ENTRY_IMPORT", "DIRECTORY_ENTRY_DELAY_IMPORT"):
            for dll in (b"VCRUNTIME140.dll", b"vcruntime140_1.DLL", b"MSVCP140_ATOMIC_WAIT.dll"):
                with self.subTest(name=name, dll=dll), self.assertRaisesRegex(ValueError, "runtime dependency"):
                    package.check_runtime_imports(Fields(**{name: [Fields(dll=dll)]}))
        package.check_runtime_imports(Fields(DIRECTORY_ENTRY_IMPORT=[
            Fields(dll=dll) for dll in (b"ucrtbase.dll", b"msvcrt.dll", b"msvcp_win.dll", b"kernel32.dll")]))
