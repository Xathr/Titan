//! Brushing suspicious sand and gravel.
//!
//! Every half second of brushing is a stroke. Ten of them bring out what was buried in the
//! block (from the archaeology table of the structure it is in), and it turns back to plain sand
//! or gravel. Left alone half done, it settles back, two strokes every fifth of a second.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The strokes a block takes.
const STROKES: u8 = 10;
const SIDES: [Pos; 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

/// A block that has been brushed: how often, when that begins to wear off, when it may be
/// brushed again, from which side, and what is in it.
struct Dust {
    strokes: u8,
    settles: i64,
    ready: i64,
    face: usize,
    holds: Vec<Vec<u8>>,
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

/// What a command put in a suspicious block, if anything.
fn said(shared: &Shared, pos: Pos) -> Option<crate::blockentity::Shown> {
    let shown = shared.world.entities().shown(pos)?;
    (shown.kind == crate::blockentity::kind_number("brushable_block")? as i32).then_some(shown)
}

/// Remembers the strokes made (or forgets what came out), so commands see them too.
fn keep_brushes(shared: &Shared, pos: Pos, strokes: Option<u8>) {
    let entities = shared.world.entities();
    let Some(mut shown) = said(shared, pos) else { return };
    match strokes {
        Some(n) => crate::script::snbt::put(&mut shown.data, "brushes", Tag::Int(i32::from(n))),
        None => shown.data.retain(|(k, _)| !matches!(k.as_str(), "brushes" | "loot_table" | "item")),
    }
    entities.set_shown(pos, shown);
}

/// What is buried in a block, by the place it was buried in.
fn buried(shared: &Shared, who: uuid::Uuid, pos: Pos, plain: &str) -> Vec<Vec<u8>> {
    // (A command or a pack's structure may say so itself.)
    let own = if crate::extras::get().templates().is_empty() { None } else { shared.world.loot_table_at(pos) };
    let told = said(shared, pos).and_then(|s| s.data.into_iter().find(|(k, _)| k == "loot_table")).and_then(|(_, v)| v.as_str().map(str::to_owned));
    let place = shared.world.structure_at(pos);
    let table = match told.as_deref().or(own.as_deref()) {
        Some(t) => t.to_owned(),
        None => match place.as_deref() {
            Some("desert_pyramid") => "archaeology/desert_pyramid".to_owned(),
            Some("ocean_ruin_cold") => "archaeology/ocean_ruin_cold".to_owned(),
            Some("ocean_ruin_warm") => "archaeology/ocean_ruin_warm".to_owned(),
            Some("trail_ruins") if shared.drops.roll() < 0.25 => "archaeology/trail_ruins_rare".to_owned(),
            Some("trail_ruins") => "archaeology/trail_ruins_common".to_owned(),
            _ if plain == "sand" => "archaeology/desert_well".to_owned(),
            _ => "archaeology/trail_ruins_common".to_owned(),
        },
    };
    crate::advancements::award(shared, who, "player_generates_container_loot", &crate::advancements::Event { table: Some(table.trim_start_matches("minecraft:")), ..Default::default() });
    crate::script::loot::gift(shared, &table, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5))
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
    let told = said(shared, pos);
    let told_item = || told.as_ref().and_then(|s| s.data.iter().find(|(k, _)| k == "item").map(|(_, v)| v.clone()));
    let start = told.as_ref().and_then(|s| s.data.iter().find(|(k, _)| k == "brushes")).and_then(|(_, v)| v.as_int()).unwrap_or(0).clamp(0, i32::from(STROKES)) as u8;
    let known = shared.dusted.0.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&pos);
    let fresh = if known { Vec::new() } else { buried(shared, who, pos, plain) };
    let mut all = shared.dusted.0.lock().unwrap_or_else(|e| e.into_inner());
    let dust = all.entry(pos).or_insert(Dust { strokes: start, settles: 0, ready: 0, face: usize::from(face.min(5)), holds: fresh });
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
        let strokes = dust.strokes;
        let peeks = (before == 0).then(|| (dust.face, dust.holds.first().cloned().unwrap_or_default()));
        drop(all);
        keep_brushes(shared, pos, Some(strokes));
        if shown != before {
            let _ = shared.edit_block(pos, blocks.changed(state, &[("dusted", &shown.to_string())]));
        }
        // What is in it peeks out of that side.
        if let Some((face, holds)) = peeks {
            let mut says = vec![("hit_direction".to_owned(), Tag::Int(face as i32))];
            says.extend(told_item().or_else(|| crate::blockentity::lone_item(&holds)).map(|item| ("item".to_owned(), item)));
            if let Some(kind) = crate::blockentity::kind_number("brushable_block") {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::BlockEntityData { pos, kind: kind as i32, nbt: crate::nbt::write_network(&Tag::Compound(says)) }), pos.0, pos.2);
            }
        }
        return false;
    }
    let (face, holds) = (SIDES[dust.face], std::mem::take(&mut dust.holds));
    all.remove(&pos);
    drop(all);
    keep_brushes(shared, pos, None);
    let at = (middle.0 + f64::from(face.0), middle.1 + f64::from(face.1) + 0.125, middle.2 + f64::from(face.2));
    for stack in holds {
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), at, (0.0, 0.0, 0.0), stack, 0);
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
                    settled.push((*pos, blocks.changed(state, &[("dusted", &dust.shown().to_string())]), dust.strokes));
                }
            }
            true
        });
    }
    for (pos, state, strokes) in settled {
        keep_brushes(shared, pos, Some(strokes));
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

    #[test]
    fn commands_choose_what_is_brushed_out() {
        let shared = crate::script::tests::flat(None);
        let say = |line: &str| crate::script::tests::say(&shared, line).unwrap_or_else(|e| panic!("{line}: {e}"));
        let pos = (2, -60, 2);
        say("setblock 2 -60 2 suspicious_sand");
        say("data modify block 2 -60 2 loot_table set value \"minecraft:archaeology/desert_pyramid\"");
        say("data modify block 2 -60 2 brushes set value 8");
        assert_eq!(say("data get block 2 -60 2 brushes"), 8);
        let table = shared.world.entities().shown(pos).unwrap().data.into_iter().find(|(k, _)| k == "loot_table").unwrap().1;
        assert_eq!(table.as_str(), Some("minecraft:archaeology/desert_pyramid"));
        let at = |ticks: i64| shared.age_for_tests(ticks);
        let brush = || brush(&shared, (uuid::Uuid::nil(), 1), pos, 1);
        at(100);
        assert!(!brush(), "the ninth stroke does not finish it");
        assert_eq!(say("data get block 2 -60 2 brushes"), 9);
        at(110);
        assert!(brush(), "the tenth stroke brings out what the command put there");
        assert_eq!(shared.world.blocks().name_of(shared.world.block_at(2, -60, 2).unwrap()), "sand");
        assert!(!shared.drops.positions().is_empty(), "something came out");
        assert!(shared.world.entities().shown(pos).is_none(), "its brushed-out data is gone");
    }
}
