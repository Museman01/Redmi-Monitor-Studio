//! Classification of explicitly selected saved EDID files, never live identity.
//!
//! Registry IDs mirror redmi_monitor/gpro_identity.py (GProCopilot v1.0.6,
//! upstream 6786a876f9ee5fbd31fbb037bb026ab93da6ca9d, MIT;
//! see docs/GPROCOPILOT_IDENTITY_LICENSE.txt).
use std::{io, path::Path};

// Preserve the path predicate previously exported alongside the EDID reader.
pub use crate::local_file::is_explicit_local_path;

const BLOCK: usize = 128;
const MAX_EDID: usize = 256 * BLOCK;
const HEADER: [u8; 8] = [0, 255, 255, 255, 255, 255, 255, 0];
const INVALID_EDID: &str = "saved binary EDID has invalid header, block count or checksum";
const INVALID_VENDOR: &str = "saved EDID does not contain a valid vendor/product identifier";
pub const CLASSIFICATION_FAILURE: &str = "Could not classify the selected binary EDID.";

#[derive(Debug, PartialEq, Eq)]
pub struct Classification {
    identifier: String,
    model: Option<&'static str>,
    qualification: &'static str,
}

impl Classification {
    /// The only interpolated values are validated ASCII identifiers or fixed registry strings.
    pub fn to_json(&self) -> String {
        let model = self.model.map_or("null".into(), |name| format!("\"{name}\""));
        format!(
            "{{\"edid_identifier\": \"{}\", \"firmware_verified\": false, \"input\": \"saved_binary_edid\", \"live_identity_verified\": false, \"qualification\": \"{}\", \"registry_model\": {}, \"write_compatibility_verified\": false}}",
            self.identifier, self.qualification, model
        )
    }
}

pub fn classify(raw: &[u8]) -> Result<Classification, &'static str> {
    if !(BLOCK..=MAX_EDID).contains(&raw.len())
        || !raw.starts_with(&HEADER)
        || raw.len() != (1 + usize::from(raw[126])) * BLOCK
        || raw.chunks_exact(BLOCK).any(|block| {
            block.iter().copied().fold(0_u8, u8::wrapping_add) != 0
        })
    {
        return Err(INVALID_EDID);
    }
    let pnp = u16::from_be_bytes([raw[8], raw[9]]);
    let mut identifier = String::with_capacity(7);
    for shift in [10, 5, 0] {
        let code = ((pnp >> shift) & 31) as u8;
        if !(1..=26).contains(&code) {
            return Err(INVALID_VENDOR);
        }
        identifier.push(char::from(b'@' + code));
    }
    let product = u16::from_le_bytes([raw[10], raw[11]]);
    use std::fmt::Write as _;
    write!(&mut identifier, "{product:04X}").expect("formatting a String cannot fail");
    let (model, qualification) = match identifier.as_str() {
        "XMI3009" => (Some("G Pro 27U 2026"), "reference_model_only"),
        "XMI27B3" => (Some("G Pro 27U"), "older_model_read_only"),
        _ => (None, "unrecognized"),
    };
    Ok(Classification { identifier, model, qualification })
}

/// Read only the selected saved EDID; reject non-regular or oversized inputs.
pub fn read_saved(path: &Path) -> io::Result<Vec<u8>> {
    crate::local_file::read_regular(path, BLOCK, MAX_EDID)
}
