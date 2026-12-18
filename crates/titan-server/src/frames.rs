//! Item frames, and firework rockets that boost a gliding player.
//!
//! An item frame hangs on the face of a block it was put against. Right-click
//! an empty one to put in what is in hand, a full one to turn it; hit it to
//! knock the item out, and again to take the frame down. The end cities'
//! ships have one each, holding an elytra. They are kept in `frames.txt` in
//! the world folder.
//!
//! A firework rocket used while gliding is fired from the player and pulls
//! them along (their own game works out the pull, as the game's does), then
//! goes off.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, EntityEvent, ItemEntityData, RemoveEntities, SetEntityData, SpawnObject};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

const ITEM_FRAME: i32 = 76;
const GLOW_ITEM_FRAME: i32 = 62;
const FIREWORK: i32 = 54;
/// Where an item frame's turn is in its entity data.
const ROTATION: u8 = 9;

/// The game's number for a direction, and its step.
const FACES: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

struct Frame {
    id: i32,
    uuid: Uuid,
    pos: Pos,
    /// Which way it faces, as the game numbers directions (0 down to 5 east).
    facing: u8,
    item: Vec<u8>,
    rotation: i32,
    glow: bool,
}

impl Frame {
    fn spawn(&self) -> SpawnObject {
        SpawnObject { entity_id: self.id, uuid: self.uuid, kind: if self.glow { GLOW_ITEM_FRAME } else { ITEM_FRAME }, x: f64::from(self.pos.0) + 0.5, y: f64::from(self.pos.1) + 0.5, z: f64::from(self.pos.2) + 0.5, data: i32::from(self.facing), velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }
    }

    fn data(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if crate::container::item_of(&self.item).is_some() {
            let mut a = Vec::new();
            let _ = titan_protocol::encode_typed(&mut a, &ItemEntityData { entity_id: self.id, stack: self.item.clone() });
            out.push(a);
            let mut b = Vec::new();
            let _ = titan_protocol::encode_typed(&mut b, &SetEntityData { entity_id: self.id, entries: vec![DataEntry::Int(ROTATION, self.rotation)] });
            out.push(b);
        }
        out
    }
}

struct Rocket {
    id: i32,
    life: u32,
}

