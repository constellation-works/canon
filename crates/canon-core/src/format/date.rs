//! The date form the format uses everywhere, `YYYY-MM-DD`; imports
//! nothing, so every unit of the format can use it.

/// Whether a date is `YYYY-MM-DD`.
#[must_use]
pub fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(offset, byte)| offset == 4 || offset == 7 || byte.is_ascii_digit())
}
