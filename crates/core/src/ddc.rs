//! DDC/CI packets for VCP feature 0x10 (luminance), for platforms that only
//! offer raw I2C. Windows builds these packets itself.

use crate::panel::{PanelError, Raw, Result};

pub const I2C_ADDRESS: u32 = 0x37;
pub const HOST_ADDRESS: u32 = 0x51;
pub const LUMINANCE: u8 = 0x10;
pub const REPLY_LEN: usize = 11;

const DEST: u8 = 0x6E;

fn xor(seed: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(seed, |acc, b| acc ^ b)
}

/// "Set VCP feature", without the leading host address byte (the I2C call
/// takes that as its sub-address).
pub fn set_request(code: u8, value: u16) -> [u8; 6] {
    let [hi, lo] = value.to_be_bytes();
    let mut p = [0x84, 0x03, code, hi, lo, 0];
    p[5] = xor(DEST ^ HOST_ADDRESS as u8, &p[..5]);
    p
}

/// "Get VCP feature". `legacy` leaves the host address out of the checksum:
/// that is not what the standard says, but other Mac tools have always sent it
/// that way and some monitors only answer to it.
pub fn get_request(code: u8, legacy: bool) -> [u8; 4] {
    let seed = if legacy { DEST } else { DEST ^ HOST_ADDRESS as u8 };
    let mut p = [0x82, 0x01, code, 0];
    p[3] = xor(seed, &p[..3]);
    p
}

pub fn parse_reply(code: u8, r: &[u8]) -> Result<Raw> {
    if r.len() < REPLY_LEN {
        return Err(PanelError::new("reply too short"));
    }
    let r = &r[..REPLY_LEN];
    if r.iter().all(|b| *b == 0) {
        return Err(PanelError::new("no reply"));
    }
    if xor(0x50, &r[..REPLY_LEN - 1]) != r[REPLY_LEN - 1] {
        return Err(PanelError::new(format!("bad checksum in {r:02x?}")));
    }
    if r[1] != 0x88 || r[2] != 0x02 {
        return Err(PanelError::new(format!("unexpected reply {r:02x?}")));
    }
    if r[3] != 0 {
        return Err(PanelError::new("the monitor has no brightness control"));
    }
    if r[4] != code {
        return Err(PanelError::new("reply is for another setting"));
    }
    let max = u16::from_be_bytes([r[6], r[7]]);
    let value = u16::from_be_bytes([r[8], r[9]]);
    if max == 0 {
        return Err(PanelError::new("the monitor reports an empty range"));
    }
    Ok(Raw { value, max })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_the_standard() {
        // 6E 51 82 01 10 AC is the reference "get luminance" transaction.
        assert_eq!(get_request(0x10, false), [0x82, 0x01, 0x10, 0xAC]);
        assert_eq!(get_request(0x10, true), [0x82, 0x01, 0x10, 0xFD]);
        // 6E 51 84 03 10 00 32 9A sets luminance to 50.
        assert_eq!(set_request(0x10, 50), [0x84, 0x03, 0x10, 0x00, 0x32, 0x9A]);
    }

    fn reply(max: u16, value: u16) -> [u8; REPLY_LEN] {
        let (m, v) = (max.to_be_bytes(), value.to_be_bytes());
        let mut r = [0x6E, 0x88, 0x02, 0, 0x10, 0, m[0], m[1], v[0], v[1], 0];
        r[10] = xor(0x50, &r[..10]);
        r
    }

    #[test]
    fn parses_a_good_reply() {
        assert_eq!(parse_reply(0x10, &reply(100, 42)).unwrap(), Raw { value: 42, max: 100 });
        assert_eq!(parse_reply(0x10, &reply(1023, 512)).unwrap(), Raw { value: 512, max: 1023 });
    }

    #[test]
    fn rejects_noise() {
        assert!(parse_reply(0x10, &[0; 11]).is_err());
        assert!(parse_reply(0x10, &[0xFF; 11]).is_err());
        assert!(parse_reply(0x10, &[0x6E, 0x80, 0xBE]).is_err());
        let mut flipped = reply(100, 42);
        flipped[9] ^= 1;
        assert!(parse_reply(0x10, &flipped).is_err());
        assert!(parse_reply(0x12, &reply(100, 42)).is_err());
        assert!(parse_reply(0x10, &reply(0, 0)).is_err());
    }
}
