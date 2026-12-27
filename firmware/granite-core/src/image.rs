//! What an application image says about itself, read from its first
//! bytes, and what an OTA slot is in.
//!
//! The ESP-IDF app descriptor carries a version and the ELF hash, but the
//! version is the crate version and stays the same for many builds. So
//! the firmware links a [`build_tag`] (commit and build time) into the
//! section ESP-IDF keeps for custom data right behind the descriptor,
//! which puts it at a fixed offset: the running image can read it from
//! the *other* slot with one short flash read. An image from before the
//! tag has none, and then `commit` and `built` are `None`.

use serde::{Deserialize, Serialize};

/// `esp_image_header_t` + `esp_image_segment_header_t`.
const DESC_AT: usize = 24 + 8;
/// `sizeof(esp_app_desc_t)`.
const DESC_LEN: usize = 256;
/// `ESP_APP_DESC_MAGIC_WORD`.
const DESC_MAGIC: u32 = 0xABCD_5432;
/// Offsets of the fields in `esp_app_desc_t`.
const VERSION_AT: usize = 16;
const VERSION_LEN: usize = 32;
const SHA_AT: usize = 144;
/// Bytes of the ELF hash shown, as `key_id` does: 16 hex digits.
const SHA_SHOWN: usize = 8;

const TAG_MAGIC: &[u8; 8] = b"GRANBLD1";
const TAG_FIELD: usize = 24;

/// Length of a [`build_tag`].
pub const BUILD_TAG_LEN: usize = 8 + 2 * TAG_FIELD;
/// How much of the start of a slot [`parse_header`] needs.
pub const HEADER_LEN: usize = DESC_AT + DESC_LEN + BUILD_TAG_LEN;

/// What an OTA slot is in. The image that is executing is always
/// `Running`; its own validation state is `OtaStatus::state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotState {
    /// This image is executing.
    Running,
    /// Proved itself earlier: the image a rollback goes to.
    Valid,
    /// Written, and boots at the next restart.
    New,
    /// Booted, not confirmed.
    PendingVerify,
    /// Failed its probation or was rolled back.
    Invalid,
    /// Reset before it confirmed itself.
    Aborted,
    /// Holds an image that the OTA records say nothing about: flashed
    /// over USB, or an upload that did not finish.
    #[default]
    Unknown,
    /// No application image.
    Empty,
}

/// What an image says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImageInfo {
    /// App descriptor version (the crate version).
    pub version: String,
    /// Commit it was built from.
    pub commit: Option<String>,
    /// Build time, ISO 8601 UTC.
    pub built: Option<String>,
    /// First 16 hex digits of the ELF SHA-256.
    pub image: String,
}

const fn put(mut out: [u8; BUILD_TAG_LEN], at: usize, s: &str) -> [u8; BUILD_TAG_LEN] {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && i < TAG_FIELD {
        out[at + i] = bytes[i];
        i += 1;
    }
    out
}

/// The bytes to link in behind the app descriptor. A field longer than
/// 24 bytes is cut.
pub const fn build_tag(commit: &str, built: &str) -> [u8; BUILD_TAG_LEN] {
    let mut out = [0u8; BUILD_TAG_LEN];
    let mut i = 0;
    while i < TAG_MAGIC.len() {
        out[i] = TAG_MAGIC[i];
        i += 1;
    }
    let out = put(out, TAG_MAGIC.len(), commit);
    put(out, TAG_MAGIC.len() + TAG_FIELD, built)
}

/// A NUL-padded field, `None` when it is empty or not printable ASCII.
fn field(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let s = &bytes[..end];
    if s.is_empty() || !s.iter().all(|b| (0x20..0x7f).contains(b)) {
        return None;
    }
    core::str::from_utf8(s).ok().map(String::from)
}

/// Read the first [`HEADER_LEN`] bytes of a slot. `None` when no
/// application image starts there.
pub fn parse_header(header: &[u8]) -> Option<ImageInfo> {
    let desc = header.get(DESC_AT..DESC_AT + DESC_LEN)?;
    if desc[..4] != DESC_MAGIC.to_le_bytes() {
        return None;
    }
    let tag = header
        .get(DESC_AT + DESC_LEN..HEADER_LEN)
        .and_then(|t| t.strip_prefix(TAG_MAGIC.as_slice()));
    Some(ImageInfo {
        version: field(&desc[VERSION_AT..VERSION_AT + VERSION_LEN]).unwrap_or_default(),
        commit: tag.and_then(|t| field(&t[..TAG_FIELD])),
        built: tag.and_then(|t| field(&t[TAG_FIELD..])),
        image: desc[SHA_AT..SHA_AT + SHA_SHOWN]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(tag: &[u8]) -> Vec<u8> {
        let mut h = vec![0u8; HEADER_LEN];
        h[32..36].copy_from_slice(&DESC_MAGIC.to_le_bytes());
        h[48..53].copy_from_slice(b"0.1.0");
        h[176..184].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef, 0, 1, 2, 3]);
        h[288..288 + tag.len()].copy_from_slice(tag);
        h
    }

    #[test]
    fn a_tagged_image_reads_back() {
        let tag = build_tag("a867b9c+dirty", "2026-12-27T20:17:00Z");
        let info = parse_header(&header(&tag)).unwrap();
        assert_eq!(info.version, "0.1.0");
        assert_eq!(info.commit.as_deref(), Some("a867b9c+dirty"));
        assert_eq!(info.built.as_deref(), Some("2026-12-27T20:17:00Z"));
        assert_eq!(info.image, "deadbeef00010203");
    }

    #[test]
    fn an_image_from_before_the_tag_has_no_commit() {
        // Whatever read-only data follows the descriptor is not a tag.
        let info = parse_header(&header(b"some other string constant")).unwrap();
        assert_eq!(info.version, "0.1.0");
        assert_eq!((info.commit, info.built), (None, None));
    }

    #[test]
    fn erased_flash_and_a_short_read_are_no_image() {
        assert_eq!(parse_header(&[0xff; HEADER_LEN]), None);
        assert_eq!(parse_header(&[0u8; 40]), None);
    }

    #[test]
    fn a_long_field_is_cut_and_does_not_spill() {
        let tag = build_tag(&"x".repeat(40), "2026");
        let info = parse_header(&header(&tag)).unwrap();
        assert_eq!(info.commit.unwrap().len(), TAG_FIELD);
        assert_eq!(info.built.as_deref(), Some("2026"));
    }

    #[test]
    fn slot_states_have_the_documented_wire_names() {
        let v = serde_json::to_value([SlotState::PendingVerify, SlotState::New]).unwrap();
        assert_eq!(v, serde_json::json!(["pending_verify", "new"]));
    }
}
