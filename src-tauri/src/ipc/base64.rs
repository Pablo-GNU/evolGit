const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(super) fn encode(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let symbol = |index: u8| char::from(ALPHABET[usize::from(index)]);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or_default();
        let c = chunk.get(2).copied().unwrap_or_default();
        result.push(symbol(a >> 2));
        result.push(symbol(((a & 3) << 4) | (b >> 4)));
        result.push(if chunk.len() > 1 {
            symbol(((b & 15) << 2) | (c >> 6))
        } else {
            '='
        });
        result.push(if chunk.len() == 3 {
            symbol(c & 63)
        } else {
            '='
        });
    }
    result
}

pub(super) fn decode(text: &str) -> Option<Vec<u8>> {
    let (chunks, remainder) = text.as_bytes().as_chunks::<4>();
    if !remainder.is_empty() {
        return None;
    }
    let mut chunks = chunks.iter().copied().peekable();
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    while let Some([a, b, c, d]) = chunks.next() {
        let (a, b) = (value(a)?, value(b)?);
        bytes.push((a << 2) | (b >> 4));
        match (c, d) {
            (b'=', b'=') if chunks.peek().is_none() && b & 15 == 0 => {}
            (c, b'=') if chunks.peek().is_none() => {
                let c = value(c)?;
                if c & 3 != 0 {
                    return None;
                }
                bytes.push((b << 4) | (c >> 2));
            }
            (c, d) => {
                let (c, d) = (value(c)?, value(d)?);
                bytes.push((b << 4) | (c >> 2));
                bytes.push((c << 6) | d);
            }
        }
    }
    Some(bytes)
}

fn value(symbol: u8) -> Option<u8> {
    Some(match symbol {
        b'A'..=b'Z' => symbol - b'A',
        b'a'..=b'z' => symbol - b'a' + 26,
        b'0'..=b'9' => symbol - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}