#[derive(Default)]
pub struct Frames {
    list: Mutex<Vec<Frame>>,
    rockets: Mutex<Vec<Rocket>>,
    file: Mutex<Option<std::path::PathBuf>>,
    loaded: std::sync::atomic::AtomicBool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).filter_map(|i| u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

impl Frames {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Frame>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_folder(&self, dir: &std::path::Path) {
        *self.file.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("frames.txt"));
    }

    fn load(&self, shared: &Shared) {
        if self.loaded.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let Ok(text) = std::fs::read_to_string(file) else { return };
        let mut list = self.list();
        for line in text.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            let n = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok());
            if let (Some(x), Some(y), Some(z), Some(facing), Some(rotation)) = (n(0), n(1), n(2), n(3), n(4)) {
                let item = p.get(5).map_or_else(|| vec![0], |h| if *h == "-" { vec![0] } else { unhex(h) });
                let glow = p.get(6) == Some(&"glow");
                list.push(Frame { id: shared.next_entity_id(), uuid: Uuid::new_v4(), pos: (x, y, z), facing: facing as u8, item, rotation, glow });
            }
        }
        for f in list.iter() {
            shared.players.broadcast(frame(&f.spawn()));
            for packet in f.data() {
                shared.players.broadcast(packet.into());
            }
        }
    }

    pub fn save(&self) {
        if !self.loaded.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        let text: String = self
            .list()
            .iter()
            .map(|f| {
                let item = if crate::container::item_of(&f.item).is_some() { hex(&f.item) } else { "-".to_owned() };
                format!("{} {} {} {} {} {item}{}\n", f.pos.0, f.pos.1, f.pos.2, f.facing, f.rotation, if f.glow { " glow" } else { "" })
            })
            .collect();
        if let Err(err) = std::fs::write(file, text) {
            tracing::warn!(%err, "could not save the item frames");
        }
    }

    pub fn join_packets(&self, out: &mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError> {
        for f in self.list().iter() {
            titan_protocol::encode_typed(out, &f.spawn())?;
            for packet in f.data() {
                out.extend_from_slice(&packet);
            }
        }
        Ok(())
    }

    /// Hangs a frame at `pos`, facing `face` (0 down to 5 east), holding `item`.
    fn add(&self, shared: &Shared, pos: Pos, face: u8, item: Vec<u8>, glow: bool) -> bool {
        let mut list = self.list();
        if list.iter().any(|f| f.pos == pos && f.facing == face) {
            return false;
        }
        let f = Frame { id: shared.next_entity_id(), uuid: Uuid::new_v4(), pos, facing: face, item, rotation: 0, glow };
        shared.players.broadcast(frame(&f.spawn()));
        for packet in f.data() {
            shared.players.broadcast(packet.into());
        }
        list.push(f);
        true
    }

    /// An item frame item used on a block's face: a frame goes on it.
    pub fn place(&self, shared: &Shared, item: &str, beside: Pos, face: u8) -> bool {
        if !matches!(item, "item_frame" | "glow_item_frame") {
            return false;
        }
        self.load(shared);
        let ok = self.add(shared, beside, face, vec![0], item == "glow_item_frame");
        if ok {
            sound(shared, "entity.item_frame.place", beside);
        }
        ok
    }

    /// The elytra frame of an end city's ship: hung on the wall beside `pos`.
    pub fn add_elytra(&self, shared: &Shared, pos: Pos) {
        self.load(shared);
        let blocks = shared.world.blocks();
        let solid = |p: Pos| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.dampening(s) >= 15);
        let face = (2..6u8).find(|&f| {
            let d = FACES[usize::from(f)];
            solid((pos.0 - d.0, pos.1 - d.1, pos.2 - d.2))
        });
        if let (Some(face), Some(elytra)) = (face, crate::drops::item_named("elytra")) {
            self.add(shared, pos, face, crate::drops::stack_of(elytra, 1), false);
        }
    }

    /// A right-click on `entity_id`: an empty frame takes one of what is in
    /// hand (returns it, to be taken from the hand), a full one turns.
    /// `None` if it was not a frame.
    pub fn interact(&self, shared: &Shared, entity_id: i32, held: &[u8]) -> Option<bool> {
        let mut list = self.list();
        let f = list.iter_mut().find(|f| f.id == entity_id)?;
        if crate::container::item_of(&f.item).is_none() {
            let one = crate::drops::with_count_one(held)?;
            f.item = one;
            f.rotation = 0;
            for packet in f.data() {
                shared.players.broadcast(packet.into());
            }
            sound(shared, "entity.item_frame.add_item", f.pos);
            return Some(true);
        }
        f.rotation = (f.rotation + 1) % 8;
        shared.players.broadcast(frame(&SetEntityData { entity_id, entries: vec![DataEntry::Int(ROTATION, f.rotation)] }));
        sound(shared, "entity.item_frame.rotate_item", f.pos);
        Some(false)
    }

    /// A hit on `entity_id`: the item comes out, or the empty frame comes down.
    /// Returns whether it was a frame.
    pub fn attack(&self, shared: &Shared, entity_id: i32, creative: bool) -> bool {
        let mut list = self.list();
        let Some(i) = list.iter().position(|f| f.id == entity_id) else { return false };
        let at = { let p = list[i].pos; (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5, f64::from(p.2) + 0.5) };
        if crate::container::item_of(&list[i].item).is_some() {
            let item = std::mem::replace(&mut list[i].item, vec![0]);
            if !creative {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, item);
            }
            shared.players.broadcast(frame(&ItemEntityData { entity_id, stack: vec![0] }));
            sound(shared, "entity.item_frame.remove_item", list[i].pos);
            return true;
        }
        let f = list.remove(i);
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: vec![f.id] }));
        sound(shared, "entity.item_frame.break", f.pos);
        if !creative {
            if let Some(item) = crate::drops::item_named(if f.glow { "glow_item_frame" } else { "item_frame" }) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(item, 1));
            }
        }
        true
    }

    /// A firework rocket fired by a gliding player: it pulls them along for a while.
    pub fn boost(&self, shared: &Shared, rider: i32, at: (f64, f64, f64), rocket: &[u8]) {
        let id = shared.next_entity_id();
        shared.players.broadcast(frame(&SpawnObject { entity_id: id, uuid: Uuid::new_v4(), kind: FIREWORK, x: at.0, y: at.1, z: at.2, data: 0, velocity: (0.0, 0.0, 0.0), yaw: 0.0, pitch: 0.0 }));
        shared.players.broadcast(frame(&ItemEntityData { entity_id: id, stack: rocket.to_vec() }));
        shared.players.broadcast(frame(&SetEntityData { entity_id: id, entries: vec![DataEntry::OptionalUnsigned(9, Some(rider))] }));
        sound(shared, "entity.firework_rocket.launch", (at.0.floor() as i32, at.1.floor() as i32, at.2.floor() as i32));
        // One flight's worth (the plain rocket's) and a little.
        let life = 20 + (shared.drops.roll() * 12.0) as u32;
        self.rockets.lock().unwrap_or_else(|e| e.into_inner()).push(Rocket { id, life });
    }

    pub fn tick(&self, shared: &Shared) {
        self.load(shared);
        let mut rockets = self.rockets.lock().unwrap_or_else(|e| e.into_inner());
        if rockets.is_empty() {
            return;
        }
        let mut gone = Vec::new();
        for r in rockets.iter_mut() {
            r.life = r.life.saturating_sub(1);
            if r.life == 0 {
                shared.players.broadcast(frame(&EntityEvent { entity_id: r.id, event: 17 }));
                gone.push(r.id);
            }
        }
        rockets.retain(|r| r.life > 0);
        drop(rockets);
        if !gone.is_empty() {
            shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
        }
    }
}

fn sound(shared: &Shared, name: &str, at: Pos) {
    if let Some(sound) = crate::sounds::id(name) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos, volume: 1.0, pitch: 1.0 }), at.0, at.2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_takes_an_item_turns_it_and_gives_it_back() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        assert!(shared.frames.place(&shared, "item_frame", (0, -60, 1), 3));
        assert!(!shared.frames.place(&shared, "item_frame", (0, -60, 1), 3), "one frame a face");
        let id = shared.frames.list()[0].id;
        let diamond = crate::drops::stack_of(crate::drops::item_named("diamond").unwrap(), 5);
        assert_eq!(shared.frames.interact(&shared, id, &diamond), Some(true));
        assert_eq!(crate::drops::count_of(&shared.frames.list()[0].item), 1);
        assert_eq!(shared.frames.interact(&shared, id, &diamond), Some(false));
        assert_eq!(shared.frames.list()[0].rotation, 1);
        assert!(shared.frames.attack(&shared, id, false));
        assert!(crate::container::item_of(&shared.frames.list()[0].item).is_none());
        assert!(shared.frames.attack(&shared, id, false));
        assert!(shared.frames.list().is_empty());
        assert_eq!(shared.frames.interact(&shared, 12345, &diamond), None);
    }
}
