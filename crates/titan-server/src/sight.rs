//! What each player's game is told of, by how far it is, as the game's `ChunkMap` keeps count of
//! it: the chunks round them, as far as they and the server would have it, and in those the
//! creatures, players and loose things, each kind as far as the game shows it. What gets too far
//! away is taken from their game, and shown afresh when it is near again: it may have been
//! shorn, dressed or set alight in the meantime, and only those near are told of that.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use titan_protocol::encode_typed;
use titan_protocol::packets::play::{RemoveEntities, SetPassengers, bundled};
use uuid::Uuid;

use crate::players::frame;
use crate::state::Shared;
use crate::world::ChunkHash;

type Chunk = (i32, i32);
type Ids = HashSet<i32, ChunkHash>;

/// Every so many ticks it is looked at who sees what.
const EVERY: i64 = 3;
/// And every so many, what is gone for good is forgotten.
const TIDY: i64 = 600;

/// Whether a player in `center` who sees `radius` chunks far has a chunk
/// (`ChunkTrackingView.isWithinDistance`): one more than that each way, as a chunk is only
/// drawn once those next to it are there, and without the corners.
pub fn has(center: Chunk, radius: i32, chunk: Chunk) -> bool {
    let off = |a: i32, b: i32| i64::from(((a - b).abs() - 2).max(0));
    let (dx, dz) = (off(chunk.0, center.0), off(chunk.1, center.1));
    dx * dx + dz * dz < i64::from(radius) * i64::from(radius)
}

/// All the chunks such a player has, the nearest first.
pub fn chunks(center: Chunk, radius: i32) -> Vec<Chunk> {
    let far = radius + 1;
    let mut all: Vec<Chunk> = (-far..=far).flat_map(|dx| (-far..=far).map(move |dz| (center.0 + dx, center.1 + dz))).filter(|c| has(center, radius, *c)).collect();
    all.sort_by_key(|c| (c.0 - center.0).pow(2) + (c.1 - center.1).pow(2));
    all
}

/// How many chunks far the game shows a kind of thing (`EntityType.clientTrackingRange`).
pub fn far(kind: &str) -> i32 {
    match kind {
        "arrow" | "spectral_arrow" | "trident" | "snowball" | "ice_ball" | "egg" | "ender_pearl" | "eye_of_ender" | "experience_bottle" | "splash_potion" | "lingering_potion" | "fireball" | "small_fireball" | "dragon_fireball" | "wind_charge"
        | "breeze_wind_charge" | "wither_skull" | "llama_spit" | "firework_rocket" | "fishing_bobber" | "cod" | "salmon" | "pufferfish" | "tropical_fish" => 4,
        "bat" | "dolphin" => 5,
        "item" | "experience_orb" | "evoker_fangs" => 6,
        "allay" | "bee" | "blaze" | "bogged" | "cat" | "cave_spider" | "creaking" | "creeper" | "drowned" | "enderman" | "endermite" | "evoker" | "fox" | "frostbite" | "guardian" | "hoglin" | "husk" | "illusioner" | "mule" | "ominous_item_spawner"
        | "parched" | "parrot" | "phantom" | "piglin" | "piglin_brute" | "pillager" | "rabbit" | "shulker_bullet" | "silverfish" | "skeleton" | "snow_golem" | "spider" | "squid" | "stray" | "vex" | "vindicator" | "witch" | "wither_skeleton" | "zoglin"
        | "zombie" | "zombie_villager" | "zombified_piglin" => 8,
        "end_crystal" | "lightning_bolt" | "warden" => 16,
        "player" | "mannequin" => 32,
        _ if kind.ends_with("minecart") => 8,
        _ => 10,
    }
}

/// A player who looks.
pub struct Viewer {
    pub id: i32,
    /// Where, from above.
    pub at: (f64, f64),
    /// How many chunks far they see.
    pub sight: i32,
}

/// What has been taken from each player's game (by their entity id) for being too far away.
/// What is not in here they have been shown: whatever comes into the world is shown to everyone.
#[derive(Default)]
pub struct Sight(Mutex<HashMap<i32, Ids>>);

