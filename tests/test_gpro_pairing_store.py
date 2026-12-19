"""Synthetic in-memory pairing metadata/vault fixtures; no real credentials or I/O."""
import json
import unittest

from redmi_monitor.gpro_pairing_store import (
    Endpoint, ForgetResult, PairingError, PairingIndex, PairingRecord, PairingStore,
    SessionEvidence, encode_index,
)
from redmi_monitor.gprocopilot import Credentials


A = Endpoint("fixture-a.invalid.", 39876)
B = Endpoint("fixture-b.invalid", 39876)
MOVED = Endpoint("fixture-a-new.invalid", 39876)
FIRST = Credentials("a" * 32, "0" * 64)
ROTATED = Credentials("a" * 32, "1" * 64)
SECOND = Credentials("b" * 32, "2" * 64)


def evidence(endpoint, creds, generation=1, authenticated=True):
    return SessionEvidence(endpoint, creds.device_id, generation, authenticated)


class MemoryMetadata:
    def __init__(self):
        self.data = None
        self.refuse = False

    def load(self):
        return self.data

    def compare_and_set(self, expected, replacement):
        if self.refuse or self.data != expected:
            return False
        self.data = replacement
        return True


class MemoryVault:
    def __init__(self):
        self.secret = {}
        self.next = 0
        self.fail_delete = set()
        self.read_hook = None
        self.lookups = []

    def create(self, credentials):
        self.next += 1
        ref = f"fixture-ref-{self.next}"
        self.secret[ref] = credentials
        return ref

    def load(self, reference):
        self.lookups.append(reference)
        result = self.secret.get(reference)
        if self.read_hook is not None:
            self.read_hook()
        return result

    def delete(self, reference):
        if reference in self.fail_delete:
            raise OSError("simulated deletion failure")
        self.secret.pop(reference, None)


