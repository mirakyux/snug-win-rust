// Private to the bundled asset. build.rs checks every generated stream against
// its source. External catalogs always go through PhoneCatalog::from_json.
pub(super) fn unpack(mut bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some((&tag, rest)) = bytes.split_first() {
        // Low seven bits encode 1..=128 bytes. A set high bit introduces
        // a little-endian backwards distance instead of literal bytes.
        let len = usize::from(tag & 0x7f) + 1;
        if tag & 0x80 == 0 {
            let (literal, tail) = rest.split_at(len);
            out.extend_from_slice(literal);
            bytes = tail;
        } else {
            let start = out.len() - usize::from(u16::from_le_bytes([rest[0], rest[1]]));
            out.extend_from_within(start..start + len);
            bytes = &rest[2..];
        }
    }
    out
}
