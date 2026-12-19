from dataclasses import replace
import hashlib
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from redmi_monitor.gpro_provision import PINNED_AGENT, ProvisionAction, plan_provisioning, verify_local_apk

class ProvisionTests(unittest.TestCase):
    facts = dict(adb_connected=True, tcp_ready=False, package_installed=True,
                 process_running=True, apk_available=True)

    def plan(self, **overrides):
        return plan_provisioning(**(self.facts | overrides))

    def test_update_precedes_tcp_ready(self):
        self.assertIs(self.plan(tcp_ready=True, installed_version=11, bundled_version=12).action, ProvisionAction.UPDATE)
        self.assertEqual(self.plan(tcp_ready=True, adb_connected=False, installed_version=11,
                                   bundled_version=12).reason, "adb_unavailable_for_update")
        self.assertEqual(self.plan(apk_available=False, installed_version=11,
                                   bundled_version=12).reason, "apk_unavailable")

    def test_current_and_unknown_version(self):
        for version in (None, 12, 13):
            self.assertIs(self.plan(tcp_ready=True, installed_version=version,
                                     bundled_version=12).action, ProvisionAction.NONE)
        self.assertIs(self.plan(adb_connected=False, tcp_ready=True).action, ProvisionAction.NONE)

    def test_install_start_connect_and_block(self):
        self.assertIs(self.plan().action, ProvisionAction.CONNECT)
        self.assertIs(self.plan(process_running=False).action, ProvisionAction.START)
        self.assertIs(self.plan(package_installed=False).action, ProvisionAction.INSTALL)
        self.assertIs(self.plan(package_installed=False, installed_version=1,
                                bundled_version=12).action, ProvisionAction.INSTALL)
        self.assertEqual(self.plan(package_installed=False, apk_available=False).reason, "apk_unavailable")
        self.assertEqual(self.plan(adb_connected=False).reason, "adb_unavailable")

    def test_release_digest_is_pinned_and_file_mismatch_rejected(self):
        self.assertEqual((PINNED_AGENT.tag,PINNED_AGENT.version_code),("v2.0",12))
        data = b"test fixture only"
        fixture = replace(PINNED_AGENT, sha256=hashlib.sha256(data).hexdigest(), size_bytes=len(data))
        with TemporaryDirectory() as d:
            path = Path(d)/"fixture.apk"
            path.write_bytes(data)
            verify_local_apk(path, fixture)
            with self.assertRaises(ValueError):
                verify_local_apk(path)
            path.write_bytes(data+b" altered")
            with self.assertRaises(ValueError):
                verify_local_apk(path, fixture)

    def test_reject_invalid_version_types(self):
        for value in (True,-1,"12"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                self.plan(installed_version=value)

if __name__ == "__main__":
    unittest.main()

