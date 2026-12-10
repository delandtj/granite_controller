//! DS18B20 clone check (granite_core::hal::probe_origin).

use granite_core::hal::{ProbeOrigin, probe_origin};

/// ROM bytes in bus order (byte 0 = family) to the RomId the driver uses.
fn rom(bytes: [u8; 8]) -> u64 {
    u64::from_le_bytes(bytes)
}

/// A scratchpad after a conversion: raw LSB/MSB, TH, TL, config, then the
/// three reserved bytes and a CRC the check does not look at.
fn pad(lsb: u8, b5: u8, b6: u8, b7: u8) -> [u8; 9] {
    [lsb, 0x01, 0x4b, 0x46, 0x7f, b5, b6, b7, 0x00]
}

#[test]
fn genuine_pattern_passes() {
    // ROM from the survey's genuine example, 28-13-9B-BB-0B-00-00-1F.
    let r = rom([0x28, 0x13, 0x9b, 0xbb, 0x0b, 0x00, 0x00, 0x1f]);
    // raw LSB 0x83: count remain = 0x10 - 3 = 0x0D.
    assert_eq!(probe_origin(r, &pad(0x83, 0xff, 0x0d, 0x10)), ProbeOrigin::Passes);
    // LSB with a zero low nibble: count remain 0x10.
    assert_eq!(probe_origin(r, &pad(0x80, 0xff, 0x10, 0x10)), ProbeOrigin::Passes);
}

#[test]
fn rom_with_nonzero_bytes_5_6_is_a_clone() {
    // The two desk probes of 2026-12-10, as the firmware prints them.
    for id in [0x170b_2554_1f93_4428u64, 0x9106_2591_7adf_9428] {
        assert_eq!(probe_origin(id, &pad(0x83, 0xff, 0x0d, 0x10)), ProbeOrigin::CloneRom);
    }
}

#[test]
fn stuck_count_remain_is_a_clone() {
    let r = rom([0x28, 0x13, 0x9b, 0xbb, 0x0b, 0x00, 0x00, 0x1f]);
    // Byte 6 kept at 0x0C whatever the reading.
    assert_eq!(
        probe_origin(r, &pad(0x83, 0xff, 0x0c, 0x10)),
        ProbeOrigin::CloneScratchpad
    );
}

#[test]
fn wrong_reserved_bytes_are_a_clone() {
    let r = rom([0x28, 0x13, 0x9b, 0xbb, 0x0b, 0x00, 0x00, 0x1f]);
    assert_eq!(
        probe_origin(r, &pad(0x83, 0x00, 0x0d, 0x10)),
        ProbeOrigin::CloneScratchpad
    );
    assert_eq!(
        probe_origin(r, &pad(0x83, 0xff, 0x0d, 0xaf)),
        ProbeOrigin::CloneScratchpad
    );
}
