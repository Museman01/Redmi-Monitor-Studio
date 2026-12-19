from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

from redmi_monitor.gpro_start import main


def fixture_edid(vendor: str, product: int, *, extended: bool = False) -> bytes:
    data = bytearray(128)
    data[:8] = bytes.fromhex("00 ff ff ff ff ff ff 00")
    pnp = sum((ord(letter) - 64) << shift for letter, shift in zip(vendor, (10, 5, 0)))
    data[8:10] = pnp.to_bytes(2, "big")
    data[10:12] = product.to_bytes(2, "little")
    data[12:16] = b"S3CR"
    data[54:59] = bytes((0, 0, 0, 0xFC, 0))
    data[59:72] = b"PRIVATE-TEXT\n"
    data[126] = int(extended)
    data[127] = -sum(data) % 256
    if extended:
        ext = bytearray(128)
        ext[0] = 2
        ext[127] = 254
        data.extend(ext)
    return bytes(data)


class EdidCliTests(TestCase):
    def run_cli(self, f: Path):
        out, err = StringIO(), StringIO()
        with (patch("socket.socket", side_effect=AssertionError("local file only")),
              redirect_stdout(out), redirect_stderr(err)):
            code = main(["identify-edid", "--file", str(f)])
        return code, out.getvalue(), err.getvalue()

    def test_launcher_classifies_saved_revisions_without_raw_or_live_claim(self):
        with TemporaryDirectory() as tmp:
            f = Path(tmp) / "private-edid.bin"
            for vendor, product, qualification in (
                ("XMI", 0x3009, "reference_model_only"), ("XMI", 0x27B3, "older_model_read_only"),
                ("XYZ", 0x3009, "unrecognized"),
            ):
                with self.subTest(vendor=vendor, product=product):
                    original = fixture_edid(vendor, product, extended=True)
                    f.write_bytes(original)
                    code, out, err = self.run_cli(f)
                    self.assertEqual((code, err), (0, ""))
                    self.assertNotIn("PRIVATE", out)
                    self.assertNotIn("private-edid", out)
                    data = json.loads(out)
                    self.assertEqual(data["edid_identifier"], f"{vendor}{product:04X}")
                    self.assertEqual(data["qualification"], qualification)
                    for key in ("live_identity_verified", "firmware_verified", "write_compatibility_verified"):
                        self.assertIs(data[key], False)
                    self.assertEqual(f.read_bytes(), original)

    def test_rejects_wrong_header_mismatched_blocks_and_bad_checksums(self):
        fixture = fixture_edid("XMI", 0x3009, extended=True)
        for blob in (b"\x01" + fixture[1:], fixture[:128], fixture[:-1] + b"\x00"):
            with self.subTest(len=len(blob)), TemporaryDirectory() as tmp:
                f = Path(tmp) / "report.bin"
                f.write_bytes(blob)
                code, out, err = self.run_cli(f)
                self.assertEqual((code, out), (2, ""))
                self.assertNotIn(str(f), err)
                self.assertEqual(f.read_bytes(), blob)
