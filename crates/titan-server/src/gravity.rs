//! Sand, gravel and the other blocks that fall when nothing holds them up.
//!
//! A block that starts to fall is taken out of the world and falls as an entity
//! (`FallingBlockEntity`): it goes where the game's would, carries on past ledges, is thrown
//! by explosions, and where it comes down it is a block again, or breaks if it cannot be.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, LevelEvent, RemoveEntities};

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing};
use crate::world::low_y;

type Pos = (i32, i32, i32);

const SIZE: (f64, f64) = (0.98, 0.98);

/// A block on its way down.
pub struct Fall {
    core: Core,
    block: u16,
    time: i32,
    /// Whether it leaves an item when it cannot be put down, and whether it never is put down.
    drops: bool,
    cancelled: bool,
    /// Whether it hurts what it lands on: so much for each block it fell, up to so much.
    hurts: bool,
    each: f32,
    most: i32,
    start: Pos,
    /// What the block held.
    data: Option<Tag>,
}

crate::things::has_core!(Fall);

/// All of them in a dimension.
#[derive(Default)]
pub struct Falling(Mutex<Vec<Fall>>);

impl Falling {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Fall>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Dripstone and its like.
fn spike(name: &str) -> bool {
    matches!(name, "pointed_dripstone" | "sulfur_spike" | "icicle")
}

/// Whether a block of this name falls.
pub fn falls(name: &str) -> bool {
    matches!(name, "sand" | "red_sand" | "gravel" | "suspicious_sand" | "suspicious_gravel" | "anvil" | "chipped_anvil" | "damaged_anvil" | "dragon_egg") || spike(name) || name.ends_with("_concrete_powder")
}

/// Whether a block can be put where this one is.
fn gives_way(shared: &Shared, state: u16) -> bool {
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    blocks.is_air(state) || blocks.liquid_of(state).is_some() || name == "bubble_column" || name == "soul_fire" || (crate::building::replaceable(name) && (name != "snow" || blocks.property(state, "layers") == Some("1")))
}

/// Whether a block falls into this one (`FallingBlock.isFree`).
fn open(shared: &Shared, pos: Pos) -> bool {
    shared.world.block_at_resident(pos.0, pos.1, pos.2).is_some_and(|s| gives_way(shared, s))
}

/// The concrete a powder becomes, if there is water at it.
fn hardened(shared: &Shared, pos: Pos, state: u16) -> Option<u16> {
    let blocks = shared.world.blocks();
    let hard = blocks.name_of(state).strip_suffix("_powder")?;
    let wet = |s: u16| blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
    let at = |d: Pos| shared.world.block_at_resident(pos.0 + d.0, pos.1 + d.1, pos.2 + d.2);
    let touches = at((0, 0, 0)).is_some_and(wet) || [(0, 1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)].into_iter().any(|d| at(d).is_some_and(|s| wet(s) && !crate::physics::face_full(s, (-d.0, -d.1, -d.2))));
    touches.then(|| blocks.state_of(hard)).flatten()
}

/// Concrete powder at `pos` hardens if there is water by it.
pub fn harden(shared: &Shared, pos: Pos) {
    if let Some(hard) = shared.world.block_at_resident(pos.0, pos.1, pos.2).and_then(|s| hardened(shared, pos, s)) {
        let _ = shared.edit_block(pos, hard);
    }
}

/// Water has come to `pos`: powder round it hardens.
pub fn wetted(shared: &Shared, pos: Pos) {
    for d in [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        harden(shared, (pos.0 + d.0, pos.1 + d.1, pos.2 + d.2));
    }
}

/// A spike pointing down.
pub fn hangs(blocks: &crate::world::WorldBlocks, state: u16) -> bool {
    spike(blocks.name_of(state)) && blocks.property(state, "vertical_direction") == Some("down")
}

/// Lets the block at `pos` fall if it is one that does and nothing is under it.
pub fn check(shared: &Shared, pos: Pos) {
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    if spike(name) {
        // One hanging down falls with nothing left holding it up, and all that hangs from it too.
        let hangs = |s: u16| hangs(blocks, s);
        let held = shared.world.block_at_resident(pos.0, pos.1 + 1, pos.2).is_none_or(|s| hangs(s) || crate::support::sturdy(s, (0, -1, 0)));
        if !hangs(state) || held {
            return;
        }
        return hanging_falls(shared, pos);
    }
    if !falls(name) || pos.1 <= low_y() || !open(shared, (pos.0, pos.1 - 1, pos.2)) {
        return;
    }
    start(shared, pos, state, name.ends_with("anvil").then_some((2.0, 40)), name.starts_with("suspicious"));
}

/// A spike comes down from `pos` on, down to its tip.
pub fn hanging_falls(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    let hangs = |s: u16| hangs(blocks, s);
    let mut at = pos;
    while let Some(s) = shared.world.block_at_resident(at.0, at.1, at.2).filter(|s| hangs(*s)) {
        let tip = blocks.property(s, "thickness").is_some_and(|t| t.starts_with("tip"));
        let size = (1 + pos.1 - at.1).max(6) as f32;
        start(shared, at, s, tip.then_some((size, 40)), false);
        if tip {
            break;
        }
        at.1 -= 1;
    }
}

/// Scaffolding too far out comes down.
pub fn let_go(shared: &Shared, pos: Pos, state: u16) {
    start(shared, pos, state, None, false);
}

fn start(shared: &Shared, pos: Pos, state: u16, hurts: Option<(f32, i32)>, cancelled: bool) {
    let blocks = shared.world.blocks();
    if shared.take_block(pos).is_err() {
        return;
    }
    let dry = if blocks.property(state, "waterlogged") == Some("true") { blocks.changed(state, &[("waterlogged", "false")]) } else { state };
    let core = Core::new(shared, (f64::from(pos.0) + 0.5, f64::from(pos.1), f64::from(pos.2) + 0.5), (0.0, 0.0, 0.0));
    let (each, most) = hurts.unwrap_or((0.0, 40));
    let mut f = Fall { core, block: dry, time: 0, drops: true, cancelled, hurts: hurts.is_some(), each, most, start: pos, data: None };
    things::born(shared, &mut f);
    shared.falling.list().push(f);
}

/// Moves every block that is falling, and puts down those that have landed.
pub fn tick(shared: &Shared) {
    let mut gone = Vec::new();
    let mut i = 0;
    loop {
        // (One that lands is a block before the next moves, which may come down on it.)
        let mut landed = {
            let mut list = shared.falling.list();
            while i < list.len() && !(list[i].awake(shared) && list[i].moves(shared)) {
                i += 1;
            }
            if i >= list.len() {
                break;
            }
            list.remove(i)
        };
        landed.lands(shared);
        gone.push(landed.id);
    }
    if !gone.is_empty() {
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: gone }));
    }
}

