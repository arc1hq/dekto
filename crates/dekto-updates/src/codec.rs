//! Strict fixed-length text codecs: canonical standard base64 and lowercase hex.
//!
//! The base64 decoder mirrors `dekto-assets`' data URI decoder (private there): padding is
//! required, the bits past the last byte must be zero, and nothing but the 64 symbols and
//! final `=` is accepted, so every byte string has exactly one accepted spelling.

/// Decodes exactly `N` bytes from canonical, padded standard base64, or nothing.
pub(crate) fn base64_exact<const N: usize>(text: &[u8]) -> Option<[u8; N]> {
    if text.len() != N.div_ceil(3) * 4 {
        return None;
    }
    let mut output = [0; N];
    let mut written = 0;
    let mut push = |byte: u8| -> Option<()> {
        *output.get_mut(written)? = byte;
        written += 1;
        Some(())
    };
    let group_count = text.len() / 4;
    for (index, group) in text.as_chunks::<4>().0.iter().enumerate() {
        let last = index + 1 == group_count;
        let [first, second, third, fourth] = group;
        let first = sextet(*first)?;
        let second = sextet(*second)?;
        push((first << 2) | (second >> 4))?;
        if *third == b'=' {
            if *fourth != b'=' || second & 15 != 0 || !last {
                return None;
            }
        } else {
            let third = sextet(*third)?;
            push((second << 4) | (third >> 2))?;
            if *fourth == b'=' {
                if third & 3 != 0 || !last {
                    return None;
                }
            } else {
                push((third << 6) | sextet(*fourth)?)?;
            }
        }
    }
    (written == N).then_some(output)
}

fn sextet(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes exactly 32 bytes from 64 lowercase hex digits, or nothing.
pub(crate) fn sha256_hex(text: &str) -> Option<[u8; 32]> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if pairs.len() != 32 || !rest.is_empty() {
        return None;
    }
    let mut output = [0; 32];
    for (byte, [high, low]) in output.iter_mut().zip(pairs) {
        *byte = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(output)
}

fn nibble(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