struct Eyes {
    viewer: Viewer,
    center: Chunk,
    away: Ids,
    gone: Vec<i32>,
    /// What came back into sight, and what shows it.
    back: Vec<i32>,
    out: Vec<u8>,
}

/// One look at everything in a dimension.
pub struct Look {
    eyes: Vec<Eyes>,
    /// How far everything is shown, of a hundred.
    percent: i32,
    hidden: HashSet<(i32, i32)>,
    /// Everything there is, when what is gone is to be forgotten.
    there: Option<Ids>,
}

impl Look {
    /// One thing: whoever it is too far from now loses it, whoever it is near again is shown it.
    pub fn at(&mut self, id: i32, chunks: i32, pos: (f64, f64), show: &mut dyn FnMut(&mut Vec<u8>)) {
        if let Some(there) = &mut self.there {
            there.insert(id);
        }
        let range = f64::from(chunks * 16 * self.percent / 100);
        let chunk = (pos.0.floor() as i32 >> 4, pos.1.floor() as i32 >> 4);
        let mut shown: Option<Vec<u8>> = None;
        for e in self.eyes.iter_mut().filter(|e| e.viewer.id != id) {
            let range = range.min(f64::from(e.viewer.sight * 16));
            let sees = (e.viewer.at.0 - pos.0).powi(2) + (e.viewer.at.1 - pos.1).powi(2) <= range * range && has(e.center, e.viewer.sight, chunk);
            if !sees {
                if e.away.insert(id) {
                    e.gone.push(id);
                }
            } else if e.away.contains(&id) && !(!self.hidden.is_empty() && self.hidden.contains(&(e.viewer.id, id))) {
                e.away.remove(&id);
                e.back.push(id);
                e.out.extend_from_slice(shown.get_or_insert_with(|| {
                    let mut out = Vec::new();
                    show(&mut out);
                    out
                }));
            }
        }
    }

    /// Who is on `vehicle`, for those who were just shown it or one of them.
    pub fn on(&mut self, vehicle: i32, riders: &[i32]) {
        for e in self.eyes.iter_mut().filter(|e| !e.back.is_empty() && !e.away.contains(&vehicle)) {
            if e.back.iter().any(|b| *b == vehicle || riders.contains(b)) {
                let _ = encode_typed(&mut e.out, &SetPassengers { vehicle, passengers: riders.to_vec() });
            }
        }
    }

    /// Whether an entity id is a player's.
    pub fn player(&self, id: i32) -> bool {
        self.eyes.iter().any(|e| e.viewer.id == id)
    }

    /// Whether anyone was just shown something.
    pub fn any(&self) -> bool {
        self.eyes.iter().any(|e| !e.back.is_empty())
    }

    fn came_back(&self, id: i32) -> bool {
        self.eyes.iter().any(|e| e.back.contains(&id))
    }
}

impl Sight {
    /// Looks at who sees what in a dimension now, and tells them.
    pub fn look(&self, shared: &Shared, ticks: i64) {
        if ticks % EVERY != 0 {
            return;
        }
        let viewers = shared.players.viewers();
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if viewers.is_empty() {
            kept.clear();
            return;
        }
        let mut was = std::mem::take(&mut *kept);
        let eyes = viewers.into_iter().map(|viewer| Eyes { center: (viewer.at.0.floor() as i32 >> 4, viewer.at.1.floor() as i32 >> 4), away: was.remove(&viewer.id).unwrap_or_default(), viewer, gone: Vec::new(), back: Vec::new(), out: Vec::new() }).collect();
        let mut look = Look { eyes, percent: shared.live.entity_broadcast_range_percentage() as i32, hidden: shared.players.hidden(), there: (ticks % TIDY == 0).then(Ids::default) };
        shared.players.looked_at(&mut look);
        let mut creatures: Vec<(i32, Uuid)> = Vec::new();
        shared.mobs.looked_at(&mut look, &mut creatures);
        crate::things::looked_at(shared, &mut look);
        // What commands made of the creatures' attributes, and the leads between all of them.
        if look.any() {
            creatures.retain(|c| look.came_back(c.0));
            for (id, uuid) in creatures {
                if let Some(packet) = shared.script.attribute_packet(uuid, id, &|n| shared.mobs.usual(id, n)) {
                    look.eyes.iter_mut().filter(|e| e.back.contains(&id)).for_each(|e| e.out.extend_from_slice(&packet));
                }
            }
            let mut leads = Vec::new();
            shared.mobs.lead_packets(&shared.players, &shared.vehicles.boats(), &mut leads);
            look.eyes.iter_mut().filter(|e| !e.back.is_empty()).for_each(|e| e.out.extend_from_slice(&leads));
        }
        let there = look.there;
        for mut e in look.eyes {
            if !e.gone.is_empty() {
                shared.players.send_here(e.viewer.id, frame(&RemoveEntities { entity_ids: e.gone }));
            }
            if !e.out.is_empty() {
                shared.players.send_here(e.viewer.id, e.out.into());
            }
            if let Some(there) = &there {
                e.away.retain(|id| there.contains(id));
            }
            if !e.away.is_empty() {
                kept.insert(e.viewer.id, e.away);
            }
        }
    }
}