impl Fall {
    /// Its movement. Whether that is over.
    fn moves(&mut self, shared: &Shared) -> bool {
        self.time += 1;
        if !self.floats() {
            self.vel.1 -= 0.04;
        }
        let from = self.pos;
        if let Some(fell) = self.slide(shared, SIZE, 0.0) {
            self.fall = fell;
        }
        let blocks = shared.world.blocks();
        // Frogspawn it comes through is gone.
        let (x, z) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        for y in (self.pos.1.floor() as i32..=from.1.floor() as i32).rev() {
            if let Some(spawn) = shared.world.block_at_resident(x, y, z).filter(|s| blocks.name_of(*s) == "frogspawn") {
                shared.players.broadcast_near(frame(&LevelEvent { event: LevelEvent::BLOCK_BROKEN, pos: (x, y, z), data: i32::from(spawn) }), x, z);
                let _ = shared.edit_block((x, y, z), 0);
            }
        }
        let powder = blocks.name_of(self.block).ends_with("_concrete_powder");
        let wet = |p: Pos| shared.world.block_at_resident(p.0, p.1, p.2).and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
        // Powder stops at the first water it comes to, however fast it falls.
        if powder {
            let steps = ((from.1 - self.pos.1).abs().ceil() as i32).max(1);
            for n in 1..=steps {
                let part = f64::from(n) / f64::from(steps);
                let at = (self.pos.0.floor() as i32, (from.1 + (self.pos.1 - from.1) * part).floor() as i32, self.pos.2.floor() as i32);
                if wet(at) {
                    self.pos.1 = f64::from(at.1);
                    return true;
                }
            }
        }
        if self.on_ground {
            // On a block a piston is moving it waits, bouncing, until that has settled.
            let c = self.cell();
            if shared.world.block_at_resident(c.0, c.1, c.2).is_none_or(|s| blocks.name_of(s) != "moving_piston") {
                return true;
            }
            self.vel = (self.vel.0 * 0.7, self.vel.1 * -0.5, self.vel.2 * 0.7);
        }
        let y = self.cell().1;
        if self.lost(shared) || (self.time > 100 && (y <= shared.limits().0 || y > shared.limits().1)) || self.time > 600 {
            self.time = i32::MAX;
            return true;
        }
        self.vel = (self.vel.0 * 0.98, self.vel.1 * 0.98, self.vel.2 * 0.98);
        if self.time % 20 == 0 {
            self.tell(shared);
        }
        false
    }

