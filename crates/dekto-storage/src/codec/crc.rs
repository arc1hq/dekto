//! CRC32 (IEEE 802.3, the zlib and PNG checksum): reflected polynomial `0xEDB88320`,
//! initial value and final XOR `0xFFFF_FFFF`. Its check value is `0xCBF4_3926` for
//! `"123456789"`. It detects every error burst of 32 bits or fewer, so every changed byte
//! of a frame's payload.

const POLYNOMIAL: u32 = 0xEDB8_8320;

/// One entry per byte value, built at compile time.
#[expect(
    clippy::indexing_slicing,
    reason = "the loop keeps byte below the table's 256 entries"
)]
const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ POLYNOMIAL
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[byte as usize] = crc;
        byte += 1;
    }
    table
};

/// The CRC32 of `bytes`.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        let index = usize::from(crc.to_le_bytes()[0] ^ byte);
        #[expect(
            clippy::indexing_slicing,
            reason = "a u8 index is below the table's 256 entries"
        )]
        let entry = TABLE[index];
        crc = (crc >> 8) ^ entry;
    }
    !crc
}
