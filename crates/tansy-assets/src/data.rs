use image::ImageFormat;

use crate::{LoadError, MAX_DATA_URI_BYTES, MAX_ENCODED_BYTES};

pub(crate) fn parse(uri: &str) -> Result<(Vec<u8>, ImageFormat), LoadError> {
    if uri.len() > MAX_DATA_URI_BYTES {
        return Err(LoadError::DataUriTooLarge);
    }
    let content = uri
        .strip_prefix("data:")
        .ok_or(LoadError::UnsupportedScheme)?;
    let (header, payload) = content.split_once(',').ok_or(LoadError::DataUriGrammar)?;
    let (media, encoding) = header.split_once(';').ok_or(LoadError::DataUriGrammar)?;
    let format = if media.eq_ignore_ascii_case("image/png") {
        ImageFormat::Png
    } else if media.eq_ignore_ascii_case("image/jpeg") {
        ImageFormat::Jpeg
    } else {
        return Err(LoadError::UnsupportedMediaType);
    };
    if !encoding.eq_ignore_ascii_case("base64") {
        return Err(LoadError::DataUriGrammar);
    }
    Ok((decode_base64(payload.as_bytes())?, format))
}

fn sextet(byte: u8) -> Result<u8, LoadError> {
    match byte {
        b'A'..=b'Z' => Ok(byte - b'A'),
        b'a'..=b'z' => Ok(byte - b'a' + 26),
        b'0'..=b'9' => Ok(byte - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(LoadError::InvalidBase64),
    }
}

fn decode_base64(payload: &[u8]) -> Result<Vec<u8>, LoadError> {
    if payload.is_empty() || !payload.len().is_multiple_of(4) {
        return Err(LoadError::InvalidBase64);
    }
    let padding = payload
        .iter()
        .rev()
        .take_while(|byte| **byte == b'=')
        .count();
    let size = (payload.len() / 4 * 3)
        .checked_sub(padding)
        .ok_or(LoadError::InvalidBase64)?;
    if size as u64 > MAX_ENCODED_BYTES {
        return Err(LoadError::EncodedTooLarge);
    }
    let mut output = Vec::with_capacity(size);
    let group_count = payload.len() / 4;
    for (index, group) in payload.as_chunks::<4>().0.iter().enumerate() {
        let [first, second, third, fourth] = group;
        let first = sextet(*first)?;
        let second = sextet(*second)?;
        output.push((first << 2) | (second >> 4));
        if *third == b'=' {
            if *fourth != b'=' || second & 15 != 0 || index + 1 != group_count {
                return Err(LoadError::InvalidBase64);
            }
        } else {
            let third = sextet(*third)?;
            output.push((second << 4) | (third >> 2));
            if *fourth == b'=' {
                if third & 3 != 0 || index + 1 != group_count {
                    return Err(LoadError::InvalidBase64);
                }
            } else {
                output.push((third << 6) | sextet(*fourth)?);
            }
        }
    }
    Ok(output)
}