    /// Comes down: hurts those under it, and is a block again if it can be.
    fn lands(&mut self, shared: &Shared) {
        let blocks = shared.world.blocks();
        let pos = self.cell();
        if self.time == i32::MAX {
            return self.breaks_up(shared, pos);
        }
        self.crushes(shared);
        if self.cancelled {
            return self.shatters(shared, pos);
        }
        let name = blocks.name_of(self.block);
        let there = shared.world.block_at_resident(pos.0, pos.1, pos.2);
        let hard = hardened(shared, pos, self.block);
        let falls_on = hard.is_none() && open(shared, (pos.0, pos.1 - 1, pos.2)) && pos.1 > low_y();
        if spike(name) || falls_on || !there.is_some_and(|s| gives_way(shared, s)) {
            return self.breaks_up(shared, pos);
        }
        let wet = there.is_some_and(|s| crate::fluid::holds_water(blocks, s)) && blocks.property(self.block, "waterlogged").is_some();
        let state = hard.unwrap_or(if wet { blocks.changed(self.block, &[("waterlogged", "true")]) } else { self.block });
        if shared.edit_block(pos, state).is_err() {
            return self.breaks_up(shared, pos);
        }
        // (Drawn at once, so that it does not blink out while the game makes the ground anew.)
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::AddTransientBlock { pos, state: i32::from(state) }), pos.0, pos.2);
        if name.ends_with("anvil") {
            shared.players.broadcast_near(frame(&LevelEvent { event: 1031, pos, data: 0 }), pos.0, pos.2);
        }
        if let Some(Tag::Compound(mine)) = &self.data {
            if let Some(Tag::Compound(mut all)) = crate::script::data::block_nbt(shared, pos) {
                for (k, v) in mine {
                    crate::script::snbt::put(&mut all, k, v.clone());
                }
                crate::script::data::set_block_nbt(shared, pos, &Tag::Compound(all));
            }
        }
    }

    /// Those it comes down on are hurt by how far it fell; an anvil may be chipped by it.
    fn crushes(&mut self, shared: &Shared) {
        let past = (self.fall - 1.0).ceil();
        if !self.hurts || past < 0.0 {
            return;
        }
        let blocks = shared.world.blocks();
        let name = blocks.name_of(self.block);
        let cause = if name.ends_with("anvil") { "falling_anvil" } else if spike(name) { "falling_stalactite" } else { "falling_block" };
        let damage = (past * f64::from(self.each)).floor().min(f64::from(self.most)) as f32;
        if damage > 0.0 {
            let at = self.pos;
            let inside = |p: things::V3, half: f64, height: f64| (p.0 - at.0).abs() < 0.49 + half && (p.2 - at.2).abs() < 0.49 + half && p.1 < at.1 + 0.98 && p.1 + height > at.1;
            for (uuid, p) in shared.players.targets() {
                if inside(p, 0.3, 1.8) {
                    shared.players.harm_player(uuid, damage, cause);
                }
            }
            for (id, p, width, height) in shared.mobs.boxes() {
                if inside(p, width / 2.0, height) {
                    shared.mobs.shot(shared, id, (p.0, p.1 + height + 1.0, p.2), (None, 0), damage, (cause, "falling_block"));
                }
            }
        }
        if name.ends_with("anvil") && damage > 0.0 && shared.drops.roll() < 0.05 + past * 0.05 {
            let worse = match name {
                "anvil" => "chipped_anvil",
                "chipped_anvil" => "damaged_anvil",
                _ => {
                    self.cancelled = true;
                    return;
                }
            };
            let facing = blocks.property(self.block, "facing").unwrap_or("north");
            self.block = blocks.state_of(worse).map_or(self.block, |w| blocks.changed(w, &[("facing", facing)]));
        }
    }

    /// The noise and dust of one that goes to pieces.
    fn shatters(&self, shared: &Shared, pos: Pos) {
        let name = shared.world.blocks().name_of(self.block);
        let near = |event: i32, data: i32| shared.players.broadcast_near(frame(&LevelEvent { event, pos, data }), pos.0, pos.2);
        if name.ends_with("anvil") {
            near(1029, 0);
        } else if spike(name) {
            near(1045, 0);
        } else if name.starts_with("suspicious") {
            near(2001, i32::from(self.block));
        }
    }

    /// It cannot be a block here: it leaves an item, if it is one that does.
    fn breaks_up(&self, shared: &Shared, pos: Pos) {
        if !self.drops || !shared.rules.on(crate::gamerules::rule::ENTITY_DROPS) {
            return;
        }
        self.shatters(shared, pos);
        if let Some(item) = crate::drops::item_of_block(shared.world.blocks().name_of(self.block)) {
            shared.drops.spawn(&shared.players, shared.next_entity_id(), self.pos, crate::drops::stack_of(item, 1));
        }
    }
}

