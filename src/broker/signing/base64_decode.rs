use zeroize::Zeroizing;

/// Hard decoded limit for a broker-internal leaf signing PFX blob (16 KiB).
pub const MAX_DECODED_PFX_BYTES: usize = 16 * 1024;

/// Strictly decode RFC 4648 base64 (ignoring ASCII whitespace) into a zeroizing byte buffer.
///
/// # Errors
/// Rejects empty input, invalid characters, invalid padding, or blobs exceeding [`MAX_DECODED_PFX_BYTES`].
pub fn decode_pfx_base64(input: &[u8]) -> eyre::Result<Zeroizing<Vec<u8>>> {
    let mut cleaned = Zeroizing::new(Vec::with_capacity(input.len()));
    for &byte in input {
        if !byte.is_ascii_whitespace() {
            cleaned.push(byte);
        }
    }
    eyre::ensure!(
        !cleaned.is_empty() && cleaned.len().is_multiple_of(4),
        "invalid base64 PFX length"
    );
    let max_output = (cleaned.len() / 4) * 3;
    eyre::ensure!(
        max_output <= MAX_DECODED_PFX_BYTES + 2,
        "decoded PFX exceeds maximum allowed size"
    );

    let mut out = Zeroizing::new(Vec::with_capacity(max_output));
    let (chunks, remainder) = cleaned.as_chunks::<4>();
    eyre::ensure!(remainder.is_empty(), "invalid base64 PFX length");
    let chunk_count = chunks.len();
    for (index, chunk) in chunks.iter().enumerate() {
        let is_last = index + 1 == chunk_count;
        let a = decode_sextet(chunk[0])?;
        let b = decode_sextet(chunk[1])?;
        if chunk[2] == b'=' {
            eyre::ensure!(is_last && chunk[3] == b'=', "invalid base64 PFX padding");
            eyre::ensure!(b.trailing_zeros() >= 4, "non-canonical base64 PFX padding");
            out.push((a << 2) | (b >> 4));
        } else if chunk[3] == b'=' {
            eyre::ensure!(is_last, "invalid base64 PFX padding");
            let c = decode_sextet(chunk[2])?;
            eyre::ensure!(c.trailing_zeros() >= 2, "non-canonical base64 PFX padding");
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = decode_sextet(chunk[2])?;
            let d = decode_sextet(chunk[3])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    eyre::ensure!(
        !out.is_empty() && out.len() <= MAX_DECODED_PFX_BYTES,
        "decoded PFX size out of bounds"
    );
    Ok(out)
}

/// Strictly decode canonical RFC 4648 `NO_WRAP` base64 (rejecting all whitespace) with an upper byte bound.
///
/// # Errors
/// Rejects empty input, whitespace, invalid characters, non-canonical padding, or oversized output.
pub fn decode_base64_no_wrap(input: &str, max_decoded_bytes: usize) -> eyre::Result<Vec<u8>> {
    let bytes = input.as_bytes();
    eyre::ensure!(
        !bytes.is_empty() && bytes.len().is_multiple_of(4),
        "invalid base64 length"
    );
    let max_output = (bytes.len() / 4) * 3;
    eyre::ensure!(
        max_output <= max_decoded_bytes + 2,
        "decoded base64 exceeds maximum allowed size"
    );

    let mut out = Vec::with_capacity(max_output);
    let (chunks, remainder) = bytes.as_chunks::<4>();
    eyre::ensure!(remainder.is_empty(), "invalid base64 length");
    let chunk_count = chunks.len();
    for (index, chunk) in chunks.iter().enumerate() {
        let is_last = index + 1 == chunk_count;
        let a = decode_sextet(chunk[0])?;
        let b = decode_sextet(chunk[1])?;
        if chunk[2] == b'=' {
            eyre::ensure!(is_last && chunk[3] == b'=', "invalid base64 padding");
            eyre::ensure!(b.trailing_zeros() >= 4, "non-canonical base64 padding");
            out.push((a << 2) | (b >> 4));
        } else if chunk[3] == b'=' {
            eyre::ensure!(is_last, "invalid base64 padding");
            let c = decode_sextet(chunk[2])?;
            eyre::ensure!(c.trailing_zeros() >= 2, "non-canonical base64 padding");
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = decode_sextet(chunk[2])?;
            let d = decode_sextet(chunk[3])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    eyre::ensure!(
        !out.is_empty() && out.len() <= max_decoded_bytes,
        "decoded base64 size out of bounds"
    );
    Ok(out)
}

#[cfg(test)]
pub(crate) fn encode_base64_no_wrap(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n =
            (usize::from(chunk[0]) << 16) | (usize::from(chunk[1]) << 8) | usize::from(chunk[2]);
        out.push(char::from(TABLE[(n >> 18) & 0x3F]));
        out.push(char::from(TABLE[(n >> 12) & 0x3F]));
        out.push(char::from(TABLE[(n >> 6) & 0x3F]));
        out.push(char::from(TABLE[n & 0x3F]));
    }
    match remainder {
        [a] => {
            let n = usize::from(*a) << 16;
            out.push(char::from(TABLE[(n >> 18) & 0x3F]));
            out.push(char::from(TABLE[(n >> 12) & 0x3F]));
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = (usize::from(*a) << 16) | (usize::from(*b) << 8);
            out.push(char::from(TABLE[(n >> 18) & 0x3F]));
            out.push(char::from(TABLE[(n >> 12) & 0x3F]));
            out.push(char::from(TABLE[(n >> 6) & 0x3F]));
            out.push('=');
        }
        _ => {}
    }
    out
}

fn decode_sextet(byte: u8) -> eyre::Result<u8> {
    match byte {
        b'A'..=b'Z' => Ok(byte - b'A'),
        b'a'..=b'z' => Ok(byte - b'a' + 26),
        b'0'..=b'9' => Ok(byte - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(eyre::eyre!("invalid base64 character in PFX")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_valid_base64_with_whitespace_and_rejects_malformed_or_oversized_inputs() {
        assert_eq!(&*decode_pfx_base64(b"AQID").unwrap(), &[1, 2, 3]);
        assert_eq!(&*decode_pfx_base64(b" \r\n AQ== \t\n ").unwrap(), &[1]);
        assert_eq!(&*decode_pfx_base64(b"AQI=").unwrap(), &[1, 2]);
        assert_eq!(
            &*decode_pfx_base64(b"U3ludGhldGljIFBGWCBwYXlsb2Fk").unwrap(),
            b"Synthetic PFX payload"
        );

        for invalid in [
            b"".as_slice(),
            b"   \r\n",
            b"ABC",
            b"====",
            b"A===",
            b"AQ=A",
            b"AQ==AQID",
            b"AR==",
            b"AQJ=",
            b"!!!!",
        ] {
            let _ = decode_pfx_base64(invalid).unwrap_err();
        }

        // Oversized (> 16 KiB decoded) is rejected.
        let oversized = vec![b'A'; ((MAX_DECODED_PFX_BYTES + 3) / 3) * 4];
        let _ = decode_pfx_base64(&oversized).unwrap_err();
    }
}
