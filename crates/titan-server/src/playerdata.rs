//! What is kept about a player between visits: where they stood, which way they
//! looked, their game mode and what is in their inventory.
//!
//! One small file per player in `<world>/playerdata/<uuid>`. The inventory is
//! kept as the bytes the client wrote for each stack, so names, enchantments and
//! the like come back as they were without the server having to know them.

use std::path::Path;

use uuid::Uuid;

const MAGIC: &[u8; 4] = b"TPD1";

#[derive(Debug, Clone, PartialEq)]
pub struct PlayerData {
    pub position: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    pub game_mode: i32,
    /// Inventory slot and the stack in it (only slots that hold something).
    pub slots: Vec<(u8, Vec<u8>)>,
}

impl PlayerData {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(MAGIC);
        for v in [self.position.0, self.position.1, self.position.2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.yaw.to_le_bytes());
        out.extend_from_slice(&self.pitch.to_le_bytes());
        out.push(self.game_mode as u8);
        out.push(self.slots.len() as u8);
        for (slot, stack) in &self.slots {
            out.push(*slot);
            out.extend_from_slice(&(stack.len() as u16).to_le_bytes());
            out.extend_from_slice(stack);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Option<&[u8]> {
            let part = bytes.get(at..at + n)?;
            at += n;
            Some(part)
        };
        if take(4)? != MAGIC {
            return None;
        }
        let mut f64s = [0.0f64; 3];
        for v in &mut f64s {
            *v = f64::from_le_bytes(take(8)?.try_into().ok()?);
        }
        let yaw = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let pitch = f32::from_le_bytes(take(4)?.try_into().ok()?);
        let game_mode = i32::from(take(1)?[0]);
        let count = take(1)?[0];
        let mut slots = Vec::new();
        for _ in 0..count {
            let slot = take(1)?[0];
            let len = u16::from_le_bytes(take(2)?.try_into().ok()?) as usize;
            slots.push((slot, take(len)?.to_vec()));
        }
        if !f64s.iter().all(|v| v.is_finite()) || !(0..=3).contains(&game_mode) {
            return None;
        }
        Some(Self { position: (f64s[0], f64s[1], f64s[2]), yaw, pitch, game_mode, slots })
    }

    pub fn load(dir: &Path, uuid: Uuid) -> Option<Self> {
        Self::decode(&std::fs::read(dir.join(uuid.to_string())).ok()?)
    }

    /// Writes the file whole, through a temporary one so a crash cannot leave half of it.
    pub fn save(&self, dir: &Path, uuid: Uuid) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let target = dir.join(uuid.to_string());
        let temp = dir.join(format!("{uuid}.tmp"));
        std::fs::write(&temp, self.encode())?;
        std::fs::rename(temp, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> PlayerData {
        PlayerData { position: (12.5, 70.0, -3.25), yaw: 90.0, pitch: -10.0, game_mode: 0, slots: vec![(36, vec![1, 1, 0, 0]), (44, vec![64, 0xB2, 0x01, 1, 0, 0x05, 0xFF, 0xFF])] }
    }

    #[test]
    fn data_survives_a_round_trip() {
        let data = sample();
        assert_eq!(PlayerData::decode(&data.encode()), Some(data));
    }

    #[test]
    fn damaged_files_are_ignored() {
        let bytes = sample().encode();
        assert_eq!(PlayerData::decode(&bytes[..bytes.len() - 1]), None);
        assert_eq!(PlayerData::decode(b"nope"), None);
        let mut bad = bytes.clone();
        bad[4..12].copy_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(PlayerData::decode(&bad), None);
    }

    #[test]
    fn saving_and_loading_use_the_players_file() {
        let dir = std::env::temp_dir().join(format!("titan-pd-{}", std::process::id()));
        let id = Uuid::from_u128(7);
        sample().save(&dir, id).unwrap();
        assert_eq!(PlayerData::load(&dir, id), Some(sample()));
        assert_eq!(PlayerData::load(&dir, Uuid::from_u128(8)), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