impl Thing for Fall {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "falling_block"
    }

    fn size(&self) -> (f64, f64) {
        SIZE
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        let yes = |b: bool| Tag::Byte(i8::from(b));
        for (k, v) in [("BlockState", crate::anvil::States::get().entry(self.block)), ("Time", Tag::Int(self.time)), ("DropItem", yes(self.drops)), ("HurtEntities", yes(self.hurts)), ("FallHurtAmount", Tag::Float(self.each)), ("FallHurtMax", Tag::Int(self.most)), ("CancelDrop", yes(self.cancelled))] {
            f.push((k.to_owned(), v));
        }
        f.extend(self.data.clone().map(|d| ("TileEntityData".to_owned(), d)));
    }

    fn read(&mut self, shared: &Shared, _: &Names, t: &Tag) {
        let blocks = shared.world.blocks();
        self.block = t.get("BlockState").map_or_else(|| blocks.state_of("sand").unwrap_or(0), |b| crate::anvil::States::get().lookup(b));
        self.time = things::int(t, "Time").unwrap_or(0);
        self.hurts = if t.get("HurtEntities").is_some() { things::yes(t, "HurtEntities") } else { blocks.name_of(self.block).ends_with("anvil") };
        self.each = things::double(t, "FallHurtAmount").unwrap_or(0.0) as f32;
        self.most = things::int(t, "FallHurtMax").unwrap_or(40);
        self.drops = t.get("DropItem").is_none() || things::yes(t, "DropItem");
        self.cancelled = things::yes(t, "CancelDrop");
        self.data = t.get("TileEntityData").cloned();
        self.start = self.cell();
    }

    fn detail(&self) -> i32 {
        i32::from(self.block)
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        let (x, y, z) = (self.start.0 as i64, self.start.1 as i64, self.start.2 as i64);
        let packed = (x & 0x3FF_FFFF) << 38 | (z & 0x3FF_FFFF) << 12 | (y & 0xFFF);
        out.push(DataEntry::Raw(8, things::serial::POSITION, packed.to_be_bytes().to_vec()));
        0
    }
}

