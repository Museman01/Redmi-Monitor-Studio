import unittest
from unittest.mock import patch
from redmi_monitor.profiles import identify, Source, validate_source
from redmi_monitor.ble_protocol import Command, encode, decode, LineBuffer
from redmi_monitor.adb import Adb, normalize_address

class CoreTests(unittest.TestCase):
    def test_profiles(self):
        p = identify("XMI27B3")
        self.assertEqual(p.year, 2025)
        family = identify(model="MiTV-MFFU1")
        self.assertIsNone(family.year)
        self.assertEqual(identify("XMI27B3", "MiTV-MFFU1"), p)
        self.assertEqual(identify("XMI3009", "MiTV-MFFU1").year, 2026)
        with self.assertRaises(ValueError):
            validate_source(family, Source.USBC)
        self.assertIsNone(identify("UNKNOWN", "MiTV-MFFU1"))
        with self.assertRaises(ValueError):
            validate_source(p, Source.USBC)
        self.assertEqual(validate_source(identify("XMI3009"), Source.USBC), Source.USBC)

    def test_protocol(self):
        self.assertEqual(encode(Command.SOURCE, Source.DP), b"SOURCE 29\n")
        self.assertEqual(encode(Command.VOLUME, 100), b"VOLUME 100\n")
        for command, arg in [(Command.VOLUME,101),(Command.BACKLIGHT,0),(Command.AUTH,"bad\n"),(Command.SOURCE,25),(Command.PING,1)]:
            with self.assertRaises(ValueError):
                encode(command,arg)

    def test_decode(self):
        self.assertEqual(decode(b'{"ok":true,"cmd":"STATE","volume":30}')["volume"],30)
        for line in [b'{"ok":true,"cmd":"STATE","volume":true}', b'{"ok":false,"cmd":"STATE"}', b'{"ok":true,"cmd":"STATE","source":25}']:
            with self.assertRaises(ValueError):
                decode(line)

    def test_fragmentation(self):
        buf = LineBuffer()
        self.assertEqual(buf.append(b"abc"), [])
        self.assertEqual(buf.append(b"def\nx\n"), [b"abcdef",b"x"])
        with self.assertRaises(ValueError):
            buf.append(b"x"*513)

    def test_address(self):
        self.assertEqual(normalize_address("192.168.2.10"),"192.168.2.10:5555")
        for value in ("192.168.2.10:0","192.168.2.999","192.168.2.10:5555;test"):
            with self.assertRaises(ValueError):
                normalize_address(value)

    @patch("redmi_monitor.adb.subprocess.run")
    def test_diagnostics(self, run):
        run.return_value.stdout = "example"
        device = Adb("192.168.2.10")
        self.assertEqual(device.diagnose()["model"]["value"],"example")
        self.assertEqual(run.call_count,9)

if __name__ == "__main__":
    unittest.main()
