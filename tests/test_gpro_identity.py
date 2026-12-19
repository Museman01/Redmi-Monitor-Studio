from dataclasses import replace
from datetime import datetime, timezone
import unittest

from redmi_monitor import gpro_identity as ident


DATE = datetime(2026, 12, 18, tzinfo=timezone.utc)
SESSION = ident.SessionIdentity("192.0.2.12", 8765, "agent-example")


def raw_edid(product):
    block = bytearray(128)
    block[:8] = bytes.fromhex("00 ff ff ff ff ff ff 00")
    block[8:10] = bytes.fromhex("61 a9")
    block[10:12] = product.to_bytes(2, "little")
    block[57] = 0xFC
    block[59:70] = b"Mi Monitor\n"
    block[127] = (-sum(block)) % 256
    return bytes(block)


def attrs(**product):
    return {"ProductAttributes": product}


class IdentityTests(unittest.TestCase):
    def test_revision_vectors(self):
        for raw, identifier, model in ((0x3009, "XMI3009", ident.G_PRO_27U_2026),
                                       (0x27B3, "XMI27B3", ident.G_PRO_27U)):
            with self.subTest(raw=raw):
                parsed = ident.parse_edid_identity(raw_edid=raw_edid(raw), display_uuid="u")
                self.assertEqual(ident.resolve_model(parsed),
                                 ident.ModelResolution(ident.ResolutionKind.IDENTIFIED, model, identifier))
                self.assertEqual(parsed.product_name, "Mi Monitor")
                self.assertEqual(parsed.edid_uuid, "u")

    def test_raw_wins_only_for_identity_keys(self):
        parsed = ident.parse_edid_identity(attrs(ManufacturerID="DEL", ProductID=0x3009,
                                                 ProductName=" attribute-name "),
                                           raw_edid=raw_edid(0x27B3))
        self.assertEqual(parsed.identifier, "XMI27B3")
        self.assertEqual(parsed.product_name, "attribute-name")

    def test_attribute_fallbacks(self):
        for meta in (attrs(ManufacturerID=" xmi ", ProductID="12297"),
                     attrs(ManufacturerID="61-a9-00", ProductID=12297),
                     attrs(LegacyManufacturerID=0x61A9, ProductID=12297),
                     attrs(ManufacturerName="xmi", ProductID=12297)):
            with self.subTest(meta=meta):
                self.assertEqual(ident.parse_edid_identity(meta).identifier, "XMI3009")
        self.assertEqual(ident.parse_edid_identity(attrs(ProductID=0x3009),
                                                  raw_edid=raw_edid(0x27B3)[:10]).identifier, "XMI3009")

    def test_known_unknown_and_unavailable(self):
        unknown = ident.parse_edid_identity(raw_edid=raw_edid(0x1234))
        self.assertEqual(ident.resolve_model(unknown),
                         ident.ModelResolution(ident.ResolutionKind.UNKNOWN, identifier="XMI1234"))
        self.assertIsNone(ident.parse_edid_identity())
        self.assertEqual(ident.resolve_model(None).kind, ident.ResolutionKind.UNAVAILABLE)
        self.assertIsNone(ident.MonitorIdentityProfile.from_edid(None, verified_at=DATE))

    def test_name_and_half_id_do_not_identify(self):
        for product in (attrs(ProductName="G Pro 27U 2026"), attrs(ManufacturerID="XMI"),
                        attrs(ProductID=0x3009), attrs(ProductName="Mi Monitor")):
            with self.subTest(product=product):
                self.assertEqual(ident.resolve_model(ident.parse_edid_identity(product)).kind,
                                 ident.ResolutionKind.UNKNOWN)
        self.assertFalse(ident.G_PRO_32U_2026.is_identified)
        self.assertNotIn(ident.G_PRO_32U_2026, ident.MATCHED_MODELS)

    def test_strict_token_and_product(self):
        self.assertEqual(ident.normalize_edid_identifier(" xmi27b3 "), "XMI27B3")
        for malformed in ("XMI 3009", "XMI300Ꝺ", "XMI3009.extra", "XMß3009", 123):
            self.assertIsNone(ident.normalize_edid_identifier(malformed))
        for malformed in (True, 0x10000, -1, "0x3009", "12_297", "1" * 5000):
            self.assertIsNone(ident.edid_identifier("XMI", malformed))
            self.assertIsNone(ident.parse_edid_identity(attrs(ProductID=malformed)))

    def test_external_filter_and_ambiguity(self):
        known = ident.parse_edid_identity(raw_edid=raw_edid(0x3009))
        older = ident.parse_edid_identity(raw_edid=raw_edid(0x27B3))
        dell = ident.parse_edid_identity(attrs(ManufacturerID="DEL", ProductID=0x3009))
        snap = ident.EDIDSnapshot
        self.assertIs(ident.select_external_xiaomi((snap(known, True), snap(older, False), snap(dell, False))),
                      older)
        self.assertIsNone(ident.select_external_xiaomi((snap(known, False), snap(older, False))))
        self.assertIsNone(ident.select_external_xiaomi((snap(known, True), snap(dell, False))))

    def test_profile_uses_registry_and_checks_internal_consistency(self):
        profile = ident.MonitorIdentityProfile.from_edid(
            ident.parse_edid_identity(raw_edid=raw_edid(0x3009)), verified_at=DATE)
        self.assertEqual(replace(profile, display_name="bad").safe_display_name, "G Pro 27U 2026")
        for mismatch in (replace(profile, edid_identifier="XMI27B3"),
                         replace(profile, model_id="Future Model"),
                         replace(profile, model_id="G Pro 32U 2026", edid_identifier=None)):
            with self.subTest(mismatch=mismatch):
                self.assertEqual(mismatch.safe_display_name, "MiMonitor")
                self.assertIsNone(ident.trusted_cached_profile(mismatch, saved=SESSION, authenticated=SESSION))

    def test_runtime_cache_requires_endpoint_and_device(self):
        profile = ident.MonitorIdentityProfile.from_edid(
            ident.parse_edid_identity(raw_edid=raw_edid(0x3009)), verified_at=DATE)
        self.assertIs(ident.trusted_cached_profile(profile, saved=SESSION, authenticated=SESSION), profile)
        for current in (None, replace(SESSION, device_id="imposter"), replace(SESSION, port=2345),
                        replace(SESSION, host="192.0.2.13")):
            self.assertIsNone(ident.trusted_cached_profile(profile, saved=SESSION, authenticated=current))
        no_id = replace(SESSION, device_id="")
        self.assertIsNone(ident.trusted_cached_profile(profile, saved=no_id, authenticated=no_id))
        self.assertIsNone(ident.trusted_cached_profile(profile, saved=None, authenticated=SESSION))

    def test_unavailable_preserves_trusted_cache_unknown_replaces_it(self):
        profile = ident.MonitorIdentityProfile.from_edid(
            ident.parse_edid_identity(raw_edid=raw_edid(0x3009)), verified_at=DATE)
        self.assertIs(ident.refresh_cached_profile(profile, None, saved=SESSION,
                                                  authenticated=SESSION, verified_at=DATE), profile)
        unknown = ident.parse_edid_identity(raw_edid=raw_edid(0x1234))
        newer = ident.refresh_cached_profile(profile, unknown, saved=SESSION,
                                             authenticated=SESSION, verified_at=DATE)
        self.assertEqual(newer.edid_identifier, "XMI1234")
        self.assertEqual(newer.safe_display_name, "MiMonitor")
        self.assertIsNone(ident.refresh_cached_profile(profile, unknown, saved=SESSION,
                                                      authenticated=None, verified_at=DATE))


if __name__ == "__main__":
    unittest.main()
