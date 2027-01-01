//! Brushing suspicious sand and gravel.
//!
//! Every half second of brushing is a stroke. Ten of them bring out what was buried in the
//! block (from the archaeology table of the structure it is in), and it turns back to plain sand
//! or gravel. Left alone half done, it settles back, two strokes every fifth of a second.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::blockentity::{BRUSHABLE_TYPE, EMPTY, Shown};
use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The strokes a block takes.
const STROKES: u8 = 10;
const SIDES: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// A block that has been brushed: how often, when that begins to wear off, when it may be
/// brushed again, and from which side.
struct Dust {
    strokes: u8,
    settles: i64,
    ready: i64,
    face: usize,
}

impl Dust {
    /// How much of the dust is off, 0 to 3.
    fn shown(&self) -> u8 {
        match self.strokes {
            0 => 0,
            1 | 2 => 1,
            3..=5 => 2,
            _ => 3,
        }
    }
}

#[derive(Default)]
pub struct Dusted(Mutex<HashMap<Pos, Dust>>);

/// How many strokes so long a brushing comes to: the first after a quarter second, then one
/// every half.
pub fn strokes_in(elapsed: std::time::Duration) -> u32 {
    (elapsed.as_millis() as u32 + 275) / 500
}

/// The table a block's item comes from where nothing says which: by the place it was buried in.
/// (Nothing is in one somebody put down.)
fn table_of(shared: &Shared, pos: Pos, plain: &str) -> Option<String> {
    // (A pack's structure says so itself.)
    if !crate::extras::get().templates().is_empty() && let Some(own) = shared.world.loot_table_at(pos) {
        return Some(own);
    }
    let table = match shared.world.structure_at(pos).as_deref() {
        Some("desert_pyramid") => "archaeology/desert_pyramid",
        Some("ocean_ruin_cold") => "archaeology/ocean_ruin_cold",
        Some("ocean_ruin_warm") => "archaeology/ocean_ruin_warm",
        Some("trail_ruins") if shared.drops.roll() < 0.25 => "archaeology/trail_ruins_rare",
        Some("trail_ruins") => "archaeology/trail_ruins_common",
        _ if !shared.world.made_with(pos).is_some_and(|s| shared.world.blocks().name_of(s).starts_with("suspicious_")) => return None,
        _ if plain == "sand" => "archaeology/desert_well",
        _ => "archaeology/trail_ruins_common",
    };
    Some(table.to_owned())
}

/// What is buried in a block. It is settled, and kept with the block, the first time it is
/// brushed (`BrushableBlockEntity.unpackLootTable`).
fn buried(shared: &Shared, who: uuid::Uuid, pos: Pos, plain: &str) -> Vec<u8> {
    let entities = shared.world.entities();
    let told = entities.shown(pos).filter(|s| s.kind == BRUSHABLE_TYPE).map(|s| s.data);
    let part = |key: &str| told.as_ref().and_then(|d| d.iter().find(|(k, _)| k == key)).map(|(_, v)| v);
    let (table, seed) = match (part("LootTable").and_then(Tag::as_str), &told) {
        (Some(table), _) => (Some(table.to_owned()), part("LootTableSeed").and_then(crate::script::snbt::number).map_or(0, |n| n as i64)),
        (None, Some(_)) => return part("item").and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| EMPTY.to_vec()),
        (None, None) => (table_of(shared, pos, plain), 0),
    };
    let item = table.and_then(|table| {
        crate::advancements::award(shared, who, "player_generates_container_loot", &crate::advancements::Event { table: Some(table.trim_start_matches("minecraft:")), ..Default::default() });
        let middle = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        let all = if seed == 0 { crate::script::loot::gift(shared, &table, middle) } else { crate::script::loot::gift_of(shared, &table, seed as u64, middle) };
        all.into_iter().next()
    });
    let data = item.as_deref().and_then(crate::blockentity::lone_item).map(|t| ("item".to_owned(), t)).into_iter().collect();
    entities.set_shown(pos, Shown { kind: BRUSHABLE_TYPE, data });
    item.unwrap_or_else(|| EMPTY.to_vec())
}

