//! Bounded CCD calls; no caller in the CLI or the Windows fixture preview.
use super::*;
use std::{mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Devices::Display::*,
    Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS},
    Graphics::Gdi::{
        DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_BOOT,
        DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_PATH,
        DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_SYSTEM,
    },
};

const MAX_MODES: usize = 256;
const MAX_BUFFER_ATTEMPTS: usize = 3;
const FRIENDLY_NAME_FORCED: u32 = 0x2;
const EDID_IDS_VALID: u32 = 0x4;
const FORCED: u32 = DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_BOOT
    | DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_PATH
    | DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY_SYSTEM;

/// Read the active Windows topology twice and reject observed changes. CCD is
/// not transactional; ABA changes and future disconnects are not ruled out.
/// Results carry opaque Windows-reported codes, not normalized EDID evidence.
pub fn query_active_targets() -> Result<Inventory, InventoryError> {
    let start = Instant::now();
    let first = capture()?;
    let second = capture()?;
    if first != second || start.elapsed() > MAX_AGE {
        return Err(InventoryError::TopologyChanged);
    }
    Inventory::from_trusted_capture(start, &second)
}

fn capture() -> Result<Vec<TargetRow>, InventoryError> {
    for _ in 0..MAX_BUFFER_ATTEMPTS {
        let (mut paths, mut modes) = (0, 0);
        // SAFETY: out pointers are distinct, initialized, valid u32 locations.
        let result = unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) };
        if result != ERROR_SUCCESS {
            return Err(InventoryError::BufferSizes(result));
        }
        if paths as usize > MAX_PATHS || modes as usize > MAX_MODES {
            return Err(InventoryError::Capacity);
        }
        // Keep valid non-null backing storage even when a count is zero.
        let mut path_table = vec![DISPLAYCONFIG_PATH_INFO::default(); (paths as usize).max(1)];
        let mut mode_table = vec![DISPLAYCONFIG_MODE_INFO::default(); (modes as usize).max(1)];
        let (path_capacity, mode_capacity) = (paths, modes);
        // SAFETY: both arrays are initialized and hold at least the advertised
        // number of elements. NULL is required for non-database queries.
        let result = unsafe {
            QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path_table.as_mut_ptr(),
                &mut modes, mode_table.as_mut_ptr(), null_mut())
        };
        match result {
            ERROR_INSUFFICIENT_BUFFER => continue,
            ERROR_SUCCESS => {}
            code => return Err(InventoryError::QueryPaths(code)),
        }
        if paths > path_capacity || modes > mode_capacity {
            return Err(InventoryError::Capacity);
        }
        let mut rows = path_table[..paths as usize].iter().map(map_path)
            .collect::<Result<Vec<_>, _>>()?;
        rows.sort_unstable_by_key(|row| row.key);
        return Ok(rows);
    }
    Err(InventoryError::TopologyChanged)
}

fn map_path(path: &DISPLAYCONFIG_PATH_INFO) -> Result<TargetRow, InventoryError> {
    let target = &path.targetInfo;
    let mut row = TargetRow {
        key: TargetKey {
            adapter_high: target.adapterId.HighPart,
            adapter_low: target.adapterId.LowPart,
            id: target.id,
        },
        active: path.flags & DISPLAYCONFIG_PATH_ACTIVE != 0,
        available: target.targetAvailable != 0,
        forced: target.statusFlags & FORCED != 0,
        codes: None,
    };
    if !row.active || !row.available || row.forced {
        return Ok(row);
    }
    let mut packet = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    packet.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    packet.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    packet.header.adapterId = target.adapterId;
    packet.header.id = target.id;
    // SAFETY: the C-layout packet starts with its header. A raw pointer derived
    // from the entire writable packet permits writes to the full advertised size.
    let result = unsafe { DisplayConfigGetDeviceInfo((&raw mut packet).cast()) };
    if result != ERROR_SUCCESS as i32 {
        return Err(InventoryError::TargetName(result));
    }
    if packet.header.r#type != DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME
        || packet.header.size != size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32
        || packet.header.adapterId.HighPart != row.key.adapter_high
        || packet.header.adapterId.LowPart != row.key.adapter_low
        || packet.header.id != row.key.id
    {
        return Err(InventoryError::TopologyChanged);
    }
    // SAFETY: value is a u32 occupying exactly the SDK bitfield storage.
    let flags = unsafe { packet.flags.Anonymous.value };
    row.forced = flags & FRIENDLY_NAME_FORCED != 0;
    if !row.forced && flags & EDID_IDS_VALID != 0 {
        row.codes = Some(Codes::WindowsReported {
            manufacturer: packet.edidManufactureId,
            product: packet.edidProductCodeId,
        });
    }
    Ok(row)
}
