use uuid::Uuid;

use crate::varint;

/// Protocol-aware append helpers for a byte buffer.
pub trait WriteExt {
    fn write_u8(&mut self, v: u8);
    fn write_bool(&mut self, v: bool);
    fn write_u16(&mut self, v: u16);
    fn write_i16(&mut self, v: i16);
    fn write_i32(&mut self, v: i32);
    fn write_i64(&mut self, v: i64);
    fn write_f32(&mut self, v: f32);
    fn write_f64(&mut self, v: f64);
    fn write_varint(&mut self, v: i32);
    fn write_varlong(&mut self, v: i64);
    /// Writes a `BitSet` of up to 64 bits the way the protocol does: as a
    /// length-prefixed byte array holding the bits least-significant first,
    /// with trailing zero bytes omitted (Java's `BitSet.toByteArray`).
    fn write_bitset(&mut self, bits: u128);
    fn write_uuid(&mut self, v: Uuid);
    fn write_string(&mut self, v: &str);
    fn write_bytes(&mut self, v: &[u8]);
}

impl WriteExt for Vec<u8> {
    fn write_u8(&mut self, v: u8) {
        self.push(v);
    }

    fn write_bool(&mut self, v: bool) {
        self.push(u8::from(v));
    }

    fn write_u16(&mut self, v: u16) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_i16(&mut self, v: i16) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_i32(&mut self, v: i32) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_i64(&mut self, v: i64) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_f32(&mut self, v: f32) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_f64(&mut self, v: f64) {
        self.extend_from_slice(&v.to_be_bytes());
    }

    fn write_varint(&mut self, v: i32) {
        varint::write(self, v);
    }

    fn write_varlong(&mut self, v: i64) {
        varint::write_long(self, v);
    }

    fn write_bitset(&mut self, bits: u128) {
        let bytes = bits.to_le_bytes();
        let len = 16 - (bits.leading_zeros() / 8) as usize;
        varint::write(self, len as i32);
        self.extend_from_slice(&bytes[..len]);
    }

    fn write_uuid(&mut self, v: Uuid) {
        self.extend_from_slice(v.as_bytes());
    }

    fn write_string(&mut self, v: &str) {
        let len = i32::try_from(v.len()).expect("string length fits in a VarInt");
        self.write_varint(len);
        self.extend_from_slice(v.as_bytes());
    }

    fn write_bytes(&mut self, v: &[u8]) {
        self.extend_from_slice(v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reader;

    #[test]
    fn round_trips_every_primitive() {
        let id = Uuid::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        let mut buf = Vec::new();
        buf.write_u8(7);
        buf.write_bool(true);
        buf.write_u16(25565);
        buf.write_i32(-5);
        buf.write_i64(i64::MIN + 3);
        buf.write_f32(1.5);
        buf.write_f64(-2.25);
        buf.write_varint(300);
        buf.write_uuid(id);
        buf.write_string("héllo ☃");

        let mut r = Reader::new(&buf);
        assert_eq!(r.read_u8().unwrap(), 7);
        assert!(r.read_bool().unwrap());
        assert_eq!(r.read_u16().unwrap(), 25565);
        assert_eq!(r.read_i32().unwrap(), -5);
        assert_eq!(r.read_i64().unwrap(), i64::MIN + 3);
        assert_eq!(r.read_f32().unwrap(), 1.5);
        assert_eq!(r.read_f64().unwrap(), -2.25);
        assert_eq!(r.read_varint().unwrap(), 300);
        assert_eq!(r.read_uuid().unwrap(), id);
        assert_eq!(r.read_string(32).unwrap(), "héllo ☃");
        r.finish().unwrap();
    }

    #[test]
    fn bitsets_match_java_to_byte_array() {
        let enc = |bits| {
            let mut v = Vec::new();
            v.write_bitset(bits);
            v
        };
        assert_eq!(enc(0), [0]); // empty set: no bytes
        assert_eq!(enc(0b110), [1, 0x06]);
        assert_eq!(enc(1), [1, 0x01]);
        assert_eq!(enc(0x100), [2, 0x00, 0x01]);
        // Bits 0..26 set: four bytes, little-endian.
        assert_eq!(enc((1 << 26) - 1), [4, 0xFF, 0xFF, 0xFF, 0x03]);
        assert_eq!(enc(1 << 63), [8, 0, 0, 0, 0, 0, 0, 0, 0x80]);
    }

    #[test]
    fn string_limits_are_enforced() {
        let mut buf = Vec::new();
        buf.write_string("abcdef");
        assert!(Reader::new(&buf).read_string(5).is_err());
        assert_eq!(Reader::new(&buf).read_string(6).unwrap(), "abcdef");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Reader::new(&[2]).read_bool().is_err());
        // Claims 100 bytes but carries none.
        assert!(Reader::new(&[100]).read_string(255).is_err());
        // Negative length.
        let mut neg = Vec::new();
        neg.write_varint(-1);
        assert!(Reader::new(&neg).read_string(255).is_err());
        // Invalid UTF-8.
        assert!(Reader::new(&[1, 0xff]).read_string(255).is_err());
    }
}