impl Keeper for Falling {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "falling_block" {
            return false;
        }
        let start = core.cell();
        let mut f = Fall { core, block: 0, time: 0, drops: true, cancelled: false, hurts: false, each: 0.0, most: 40, start, data: None };
        if set(&mut f) {
            self.list().push(f);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anvil_hurts_what_it_lands_on_and_a_stalactite_falls_when_cut_loose() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(1), "Under", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        shared.players.set_game_mode("Under", 0);
        // An anvil dropping ten blocks: nine past the first, eighteen points.
        put((0, -50, 0), "anvil");
        check(&shared, (0, -50, 0));
        for _ in 0..200 {
            tick(&shared);
        }
        assert_eq!(slot.take_harm(), Some((18.0, "falling_anvil")));
        // A stalactite hanging from stone stays; with the stone gone it falls and shatters.
        put((5, -50, 5), "stone");
        put((5, -51, 5), "pointed_dripstone[vertical_direction=down,thickness=tip]");
        check(&shared, (5, -51, 5));
        assert_eq!(shared.falling.list().len(), 0, "held up");
        shared.edit_block((5, -50, 5), 0).unwrap();
        check(&shared, (5, -51, 5));
        assert_eq!(shared.falling.list().len(), 1, "cut loose");
        for _ in 0..400 {
            tick(&shared);
        }
        assert!(blocks.is_air(shared.world.block_at(5, -60, 5).unwrap()), "it shattered rather than standing there");
        std::mem::forget(slot);
    }

    #[test]
    fn the_right_blocks_fall_and_powder_hardens() {
        assert!(falls("sand") && falls("gravel") && falls("red_concrete_powder") && falls("anvil"));
        assert!(!falls("sandstone") && !falls("stone") && !falls("red_concrete"));
        let shared = crate::script::tests::flat(None);
        let put = |p: Pos, name: &str| shared.edit_block(p, shared.world.blocks().parse_state(name).unwrap()).unwrap();
        let at = |p: Pos| shared.world.blocks().name_of(shared.world.block_at(p.0, p.1, p.2).unwrap());
        // Powder dropped into water is concrete at once; put beside water it is too.
        put((0, -61, 0), "water");
        put((0, -50, 0), "red_concrete_powder");
        check(&shared, (0, -50, 0));
        for _ in 0..60 {
            tick(&shared);
        }
        assert_eq!(at((0, -61, 0)), "red_concrete");
        put((5, -61, 5), "water");
        put((5, -61, 6), "white_concrete_powder");
        assert_eq!(at((5, -61, 6)), "white_concrete");
        // Sand coming down on a torch breaks.
        put((9, -60, 9), "torch");
        put((9, -50, 9), "sand");
        check(&shared, (9, -50, 9));
        for _ in 0..60 {
            tick(&shared);
        }
        assert_eq!(at((9, -60, 9)), "torch");
        assert!(shared.drops.positions().iter().any(|p| (p.0 - 9.5).abs() < 1.0), "it left an item");
    }

    #[test]
    fn frogspawn_is_crushed_by_what_falls_through_it() {
        let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
        let shared = Shared::new(config, Default::default()).unwrap();
        let blocks = shared.world.blocks();
        let put = |p: Pos, name: &str| shared.edit_block(p, blocks.parse_state(name).unwrap()).unwrap();
        put((0, -60, 0), "water");
        put((0, -59, 0), "frogspawn");
        put((0, -55, 0), "sand");
        check(&shared, (0, -55, 0));
        for _ in 0..60 {
            tick(&shared);
        }
        let name = |y: i32| blocks.name_of(shared.world.block_at(0, y, 0).unwrap());
        assert_eq!((name(-59), name(-60)), ("air", "sand"));
    }
}
