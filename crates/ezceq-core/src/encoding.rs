use encoding_rs::SHIFT_JIS;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub enum TextEncoding {
    #[serde(rename = "cp932")]
    Cp932,
    #[serde(rename = "utf-8")]
    Utf8,
}

impl TextEncoding {
    /// On error, return the first byte of the invalid sequence within the field.
    pub(crate) fn decode(self, bytes: &[u8]) -> Result<String, usize> {
        match self {
            Self::Cp932 => decode_cp932(bytes),
            Self::Utf8 => std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|err| err.valid_up_to()),
        }
    }
}

fn decode_cp932(bytes: &[u8]) -> Result<String, usize> {
    let mut text = String::with_capacity(bytes.len());
    let mut offset = 0;
    while let Some(&byte) = bytes.get(offset) {
        let character = match byte {
            0x00..=0x80 => char::from(byte),
            // Windows-31J single-byte mappings outside the WHATWG Shift_JIS table.
            0xa0 => '\u{f8f0}',
            0xfd => '\u{f8f1}',
            0xfe => '\u{f8f2}',
            0xff => '\u{f8f3}',
            0xa1..=0xdf => char::from_u32(0xff61 + u32::from(byte - 0xa1)).unwrap(),
            _ => {
                let pair = bytes.get(offset..offset + 2).ok_or(offset)?;
                let decoded = SHIFT_JIS
                    .decode_without_bom_handling_and_without_replacement(pair)
                    .ok_or(offset)?;
                text.push_str(&decoded);
                offset += 2;
                continue;
            }
        };
        text.push(character);
        offset += 1;
    }
    Ok(text)
}
