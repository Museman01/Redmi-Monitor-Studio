#![cfg(feature = "windows-display-inventory")]

use redmi_wire_core::windows_display_inventory::{
    Codes, Comparison, Inventory, InventoryError, TargetKey, TargetRow, MAX_PATHS,
};
use std::time::{Duration, Instant};

const XMI3009: [u8; 4] = [0x61, 0xa9, 0x09, 0x30];

fn edid(codes: [u8; 4]) -> [u8; 128] {
    let mut bytes = [0; 128];
    bytes[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    bytes[8..12].copy_from_slice(&codes);
    bytes[127] = 0u8.wrapping_sub(bytes.iter().copied().fold(0u8, u8::wrapping_add));
    bytes
}

fn row() -> TargetRow {
    TargetRow {
        key: TargetKey { adapter_high: -2, adapter_low: 1, id: 6 },
        active: true,
        available: true,
        forced: false,
        codes: Some(Codes::NormalizedEdid(XMI3009)),
    }
}

#[test]
fn exact_normalized_pair_only_qualifies_as_a_model_code_match() {
    let now = Instant::now();
    let snapshot = Inventory::from_trusted_capture(now, &[row()]).unwrap();
    let saved = edid(XMI3009);
    let Comparison::VendorProductMatchOnly(classified) = snapshot.compare_saved_edid(now, &saved)
    else { panic!("expected only a vendor/product match") };
    assert!(classified.to_json().contains("\"edid_identifier\": \"XMI3009\""));
    assert!(classified.to_json().contains("\"live_identity_verified\": false"));
    assert!(classified.to_json().contains("\"write_compatibility_verified\": false"));

    let mismatch = edid([0x61, 0xa9, 0xb3, 0x27]);
    assert_eq!(snapshot.compare_saved_edid(now, &mismatch), Comparison::VendorProductMismatch);
    assert_eq!(snapshot.compare_saved_edid(now, &saved[..127]), Comparison::InvalidSavedEdid);
}

#[test]
fn no_selection_when_missing_ambiguous_or_unavailable() {
    let now = Instant::now();
    let check = |rows: &[TargetRow]| Inventory::from_trusted_capture(now, rows).unwrap()
        .compare_saved_edid(now, &edid(XMI3009));
    assert_eq!(check(&[]), Comparison::Missing);
    assert_eq!(check(&[row(), row()]), Comparison::Ambiguous);
    let other = TargetRow { key: TargetKey { id: 88, ..row().key }, codes: None, ..row() };
    assert_eq!(check(&[row(), other]), Comparison::Ambiguous);
    for unavailable in [
        TargetRow { active: false, ..row() },
        TargetRow { available: false, ..row() },
        TargetRow { forced: true, ..row() },
    ] {
        assert_eq!(check(&[unavailable]), Comparison::Unavailable);
        assert_eq!(check(&[row(), unavailable]), Comparison::Ambiguous);
    }
    assert_eq!(Inventory::from_trusted_capture(now, &[row(); MAX_PATHS + 1]), Err(InventoryError::Capacity));
}

#[test]
fn no_guessing_raw_byte_order_and_no_stale_capture_reuse() {
    let now = Instant::now();
    let saved = edid(XMI3009);
    for codes in [None, Some(Codes::WindowsReported { manufacturer: 0x61a9, product: 0x3009 })] {
        let snapshot = Inventory::from_trusted_capture(now, &[TargetRow { codes, ..row() }]).unwrap();
        assert_eq!(snapshot.compare_saved_edid(now, &saved), Comparison::UntrustedCodes);
    }
    let stale = Inventory::from_trusted_capture(now, &[row()]).unwrap();
    assert_eq!(stale.compare_saved_edid(now + Duration::from_millis(1001), &saved), Comparison::Stale);
    let future = Inventory::from_trusted_capture(now + Duration::from_millis(1), &[row()]).unwrap();
    assert_eq!(future.compare_saved_edid(now, &saved), Comparison::Stale);
}