class PairingStoreTests(unittest.TestCase):
    def setUp(self):
        self.metadata = MemoryMetadata()
        self.vault = MemoryVault()
        self.store = PairingStore(self.metadata, self.vault)

    def pair(self, endpoint=A, creds=FIRST):
        return self.store.pair(endpoint, creds, evidence(endpoint, creds))

    def test_metadata_and_reopened_store_use_opaque_refs_only(self):
        one = self.pair()
        self.store.select(FIRST.device_id)
        raw = self.metadata.data
        for secret in (FIRST.token, ROTATED.token, SECOND.token):
            self.assertNotIn(secret, raw)
        self.assertNotIn("token", raw)
        self.assertNotIn("authenticated", raw)
        self.assertNotIn("generation", raw)
        reopened = PairingStore(self.metadata, self.vault)
        self.assertEqual(reopened.selected(), one)
        self.assertEqual(reopened.credentials_for(A, expected_device_id=FIRST.device_id), FIRST)

    def test_endpoint_and_device_proof_required_before_vault_interaction(self):
        for proof in (evidence(A, FIRST, authenticated=False), evidence(B, FIRST),
                      evidence(A, SECOND), evidence(A, FIRST, generation=0),
                      evidence(A, FIRST, generation=True)):
            with self.assertRaisesRegex(PairingError, "evidence"):
                self.store.pair(A, FIRST, proof)
        self.assertEqual(self.vault.secret, {})
        self.assertIsNone(self.metadata.data)

    def test_target_mismatch_blocks_credential_lookup(self):
        self.pair()
        for endpoint, expected in ((B, FIRST.device_id), (A, SECOND.device_id)):
            with self.assertRaisesRegex(PairingError, "does not match"):
                self.store.credentials_for(endpoint, expected_device_id=expected)
        self.assertEqual(self.vault.lookups, [])

    def test_rebind_is_explicit_freshly_authenticated_and_does_not_move_other_pairing(self):
        old = self.pair()
        second = self.pair(B, SECOND)
        self.store.select(FIRST.device_id)
        with self.assertRaisesRegex(PairingError, "rebind required"):
            self.pair(MOVED, ROTATED)
        for flag, proof in ((False, evidence(MOVED, ROTATED)), (True, evidence(A, ROTATED))):
            with self.assertRaises(PairingError):
                self.store.rebind(old_endpoint=A, new_endpoint=MOVED, credentials=ROTATED,
                                  proof=proof, explicit_confirmation=flag)
        with self.assertRaisesRegex(PairingError, "another device"):
            self.store.rebind(old_endpoint=A, new_endpoint=B, credentials=ROTATED,
                              proof=evidence(B, ROTATED), explicit_confirmation=True)
        moved = self.store.rebind(old_endpoint=A, new_endpoint=MOVED, credentials=ROTATED,
                                  proof=evidence(MOVED, ROTATED, generation=2),
                                  explicit_confirmation=True)
        self.assertEqual(self.store.selected(), moved)
        self.assertNotIn(old.credential_ref, self.vault.secret)
        self.assertEqual(self.store.credentials_for(MOVED, expected_device_id=FIRST.device_id), ROTATED)
        with self.assertRaises(PairingError):
            self.store.credentials_for(A, expected_device_id=FIRST.device_id)
        self.assertIn(second, self.store.index().pairings)
        self.assertEqual(self.store.credentials_for(B, expected_device_id=SECOND.device_id), SECOND)

    def test_forget_clears_only_exact_binding_selection_and_secret(self):
        one = self.pair()
        two = self.pair(B, SECOND)
        self.store.select(SECOND.device_id)
        with self.assertRaises(PairingError):
            self.store.forget(B, expected_device_id=FIRST.device_id)
        self.assertEqual(self.store.forget(A, expected_device_id=FIRST.device_id), ForgetResult(True))
        self.assertEqual(self.store.selected(), two)
        self.assertNotIn(one.credential_ref, self.vault.secret)
        self.assertEqual(self.vault.secret[two.credential_ref], SECOND)
        self.assertEqual(self.store.forget(A, expected_device_id=FIRST.device_id), ForgetResult(False))
        self.assertEqual(self.store.forget(B, expected_device_id=SECOND.device_id), ForgetResult(True))
        self.assertIsNone(self.store.selected())
        self.assertEqual(self.store.index().pairings, ())

    def test_vault_delete_failure_does_not_restore_forgotten_binding(self):
        one = self.pair()
        two = self.pair(B, SECOND)
        self.vault.fail_delete.add(one.credential_ref)
        forgotten = self.store.forget(A, expected_device_id=FIRST.device_id)
        self.assertEqual(forgotten, ForgetResult(True, True))
        self.assertEqual(self.store.index().retired, (one.credential_ref,))
        with self.assertRaises(PairingError):
            self.store.credentials_for(A, expected_device_id=FIRST.device_id)
        self.vault.fail_delete.clear()
        self.assertEqual(self.store.retry_cleanup(), ())
        self.assertNotIn(one.credential_ref, self.vault.secret)
        self.assertEqual(self.vault.secret[two.credential_ref], SECOND)

    def test_failed_metadata_commit_rolls_back_only_new_vault_reference(self):
        one = self.pair()
        self.metadata.refuse = True
        with self.assertRaisesRegex(PairingError, "index changed"):
            self.pair(B, SECOND)
        self.assertEqual(self.vault.secret, {one.credential_ref: FIRST})
        self.assertEqual(self.store.index().pairings, (one,))
        with self.assertRaisesRegex(PairingError, "index changed"):
            self.store.forget(A, expected_device_id=FIRST.device_id)
        self.assertEqual(self.vault.secret, {one.credential_ref: FIRST})

    def test_vault_identity_mismatch_and_concurrent_rebinding_are_fail_closed(self):
        one = self.pair()
        self.vault.secret[one.credential_ref] = SECOND
        with self.assertRaisesRegex(PairingError, "missing or invalid"):
            self.store.credentials_for(A, expected_device_id=FIRST.device_id)
        self.vault.secret[one.credential_ref] = FIRST
        concurrent = PairingStore(self.metadata, self.vault)
        self.vault.read_hook = lambda: concurrent.forget(A, expected_device_id=FIRST.device_id)
        with self.assertRaisesRegex(PairingError, "index changed"):
            self.store.credentials_for(A, expected_device_id=FIRST.device_id)

    def test_malformed_metadata_is_not_overwritten_or_used_to_delete_unrelated_ref(self):
        one = self.pair()
        data = json.loads(self.metadata.data)
        data["retired"] = [one.credential_ref]
        corrupt = json.dumps(data)
        self.metadata.data = corrupt
        for action in (self.store.retry_cleanup, self.store.index, lambda: self.pair(B, SECOND)):
            with self.assertRaisesRegex(PairingError, "invalid pairing metadata"):
                action()
        self.assertEqual(self.metadata.data, corrupt)
        self.assertEqual(self.vault.secret[one.credential_ref], FIRST)

    def test_explicit_rotation_keeps_selected_target_and_removes_old_ref(self):
        old = self.pair()
        self.store.select(FIRST.device_id)
        with self.assertRaisesRegex(PairingError, "explicit replacement"):
            self.pair(A, ROTATED)
        rotated = self.store.pair(A, ROTATED, evidence(A, ROTATED, generation=2), replace_token=True)
        self.assertEqual(self.store.selected(), rotated)
        self.assertNotIn(old.credential_ref, self.vault.secret)

    def test_endpoint_normalization_rejects_schemes_userinfo_and_ambiguous_addresses(self):
        self.assertEqual(A, Endpoint("FIXTURE-A.INVALID", 39876))
        self.assertEqual(Endpoint("2001:0DB8::01", 39876).host, "2001:db8::1")
        for host in ("", "x/y", "http://fixture.invalid", "user@fixture.invalid",
                     "127.0.0.01", "ffff::1%eth0", "\nfixture.invalid", "a..invalid"):
            with self.assertRaises(PairingError):
                Endpoint(host, 39876)

    def test_manually_constructed_index_cannot_serialize_secret_in_ref(self):
        with self.assertRaisesRegex(PairingError, "invalid pairing metadata"):
            encode_index(PairingIndex(pairings=(PairingRecord(A, FIRST.device_id, FIRST.token),)))

    def test_other_vault_operations_do_not_retry_unrelated_retirement(self):
        one = self.pair()
        self.vault.fail_delete.add(one.credential_ref)
        self.assertTrue(self.store.forget(A, expected_device_id=FIRST.device_id).cleanup_pending)
        self.vault.fail_delete.clear()
        two = self.pair(B, SECOND)
        self.assertIn(one.credential_ref, self.vault.secret)
        self.assertTrue(self.store.forget(B, expected_device_id=SECOND.device_id).removed)
        self.assertNotIn(two.credential_ref, self.vault.secret)
        self.assertIn(one.credential_ref, self.vault.secret)
        self.assertEqual(self.store.retry_cleanup(), ())
        self.assertNotIn(one.credential_ref, self.vault.secret)