/// Shows something taken in at one go.
pub fn at_once(out: &mut Vec<u8>, show: impl FnOnce(&mut Vec<u8>) -> Result<(), titan_protocol::ProtocolError>) {
    let _ = bundled(out, show);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_has_the_chunks_the_game_would_send() {
        // (Counted with the game's own formula.)
        assert_eq!([2, 4, 10, 16, 32].map(|r| chunks((3, -7), r).len()), [49, 117, 473, 1057, 3725]);
        assert!(has((0, 0), 10, (11, 0)) && !has((0, 0), 10, (12, 0)) && !has((0, 0), 10, (10, 10)));
        assert_eq!(chunks((3, -7), 4)[0], (3, -7));
    }

    #[test]
    fn what_is_far_goes_and_comes_back_as_it_is_then() {
        use titan_protocol::Packet;
        let shared = crate::script::tests::flat(None);
        crate::script::tests::player(&shared, "Amy", (0.5, -60.0, 0.5));
        let amy = shared.players.entity_of("Amy").unwrap().0;
        shared.world.block_at(100, 0, 0);
        crate::script::tests::say(&shared, "summon sheep 100.0 -60 0.5 {NoAI:1b,Sheared:0b}").unwrap();
        crate::script::tests::say(&shared, "summon item 0.5 -60 5.5 {Item:{id:\"minecraft:stone\",count:1}}").unwrap();
        let mut heard = shared.players.subscribe();
        let mut told = || {
            let mut out = Vec::new();
            while let Ok(m) = heard.try_recv() {
                if m.only == Some(amy) {
                    out.push(m.frame);
                }
            }
            out
        };
        // Near enough: nothing to tell.
        shared.sight.look(&shared, 0);
        assert!(told().is_empty());
        // At four chunks' sight it is out of it, once.
        shared.players.set_sight(shared.players.uuid_of("Amy").unwrap().0, 4);
        shared.sight.look(&shared, 3);
        let gone = told();
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0][1], RemoveEntities::ID as u8);
        shared.sight.look(&shared, 6);
        assert!(told().is_empty());
        // Shorn meanwhile, it is shown shorn when it is near again.
        crate::script::tests::say(&shared, "data merge entity @e[type=sheep,limit=1] {Sheared:1b}").unwrap();
        told();
        shared.players.set_sight(shared.players.uuid_of("Amy").unwrap().0, 10);
        shared.sight.look(&shared, 9);
        let back = told().concat();
        // (Its wool: place 18 or so, a byte, the shorn bit.)
        assert!(back.windows(2).any(|w| w == [0, 0x10]), "{back:?}");
        // One a plugin has hidden is not shown again.
        let (who, id) = (shared.players.uuid_of("Amy").unwrap().0, shared.mobs.names_now()[0].0);
        shared.players.set_sight(who, 4);
        shared.sight.look(&shared, 12);
        shared.players.hide(amy, id, true);
        shared.players.set_sight(who, 10);
        told();
        shared.sight.look(&shared, 15);
        assert!(told().is_empty());
        shared.players.hide(amy, id, false);
        shared.sight.look(&shared, 18);
        assert_eq!(told().len(), 1);
    }
}