/// A stroke of the brush on a block, from the side `face`. Whether it is done: what was in it
/// comes out, and it is plain sand or gravel.
pub fn brush(shared: &Shared, (who, entity): (uuid::Uuid, i32), pos: Pos, face: u8) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let plain = match blocks.name_of(state) {
        "suspicious_sand" => "sand",
        "suspicious_gravel" => "gravel",
        _ => "",
    };
    // (Their own game plays them the sound.)
    let heard = if plain.is_empty() { "item.brush.brushing.generic".to_owned() } else { format!("item.brush.brushing.{plain}") };
    let middle = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
    if let Some(sound) = crate::sounds::id(&heard) {
        crate::sounds::near(shared, sound, titan_protocol::packets::play::sound_source::BLOCKS, middle, (1.0, 1.0), Some(entity));
    }
    if plain.is_empty() {
        return false;
    }
    let now = shared.world_ticks();
    let holds = buried(shared, who, pos, plain);
    let mut all = shared.dusted.0.lock().unwrap_or_else(|e| e.into_inner());
    let dust = all.entry(pos).or_insert(Dust { strokes: 0, settles: 0, ready: 0, face: usize::from(face.min(5)) });
    if dust.strokes == 0 {
        dust.face = usize::from(face.min(5));
    }
    dust.settles = now + 40;
    if now < dust.ready {
        return false;
    }
    dust.ready = now + 10;
    let before = dust.shown();
    dust.strokes += 1;
    if dust.strokes < STROKES {
        let shown = dust.shown();
        let peeks = (before == 0).then_some(dust.face);
        drop(all);
        if shown != before {
            let _ = shared.edit_block(pos, blocks.changed(state, &[("dusted", &shown.to_string())]));
        }
        // What is in it peeks out of that side.
        if let Some(face) = peeks {
            let mut says = vec![("hit_direction".to_owned(), Tag::Int(face as i32))];
            says.extend(crate::blockentity::lone_item(&holds).map(|item| ("item".to_owned(), item)));
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEntityData { pos, kind: BRUSHABLE_TYPE, nbt: crate::nbt::write_network(&Tag::Compound(says)) }), pos.0, pos.2);
        }
        return false;
    }
    let face = SIDES[dust.face];
    all.remove(&pos);
    drop(all);
    shared.world.entities().forget_data(pos);
    let at = (middle.0 + f64::from(face.0), middle.1 + f64::from(face.1) + 0.125, middle.2 + f64::from(face.2));
    if crate::container::item_of(&holds).is_some() {
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), at, (0.0, 0.0, 0.0), holds, 0);
    }
    shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 3008, pos, data: i32::from(state) }), pos.0, pos.2);
    if let Some(plain) = blocks.state_of(plain) {
        let _ = shared.edit_block(pos, plain);
    }
    true
}

