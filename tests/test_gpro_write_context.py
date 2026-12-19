import unittest
from dataclasses import replace
from redmi_monitor.gpro_codec import InputSource
from redmi_monitor.gpro_write_context import (
    WriteTarget,WriteSelection,WriteLease,authorize,eligibility,
)
TARGET=WriteTarget("fixture","XMI3009","1.0.1.33",5,InputSource.DP,False,True,True,True)
SELECTION=WriteSelection(TARGET,"apply-profile","b"*64)

class WriteContextTests(unittest.TestCase):
    def lease(self,selection=SELECTION,*,confirmed=True):
        return WriteLease(authorize(selection,explicit_confirmation=confirmed,now=10,
                                    deadline=20,require_signal=True),require_signal=True)
    def test_exact_single_use_and_stale_context(self):
        x=self.lease()
        x.begin(SELECTION,11)
        x.recheck(SELECTION,12)
        with self.assertRaisesRegex(ValueError,"already_used"):
            x.begin(SELECTION,13)
        moved=replace(SELECTION,target=replace(TARGET,source=InputSource.HDMI1))
        with self.assertRaisesRegex(ValueError,"target_changed"):
            x.recheck(moved,14)
        with self.assertRaisesRegex(ValueError,"revoked"):
            x.recheck(SELECTION,15)
    def test_expired_or_changed_plan_not_usable(self):
        with self.assertRaisesRegex(ValueError,"expired"):
            self.lease().begin(SELECTION,20)
        other=replace(SELECTION,plan_digest="c"*64)
        with self.assertRaisesRegex(ValueError,"target_changed"):
            self.lease().begin(other,11)
    def test_only_validated_2026_firmware_is_eligible(self):
        for r,reason in (({"edid":"XMI27B3"},"read_only_target"),
                         ({"firmware":"1.0.1.34"},"read_only_target"),
                         ({"signal_hdr":None},"unknown_signal"),
                         ({"identity_verified":False},"identity_unverified"),
                         ({"connected":False},"disconnected")):
            with self.subTest(r=r):
                self.assertEqual(eligibility(replace(TARGET,**r),require_signal=True),reason)
    def test_unconfirmed_and_bad_digest_rejected(self):
        with self.assertRaisesRegex(ValueError,"explicit_confirmation"):
            self.lease(confirmed=False)
        with self.assertRaisesRegex(ValueError,"fingerprint"):
            self.lease(replace(SELECTION,plan_digest="not-a-digest"))


    def test_generation_and_identity_must_be_typed_proven_values(self):
        for value in (0, -1, True, None):
            self.assertEqual(eligibility(replace(TARGET, session_generation=value),
                                         require_signal=True), "unknown_session")
        self.assertEqual(eligibility(replace(TARGET, identity_verified=1),
                                     require_signal=True), "identity_unverified")
        self.assertEqual(eligibility(replace(TARGET, edid=None),
                                     require_signal=True), "read_only_target")

    def test_signal_requirement_cannot_be_downgraded_after_user_confirmation(self):
        approval = authorize(SELECTION, explicit_confirmation=True, now=1, deadline=5,
                             require_signal=True)
        with self.assertRaisesRegex(ValueError, "signal_policy_changed"):
            WriteLease(approval, require_signal=False)
        with self.assertRaisesRegex(ValueError, "invalid_confirmation_window"):
            authorize(SELECTION, explicit_confirmation=True, now=True, deadline=5,
                      require_signal=True)
