from dataclasses import replace
from hashlib import sha256
import json
import unittest

from redmi_monitor import gpro_update_manifest as m


BASE = "https://github.com" + m.RELEASE_URL_PREFIX


def payload(**overrides):
    return json.dumps({
        "schema_version": 1, "tag_name": "v1.0.6", "version": "1.0.6",
        "title": "GPro Copilot 1.0.6", "body": "## 更新\n原文",
        "html_url": BASE + "tag/v1.0.6", "download_url": BASE + "download/v1.0.6/app.dmg",
        "sha256": "AB" * 32, **overrides,
    }).encode()


class ManifestTests(unittest.TestCase):
    def test_static_single_payload(self):
        release = m.parse_manifest(payload())
        self.assertEqual(release.version, "1.0.6")
        self.assertTrue(release.download_url.endswith("/app.dmg"))
        self.assertEqual(release.body, "## 更新\n原文")
        self.assertEqual(release.sha256, "ab" * 32)
        self.assertTrue(m.asset_metadata_eligible(release))

    def test_optional_hash_not_eligible_for_verified_asset(self):
        for no_hash in (payload(sha256=None), json.dumps({
                k: v for k, v in json.loads(payload()).items() if k != "sha256"})):
            release = m.parse_manifest(no_hash)
            self.assertIsNone(release.sha256)
            self.assertFalse(m.asset_metadata_eligible(release))
            self.assertIs(m.check_asset_digest(release.sha256, ()), m.DigestResult.MISSING)

    def test_reject_invalid_response_shapes_and_hash(self):
        for value in (b"broken", b"[]", payload(schema_version=2), payload(schema_version=True),
                      payload(schema_version=1.0), payload(title=" "), payload(body=None),
                      payload(sha256="invalid"), payload(sha256="a" * 63 + "é"),
                      payload(sha256=123), b'{"schema_version":1,"schema_version":1}'):
            with self.subTest(value=value):
                with self.assertRaises(m.ManifestError) as caught:
                    m.parse_manifest(value)
                self.assertIs(caught.exception.reason, m.ManifestReason.DECODING_FAILED)

    def test_asset_url_exact_origin_and_traversal_guards(self):
        good = [BASE + "download/v1/app.dmg", BASE.replace(".com/", ".com:443/") + "tag/v1"]
        self.assertTrue(all(map(m.is_safe_release_url, good)))
        for url in (BASE.replace("https", "http"), BASE.replace("github.com", "example.invalid"),
                    BASE.replace("github.com", "github.com:444"), BASE.replace("github.com", "someone@github.com"),
                    BASE.replace("silence1422", "another-owner"), BASE[:-1], BASE + "../elsewhere",
                    BASE + "%2e%2e/elsewhere", BASE + "%252e%252e/elsewhere", BASE + "bad\\file",
                    BASE + "%5cfile", "\n" + BASE, BASE[:-1] + "-lookalike/"):
            with self.subTest(url=url):
                self.assertFalse(m.is_safe_release_url(url))
                with self.assertRaises(m.ManifestError):
                    m.parse_manifest(payload(download_url=url))
                with self.assertRaises(m.ManifestError):
                    m.parse_manifest(payload(html_url=url))

    def test_normalized_version_and_prerelease(self):
        self.assertEqual(m.parse_manifest(payload(version="01.000.006", tag_name="V1.0.6.0")).version, "1.0.6")
        self.assertIsNone(m.parse_manifest(payload(version="1.0.7-rc1", tag_name="v1.0.7-RC1")))
        for version in ("1.0.7", "1.0.6+", "version 1"):
            with self.assertRaises(m.ManifestError) as caught:
                m.parse_manifest(payload(version=version))
            self.assertIs(caught.exception.reason, m.ManifestReason.INVALID_VERSION)
            self.assertEqual(caught.exception.tag, "v1.0.6")

    def test_hash_chunks_case_mismatch_and_empty(self):
        expected = sha256(b"synthetic asset").hexdigest()
        self.assertIs(m.check_asset_digest(expected.upper(), [b"synthetic ", b"", b"asset"]),
                      m.DigestResult.VERIFIED)
        self.assertIs(m.check_asset_digest(expected, [b"changed"]), m.DigestResult.MISMATCH)
        self.assertIs(m.check_asset_digest("", [b"synthetic"]), m.DigestResult.INVALID)
        self.assertIs(m.check_asset_digest(sha256(b"").hexdigest(), []), m.DigestResult.VERIFIED)

    def test_untrusted_manual_candidate_does_not_bypass_metadata_guard(self):
        release = m.parse_manifest(payload())
        self.assertFalse(m.asset_metadata_eligible(replace(release, download_url="https://example.invalid/")))
        args = dict(app_entries=1, is_directory=True, is_symlink=False, plist_is_inside=True,
                    actual_id="test.example.gpro", installed_id="test.example.gpro",
                    actual_version="v1.0.6.0", manifest=release)
        self.assertTrue(m.bundle_metadata_matches(**args))
        for changes in ({"app_entries": 2}, {"is_directory": False}, {"is_symlink": True},
                        {"plist_is_inside": False}, {"actual_id": "test.example.other"},
                        {"installed_id": None}, {"actual_version": "1.0.5"}):
            self.assertFalse(m.bundle_metadata_matches(**{**args, **changes}))


if __name__ == "__main__":
    unittest.main()
