from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from tooling.install_offline_preview import verify_bundle


class InstallBundleTests(unittest.TestCase):
    def test_manifest_restricts_filename_and_checks_exact_bytes(self):
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            wheel = folder / "redmi_monitor_studio-0.1.0a0-py3-none-any.whl"
            manifest = folder / "SHA256SUMS"
            data = b"example wheel bytes"
            wheel.write_bytes(data)
            digest = sha256(data).hexdigest()
            manifest.write_text(f"{digest}  {wheel.name}\n", encoding="ascii")
            self.assertEqual(verify_bundle(folder), (wheel.name, data))
            wheel.write_bytes(data + b" ")
            with self.assertRaisesRegex(ValueError, "checksum"):
                verify_bundle(folder)
            manifest.write_text(f"{digest}  ../{wheel.name}\n", encoding="ascii")
            with self.assertRaisesRegex(ValueError, "one preview wheel"):
                verify_bundle(folder)

    def test_preflight_checks_checksum_without_running_anything_or_creating_target(self):
        from contextlib import redirect_stdout
        from io import StringIO
        import json
        from unittest.mock import patch
        from tooling import install_offline_preview as installer

        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            wheel = folder / "redmi_monitor_studio-0.1.0a0-py3-none-any.whl"
            blob = b"not executable; checksum only"
            wheel.write_bytes(blob)
            (folder / "SHA256SUMS").write_text(f"{sha256(blob).hexdigest()}  {wheel.name}\n", encoding="ascii")
            before = set(folder.iterdir())
            stdout = StringIO()
            with patch.object(installer, "__file__", str(folder / "install_offline_preview.py")), \
                    patch.object(installer.subprocess, "run", side_effect=AssertionError("should not run")), \
                    redirect_stdout(stdout):
                self.assertEqual(installer.main(["--verify-only"]), 0)
            self.assertEqual(set(folder.iterdir()), before)
            self.assertEqual(json.loads(stdout.getvalue()), {"checksum_verified": True, "installed": False,
                                                             "wheel": wheel.name, "sha256": sha256(blob).hexdigest()})

    def test_existing_target_is_unchanged_and_never_runs_venv(self):
        from contextlib import redirect_stderr
        from io import StringIO
        from unittest.mock import patch
        from tooling import install_offline_preview as installer

        with TemporaryDirectory() as tmp:
            target = Path(tmp)
            marker = target / "keep"
            marker.write_bytes(b"keep")
            stderr = StringIO()
            with patch.object(installer, "verify_bundle", return_value=("preview.whl", b"fixture")), \
                    patch.object(installer.subprocess, "run", side_effect=AssertionError("should not run")), \
                    redirect_stderr(stderr):
                self.assertEqual(installer.main(["--target", str(target)]), 2)
            self.assertEqual(list(target.iterdir()), [marker])
            self.assertEqual(marker.read_bytes(), b"keep")
            self.assertIn("creating the target directory", stderr.getvalue())
            self.assertIn("No target directory was created", stderr.getvalue())

    def test_invalid_offline_result_is_reported_as_partial_not_success(self):
        from contextlib import redirect_stderr, redirect_stdout
        from io import StringIO
        from types import SimpleNamespace
        from unittest.mock import patch
        from tooling import install_offline_preview as installer

        for result in ('[]', '{"ok":true,"simulation_only":true}'):
            with self.subTest(result=result), TemporaryDirectory() as tmp:
                target = Path(tmp) / "new"
                stderr, stdout = StringIO(), StringIO()
                with patch.object(installer, "verify_bundle", return_value=("preview.whl", b"fixture")), \
                        patch.object(installer.subprocess, "run",
                                     side_effect=[SimpleNamespace(stdout=""), SimpleNamespace(stdout=""), SimpleNamespace(stdout=""),
                                                  SimpleNamespace(stdout=result)]), \
                        redirect_stderr(stderr), redirect_stdout(stdout):
                    self.assertEqual(installer.main(["--target", str(target)]), 2)
                self.assertEqual(stdout.getvalue(), "")
                self.assertIn("running the installed offline fixture", stderr.getvalue())
                self.assertIn("partial install", stderr.getvalue())
                self.assertTrue(target.is_dir())

    def test_missing_venv_or_ensurepip_does_not_create_target(self):
        from contextlib import redirect_stderr
        from io import StringIO
        from unittest.mock import patch
        from tooling import install_offline_preview as installer

        with TemporaryDirectory() as tmp:
            target = Path(tmp) / "new"
            stderr = StringIO()
            with patch.object(installer, "verify_bundle", return_value=("preview.whl", b"fixture")), \
                    patch.object(installer.subprocess, "run",
                                 side_effect=installer.subprocess.CalledProcessError(1, "preflight")) as run, \
                    redirect_stderr(stderr):
                self.assertEqual(installer.main(["--target", str(target)]), 2)
            self.assertFalse(target.exists())
            run.assert_called_once()
            args = run.call_args.args[0]
            self.assertEqual(args[:3], (installer.sys.executable, "-I", "-c"))
            self.assertIn("ensurepip.version()", args[3])
            self.assertIn("checking for Python venv and ensurepip", stderr.getvalue())
            self.assertIn("No target directory was created", stderr.getvalue())