/// Lets what was left half brushed settle back.
pub fn tick(shared: &Shared, now: i64) {
    let mut settled = Vec::new();
    {
        let mut all = shared.dusted.0.lock().unwrap_or_else(|e| e.into_inner());
        if now % 2 != 0 || all.is_empty() {
            return;
        }
        let blocks = shared.world.blocks();
        all.retain(|pos, dust| {
            // (Out of reach nothing happens to it.)
            let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return true };
            if !blocks.name_of(state).starts_with("suspicious_") {
                return false;
            }
            if dust.strokes > 0 && now >= dust.settles {
                let before = dust.shown();
                dust.strokes = dust.strokes.saturating_sub(2);
                dust.settles = now + 4;
                if dust.shown() != before {
                    settled.push((*pos, blocks.changed(state, &[("dusted", &dust.shown().to_string())])));
                }
            }
            true
        });
    }
    for (pos, state) in settled {
        let _ = shared.edit_block(pos, state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        Shared::new(config, Default::default()).unwrap()
    }

    #[test]
    fn brushing_takes_ten_strokes_and_settles_back_if_left() {
        let shared = flat();
        let pos = (2, -60, 2);
        let blocks = shared.world.blocks();
        shared.edit_block(pos, blocks.state_of("suspicious_sand").unwrap()).unwrap();
        shared.world.entities().set_shown(pos, Shown { kind: BRUSHABLE_TYPE, data: vec![("LootTable".to_owned(), Tag::String("minecraft:archaeology/desert_pyramid".to_owned()))] });
        let at = |ticks: i64| shared.age_for_tests(ticks);
        let shown = || blocks.property(shared.world.block_at(2, -60, 2).unwrap(), "dusted").unwrap_or("none").to_owned();
        let stroke = || brush(&shared, (uuid::Uuid::nil(), 1), pos, 1);
        for (n, dust) in ["1", "1", "2", "2"].iter().enumerate() {
            at(100 + n as i64 * 10);
            assert!(!stroke());
            // (Too soon after the last is no stroke.)
            assert!(!stroke());
            assert_eq!(shown(), *dust, "after {} strokes", n + 1);
        }
        // Left alone two seconds, it settles, two strokes at a time.
        tick(&shared, 168);
        assert_eq!(shown(), "2");
        tick(&shared, 170);
        assert_eq!(shown(), "1");
        tick(&shared, 172);
        assert_eq!(shown(), "1");
        tick(&shared, 174);
        assert_eq!(shown(), "0");
        for n in 1..=10 {
            at(200 + n * 10);
            assert_eq!(stroke(), n == 10);
        }
        assert_eq!(blocks.name_of(shared.world.block_at(2, -60, 2).unwrap()), "sand");
        assert!(!shared.drops.positions().is_empty(), "something was buried in it");
        assert_eq!([200, 230, 720, 730, 4730].map(|ms| strokes_in(std::time::Duration::from_millis(ms))), [0, 1, 1, 2, 10]);
    }

    /// What lies about, which is then taken away.
    fn lying(shared: &Shared) -> Vec<String> {
        shared.drops.seen().into_iter().filter_map(|(id, ..)| {
            let s = shared.drops.stack(id)?;
            crate::things::remove(shared, id);
            Some(crate::drops::item_name(crate::container::item_of(&s)?)?.to_owned())
        }).collect()
    }

    #[test]
    fn what_is_told_to_be_buried_comes_out() {
        let shared = crate::script::tests::flat(None);
        let say = |line: &str| crate::script::tests::say(&shared, line).unwrap_or_else(|e| panic!("{line}: {e}"));
        let pos = (2, -60, 2);
        let blocks = shared.world.blocks();
        let mut now = 100;
        let mut brushed = || {
            (0..10).for_each(|_| {
                now += 10;
                shared.age_for_tests(now);
                brush(&shared, (uuid::Uuid::nil(), 1), pos, 1);
            });
            assert_eq!(blocks.name_of(shared.world.block_at(2, -60, 2).unwrap()), "sand");
            assert!(shared.world.entities().shown(pos).is_none(), "its data goes with it");
            lying(&shared)
        };
        say("setblock 2 -60 2 suspicious_sand{item:{id:\"minecraft:emerald\",count:1}}");
        assert_eq!(brushed(), ["emerald"]);
        say("setblock 2 -60 2 suspicious_sand{LootTable:\"minecraft:archaeology/desert_pyramid\",LootTableSeed:5L}");
        brush(&shared, (uuid::Uuid::nil(), 1), pos, 1);
        // Settled with the first stroke, and kept: brushing it again later finds the same.
        let data = crate::script::data::block_nbt(&shared, pos).unwrap();
        let item = data.get("item").and_then(|i| i.get("id")).and_then(Tag::as_str).unwrap().to_owned();
        assert!(data.get("LootTable").is_none());
        assert_eq!(brushed(), [item.trim_start_matches("minecraft:")]);
        say("setblock 2 -60 2 suspicious_sand");
        assert!(brushed().is_empty(), "nobody buried anything in this one");
    }
}
