//! The few EDID fields needed to recognise a display and to name it.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edid {
    pub vendor: String,
    pub product: u16,
    pub serial: u32,
    pub serial_text: Option<String>,
    pub name: Option<String>,
}

impl Edid {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < 128 || b[..8] != [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0] {
            return None;
        }
        let text = |tag: u8| {
            b[54..126].chunks(18).find(|d| d[..3] == [0, 0, 0] && d[3] == tag).and_then(|d| {
                let raw: String = d[5..]
                    .iter()
                    .take_while(|c| **c != b'\n')
                    .filter(|c| (32..127).contains(*c))
                    .map(|c| *c as char)
                    .collect();
                let s = raw.trim().to_string();
                (!s.is_empty()).then_some(s)
            })
        };
        Some(Self {
            vendor: vendor_letters(u16::from_be_bytes([b[8], b[9]])),
            product: u16::from_le_bytes([b[10], b[11]]),
            serial: u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            serial_text: text(0xFF),
            name: text(0xFC),
        })
    }

    pub fn key(&self) -> String {
        display_key(&self.vendor, self.product, self.serial, self.serial_text.as_deref())
    }
}

/// Three letters packed into 15 bits, "DEL" for Dell and so on.
pub fn vendor_letters(v: u16) -> String {
    [10, 5, 0]
        .iter()
        .map(|shift| match ((v >> shift) & 31) as u8 {
            n @ 1..=26 => (b'A' + n - 1) as char,
            _ => '_',
        })
        .collect()
}

pub fn display_key(vendor: &str, product: u16, serial: u32, serial_text: Option<&str>) -> String {
    let mut key = format!("{vendor}-{product:04X}-{serial:08X}");
    if let Some(s) = serial_text {
        key.push('-');
        key.extend(s.chars().filter(char::is_ascii_alphanumeric));
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        b[8..16].copy_from_slice(&[0x10, 0xAC, 0xF4, 0x40, 0x4C, 0x30, 0x31, 0x30]);
        b[72..90].copy_from_slice(b"\0\0\0\xFC\0DELL U2720Q\n ");
        b[90..108].copy_from_slice(b"\0\0\0\xFF\09TLN123\n     ");
        b
    }

    #[test]
    fn reads_identity_and_name() {
        let e = Edid::parse(&sample()).unwrap();
        assert_eq!(e.vendor, "DEL");
        assert_eq!(e.product, 0x40F4);
        assert_eq!(e.name.as_deref(), Some("DELL U2720Q"));
        assert_eq!(e.key(), "DEL-40F4-3031304C-9TLN123");
    }

    #[test]
    fn rejects_garbage() {
        assert!(Edid::parse(&[]).is_none());
        assert!(Edid::parse(&[0xAA; 128]).is_none());
    }
}
