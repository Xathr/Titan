//! Breaking and placing blocks.
//!
//! Players are always in creative mode, so breaking is instant and placing
//! needs no inventory bookkeeping beyond knowing which block is in hand.

use titan_protocol::packets::play::{BlockEntityData, OpenSignEditor, UpdateSign,
    BlockAction, BlockChangedAck, BlockUpdate, PlayerAction, UseItem, UseItemOn, face_offset,
};

use crate::container;
use crate::connect;
use crate::placement::{self, Click};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;
use crate::world::World;

/// Height of a player's eyes above their feet.
const EYE_HEIGHT: f64 = 1.62;
/// Farthest a player may reach. Vanilla allows 5 in creative; the extra covers
/// lag between the client's view and ours.
const MAX_REACH: f64 = 8.0;

/// What one connection remembers: the selected hotbar slot and the open window.
///
/// What is in each slot is kept with the player (see `PlayerSlot::held_item`).
pub struct Hotbar {
    selected: usize,
    /// The chest the player has open, if any.
    pub window: std::cell::RefCell<Option<crate::container::Window>>,
    last_window: std::cell::Cell<i32>,
    /// The 2x2 crafting grid of the player's own inventory window.
    pub inv_grid: std::cell::RefCell<Vec<Vec<u8>>>,
    /// What the cursor holds in the player's own inventory window.
    pub inv_carried: std::cell::RefCell<Vec<u8>>,
    /// What a plugin has the grid that is open make instead of what it would.
    pub made: std::cell::RefCell<Option<crate::windows::Instead>>,
    /// The number of the window a plugin is having opened, for the one opened next.
    pub token: std::cell::Cell<i64>,
    /// Whether the open window is one a plugin opened, wherever the player was.
    pub anywhere: std::cell::Cell<bool>,
    /// Which of the game's windows was opened last.
    pub screen: std::cell::Cell<i32>,
    /// A drag across slots in progress.
    pub drag: std::cell::RefCell<crate::menu::DragState>,
    /// The seed of the player's next enchanting-table offers (the game's `enchantmentSeed`).
    pub enchant_seed: std::cell::Cell<i32>,
    /// What was chosen in a bundle: its slot in the window, and which of the things in it.
    pub bundle: std::cell::Cell<Option<(usize, i32)>>,
    /// The world and the player, for what is to go back to them when they leave.
    pub whose: Option<(std::sync::Arc<Shared>, uuid::Uuid)>,
}

impl Drop for Hotbar {
    /// Someone who leaves with a window open shuts it, and has what lay in it and on the cursor back.
    fn drop(&mut self) {
        self.leave();
        let mut items = std::mem::take(&mut *self.inv_grid.borrow_mut());
        items.push(std::mem::take(&mut *self.inv_carried.borrow_mut()));
        if let Some((shared, who)) = &self.whose {
            crate::container::return_items(shared, *who, items);
            crate::windows::forget(*who);
        }
    }
}

impl Default for Hotbar {
    fn default() -> Self {
        Self { selected: 0, made: Default::default(), token: Default::default(), anywhere: Default::default(), screen: Default::default(), window: Default::default(), last_window: Default::default(), inv_grid: std::cell::RefCell::new(vec![crate::blockentity::EMPTY.to_vec(); 4]), inv_carried: std::cell::RefCell::new(crate::blockentity::EMPTY.to_vec()), drag: Default::default(), enchant_seed: std::cell::Cell::new(crate::enchant::chance(u32::MAX) as i32), bundle: Default::default(), whose: None }
    }
}

impl Hotbar {
    /// The id for the next window opened: 1 to 100, as the game counts.
    pub fn next_window(&self) -> i32 {
        self.leave();
        let id = self.last_window.get() % 100 + 1;
        self.last_window.set(id);
        id
    }

    /// Shuts the window that is open, if one is, as if the player had closed it.
    pub fn leave(&self) {
        let window = self.window.borrow_mut().take();
        if let Some((window, (shared, who))) = window.zip(self.whose.as_ref()) {
            let shared = shared.dimension(shared.players.dim_of(*who));
            crate::container::shut(&shared, *who, window);
        }
    }

    /// Selects a slot; false if the number is not a hotbar slot.
    pub fn select(&mut self, slot: i16) -> bool {
        match usize::try_from(slot).ok().filter(|s| *s < 9) {
            Some(slot) => {
                self.selected = slot;
                true
            }
            None => false,
        }
    }
}

/// Whether a block is in reach of a player whose reach is `further` than the usual.
pub fn within_reach(feet: (f64, f64, f64), block: (i32, i32, i32), further: f64) -> bool {
    let dx = f64::from(block.0) + 0.5 - feet.0;
    let dy = f64::from(block.1) + 0.5 - (feet.1 + EYE_HEIGHT);
    let dz = f64::from(block.2) + 0.5 - feet.2;
    dx * dx + dy * dy + dz * dz <= (MAX_REACH + further).max(0.0).powi(2)
}

/// Tells one player what a block really is, undoing whatever their client
/// predicted.
fn resync(shared: &Shared, slot: &PlayerSlot<'_>, pos: (i32, i32, i32)) {
    if let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) {
        shared
            .players
            .send_to(slot.entity_id(), frame(&BlockUpdate { pos, state: i32::from(state) }));
    }
}

/// Whether a block is in the protected square round the world's spawn and this player is
/// not an operator (`spawn_protection`; as in the game, only once there is an operator).
pub fn guarded(shared: &Shared, slot: &PlayerSlot<'_>, pos: (i32, i32, i32)) -> bool {
    let reach = i64::from(shared.live.spawn_protection());
    if reach == 0 || shared.dim != 0 || crate::access::is_op(slot.name()) || !crate::access::any_ops() {
        return false;
    }
    near_spawn(shared.world.spawn(), pos, reach)
}

/// A player landed after falling this far: farmland is trampled, surer the further the fall.
pub fn came_down(shared: &Shared, slot: &PlayerSlot<'_>, feet: (i32, i32, i32), fell: f64) {
    if fell > 0.0 && !guarded(shared, slot, feet) {
        crate::nature::changing::fell_on(shared, feet, None);
    }
    if f64::from(crate::enchant::chance(1000)) >= (fell - 0.5) * 1000.0 {
        return;
    }
    if let Some(soil) = crate::farming::farmland_at(shared, feet).filter(|soil| !guarded(shared, slot, *soil) && !crate::java::trod(slot.uuid(), *soil)) {
        crate::farming::trample(shared, soil);
    }
}

/// Whether a block is within `reach` blocks of the spawn point, east-west and north-south.
fn near_spawn(spawn: (f64, f64, f64), pos: (i32, i32, i32), reach: i64) -> bool {
    let (dx, dz) = (i64::from(pos.0) - spawn.0.floor() as i64, i64::from(pos.2) - spawn.2.floor() as i64);
    dx.abs().max(dz.abs()) <= reach
}

/// A new world's bonus chest, somewhere in the chunk the spawn is in. Returns where it was put.
pub fn bonus_chest(shared: &Shared) -> Option<(i32, i32, i32)> {
    let spawn = shared.world.spawn();
    let at = place_bonus_chest(shared, (spawn.0.floor() as i32, spawn.2.floor() as i32))?;
    tracing::info!("A bonus chest stands at {} {} {}", at.0, at.1, at.2);
    Some(at)
}

/// The game's `BonusChestFeature`: on the ground of the first of the chunk's columns, looked at
/// in no order, that has room; filled from the game's table for it, with a torch on each side
/// where one can stand.
pub fn place_bonus_chest(shared: &Shared, (x, z): (i32, i32)) -> Option<(i32, i32, i32)> {
    let blocks = shared.world.blocks();
    let look = |p: (i32, i32, i32)| shared.world.block_at(p.0, p.1, p.2);
    let mix = |from: i32| {
        let mut of: Vec<i32> = (from..from + 16).collect();
        for i in (1..of.len()).rev() {
            of.swap(i, crate::enchant::chance(i as u32 + 1) as usize);
        }
        of
    };
    let (xs, zs) = (mix(x & !15), mix(z & !15));
    let at = xs.iter().flat_map(|x| zs.iter().map(move |z| (*x, *z))).find_map(|(x, z)| {
        let at = (x, crate::script::execute::surface(shared, x, z, "motion_blocking_no_leaves").ok()?, z);
        look(at).is_some_and(|s| crate::physics::boxes_of(s).is_empty()).then_some(at)
    })?;
    shared.edit_block(at, blocks.state_of("chest")?).ok()?;
    shared.world.entities().create_chest(at);
    shared.world.entities().set_chest(at, crate::script::loot::chest(shared, "chests/spawn_bonus_chest", shared.world.seed(), at, crate::blockentity::CHEST_SLOTS));
    if let Some(torch) = blocks.state_of("torch") {
        for side in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let beside = (at.0 + side.0, at.1, at.2 + side.1);
            if crate::support::may_stand(shared, beside, torch) {
                let _ = shared.edit_block(beside, torch);
            }
        }
    }
    Some(at)
}

/// A player is about to look into a container nobody has opened since a structure put it
/// there: the loot it is filled with now is their doing (`player_generates_container_loot`).
pub fn looted(shared: &Shared, slot: &PlayerSlot<'_>, pos: (i32, i32, i32)) {
    if shared.world.entities().chest(pos).is_none() {
        if let Some(table) = shared.world.loot_table_at(pos) {
            crate::advancements::award(shared, slot.uuid(), "player_generates_container_loot", &crate::advancements::Event { table: Some(table.trim_start_matches("minecraft:")), ..Default::default() });
        }
    }
}

fn acknowledge(shared: &Shared, slot: &PlayerSlot<'_>, sequence: i32) {
    shared.players.send_to(slot.entity_id(), frame(&BlockChangedAck { sequence }));
}

/// Breaks a block whose digger was done with it before its time, now that the time has come.
pub fn finish_dig(shared: &Shared, slot: &PlayerSlot<'_>) {
    if let Some(pos) = slot.late_dig() {
        handle_action(shared, slot, &PlayerAction { action: BlockAction::StopDestroy, pos, face: 1, sequence: 0 });
        // (Whatever came of it, it is not tried again.)
        slot.take_late_dig(pos);
    }
}

/// Handles the digging packet.
pub fn handle_action(shared: &Shared, slot: &PlayerSlot<'_>, action: &PlayerAction) {
    crate::vibrations::handled(shared, action.pos, slot.uuid());
    // Adventure and spectator players cannot break blocks; survival players
    // break them when their own digging finishes, creative players at once.
    let mode = slot.game_mode();
    let pos = action.pos;
    // In adventure mode a block breaks only if what is in hand says it may.
    let mode = if mode == 2 && matches!(action.action, BlockAction::StartDestroy | BlockAction::StopDestroy) && slot.reaches(pos) && crate::uses::allows(shared, &slot.held_stack(), "can_break", pos) { 0 } else { mode };
    // Round the spawn only operators break blocks.
    if matches!(action.action, BlockAction::StartDestroy | BlockAction::StopDestroy) && guarded(shared, slot, pos) {
        resync(shared, slot, pos);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    // A Java plugin may have the first hit of a block for itself (a wand's click, say), and the block is then left alone.
    if action.action == BlockAction::StartDestroy && mode != 3 && slot.reaches(pos) && crate::java::hit(slot.name(), pos) {
        resync(shared, slot, pos);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    // Redstone ore glows at the first blow, not only once it is broken or stepped on (`RedStoneOreBlock.attack`).
    if action.action == BlockAction::StartDestroy && mode != 3 && slot.reaches(pos) {
        crate::redstone::lit_ore(shared, pos);
    }
    // Hitting a note block in survival plays it.
    if mode == 0 && action.action == BlockAction::StartDestroy && slot.reaches(pos) && shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "note_block") {
        crate::redstone::play_note(shared, pos);
    }
    // A dragon egg that is hit is somewhere else (in creative it just breaks).
    if mode == 0 && action.action == BlockAction::StartDestroy && slot.reaches(pos) && shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "dragon_egg") {
        crate::blockuse::hop(shared, pos);
        resync(shared, slot, pos);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    // A debug stick breaks nothing: a hit chooses which property it changes.
    if mode < 2 && action.action == BlockAction::StartDestroy && slot.held_item().and_then(crate::drops::item_name) == Some("debug_stick") {
        if let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2).filter(|_| slot.reaches(pos)) {
            crate::hands::debug_stick(shared, slot, pos, state, false);
        }
        resync(shared, slot, pos);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    // Survival digging takes the time the game says it does for this block and tool.
    let (mut breaks_now, mut start_digging, mut dig_ticks) = (false, false, 0);
    if mode == 1 {
        breaks_now = action.action == BlockAction::StartDestroy
            // Swords and the like break nothing in creative.
            && crate::uses::says(&slot.held_stack(), "tool").and_then(|t| crate::script::snbt::number(t.get("can_destroy_blocks_in_creative")?)).is_none_or(|n| n != 0.0)
            // Command blocks are only for operators to touch.
            && !(shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| crate::mapmaker::is_masters(shared.world.blocks().name_of(s))) && !crate::script::blocks::may(slot));
    } else if mode == 0 && matches!(action.action, BlockAction::StartDestroy | BlockAction::StopDestroy) {
        let block = shared.world.block_at(pos.0, pos.1, pos.2).map(|s| shared.world.blocks().name_of(s));
        if let Some(block) = block.filter(|b| crate::mining::breakable(b)) {
            let tool = &slot.held_stack();
            // Haste digs faster and mining fatigue slower, as the player's own game reckons.
            let by = slot.dig_speed() * slot.attribute("block_break_speed") as f32;
            let progress = crate::mining::progress(block, tool, slot.attribute("mining_efficiency") as f32, by);
            // Under water and off the ground it goes slower. (They may be out of it again by
            // the end, so only blocks that break at once are held to it.)
            let (x, y, z) = slot.position();
            let eyes = shared.world.block_at_resident(x.floor() as i32, (y + EYE_HEIGHT).floor() as i32, z.floor() as i32);
            let wet = eyes.and_then(|s| shared.world.blocks().fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
            let hindered = if wet { slot.attribute("submerged_mining_speed") as f32 } else { 1.0 } * if slot.on_ground() { 1.0 } else { 0.2 };
            let ticks = crate::mining::ticks(progress * if action.action == BlockAction::StartDestroy { hindered } else { 1.0 });
            match action.action {
                // Things that break at once (plants, torches) go on the first packet.
                BlockAction::StartDestroy if ticks == 0 => breaks_now = true,
                BlockAction::StartDestroy => (start_digging, dig_ticks) = (true, ticks),
                // The game accepts a break once seven tenths of the time has passed.
                _ => {
                    let needed = std::time::Duration::from_millis(u64::from(ticks) * 50 * 7 / 10).saturating_sub(std::time::Duration::from_millis(100));
                    let dug = slot.dig_time(pos);
                    breaks_now = ticks == 0 || dug.is_some_and(|t| t >= needed) || slot.take_late_dig(pos);
                    // Done too soon (a slow connection): it breaks all the same once the rest of the time
                    // has gone by (`hasDelayedDestroy`).
                    if !breaks_now && dug.is_some() {
                        slot.finish_dig_later(ticks);
                        acknowledge(shared, slot, action.sequence);
                        return;
                    }
                }
            }
        }
    }
    if start_digging {
        slot.start_dig(pos, dig_ticks);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    if matches!(action.action, BlockAction::StartDestroy | BlockAction::StopDestroy) && !breaks_now {
        resync(shared, slot, action.pos);
        acknowledge(shared, slot, action.sequence);
        return;
    }
    if action.action == BlockAction::AbortDestroy {
        slot.stop_dig();
    }
    match action.action {
        // Q drops one item, Ctrl+Q the whole stack: it lands in front of the player.
        BlockAction::Other(n @ (4 | 5)) if mode != 3 => {
            // A plugin may stop it: the player's game is told the stack is still in hand.
            if shared.plugins.wants("on_drop") {
                let held = slot.held_stack();
                if let Some(item) = crate::drops::item_name(held.item).filter(|_| !held.is_empty()) {
                    let count = if n == 4 { 1 } else { held.count };
                    if shared.plugins.on_drop(shared, slot.name(), item, count) {
                        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: held.to_raw() }));
                        return;
                    }
                }
            }
            if let Some(stack) = slot.take_held(n == 4) {
                shared.drops.throw(shared, slot, stack);
            }
            return;
        }
        // F swaps the hand and the off hand.
        BlockAction::Other(8) if mode != 3 => {
            if crate::java::heard::swapped(slot.uuid()) {
                for key in [36 + slot.selected_hotbar(), 45] {
                    shared.players.set_slot(slot.uuid(), key, shared.players.slot_of(slot.uuid(), key).unwrap_or_else(|| vec![0]));
                }
                return;
            }
            slot.swap_hands();
            return;
        }
        _ => {}
    }
    match action.action {
        BlockAction::StartDestroy | BlockAction::StopDestroy => {
            if slot.dig_time(pos).is_some() {
                slot.stop_dig();
            }
            let allowed = World::in_bounds(pos.0, pos.1, pos.2)
                && (shared.limits().0..=shared.limits().1).contains(&pos.1)
                && slot.reaches(pos)
                && shared
                    .world
                    .block_at(pos.0, pos.1, pos.2)
                    .is_some_and(|s| !shared.world.blocks().is_air(s));
            // Creative mode breaks blocks instantly.
            let old = shared.world.block_at(pos.0, pos.1, pos.2);
            // A structure's container that was never opened still gives up its loot.
            if let Some(name) = old.map(|s| shared.world.blocks().name_of(s)) {
                if let Some(slots) = crate::container::slots_of(name).filter(|s| *s > 1) {
                    shared.world.fill_loot(shared, pos, slots);
                }
            }
            let kept = kept_by(shared, pos, old);
            let mut chest = shared.world.entities().contents(pos);
            // A tool shatters a pot.
            let old = old.map(|s| if shared.world.blocks().name_of(s) == "decorated_pot" && crate::blockuse::shatters(&slot.held_stack()) { shared.world.blocks().changed(s, &[("cracked", "true")]) } else { s });
            // A plugin may keep the block where it is.
            let allowed = allowed && !shared.plugins.on_block_break(shared, slot.name(), pos);
            // (In creative the lower half of a door or tall plant goes with the upper, leaving nothing.)
            if let Some(state) = old.filter(|s| allowed && mode == 1 && shared.world.blocks().property(*s, "half") == Some("upper")) {
                let under = (pos.0, pos.1 - 1, pos.2);
                if shared.world.block_at(under.0, under.1, under.2).is_some_and(|s| shared.world.blocks().name_of(s) == shared.world.blocks().name_of(state) && shared.world.blocks().property(s, "half") == Some("lower")) {
                    let _ = shared.take_block(under);
                }
            }
            // (And the head of a bed goes with its foot, leaving nothing.)
            if let Some(state) = old.filter(|s| allowed && mode == 1 && shared.world.blocks().property(*s, "part") == Some("foot")) {
                let head = match shared.world.blocks().property(state, "facing") {
                    Some("north") => (pos.0, pos.1, pos.2 - 1),
                    Some("south") => (pos.0, pos.1, pos.2 + 1),
                    Some("west") => (pos.0 - 1, pos.1, pos.2),
                    _ => (pos.0 + 1, pos.1, pos.2),
                };
                if shared.world.block_at(head.0, head.1, head.2).is_some_and(|s| shared.world.blocks().name_of(s) == shared.world.blocks().name_of(state) && shared.world.blocks().property(s, "part") == Some("head")) {
                    let _ = shared.take_block(head);
                }
            }
            // (And a piston with its head, or with what it is still putting out.)
            if let Some(state) = old.filter(|_| allowed && mode == 1) {
                if let Some((base, _)) = crate::support::piston_of(shared, pos, state) {
                    let _ = shared.take_block(base);
                }
            }
            // Shears take a string away without a tug on its hooks.
            if let Some(string) = old.filter(|s| allowed && shared.world.blocks().name_of(*s) == "tripwire" && slot.held_item().and_then(crate::drops::item_name) == Some("shears")) {
                let _ = shared.edit_block(pos, shared.world.blocks().changed(string, &[("disarmed", "true")]));
            }
            if !allowed || shared.take_block(pos).is_err() {
                resync(shared, slot, pos);
            } else {
                // Unstable TNT goes off when it is broken.
                if slot.spends() && shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) && old.is_some_and(|s| shared.world.blocks().name_of(s) == "tnt" && shared.world.blocks().property(s, "unstable") == Some("true")) {
                    crate::explosion::prime_by(shared, pos, 80, 0, None);
                }
                // Ice broken without silk touch melts to water where something is under it to hold it (not in the nether).
                if mode == 0 && old.is_some_and(|s| shared.world.blocks().name_of(s) == "ice") && crate::enchant::level(&slot.held_stack(), "silk_touch") == 0 && !crate::environment::flag_at(shared, "gameplay/water_evaporates", pos) {
                    let blocks = shared.world.blocks();
                    let under = shared.world.block_at(pos.0, pos.1 - 1, pos.2).unwrap_or(0);
                    if blocks.liquid_of(under).is_some() || solid(blocks, under) {
                        if let Some(water) = blocks.state_of("water") {
                            let _ = shared.edit_block(pos, water);
                        }
                    }
                }
                connect::refresh(shared, pos);
                crate::support::settle(shared);
                // Breaking what piglins guard (gold, its ores, chests) turns those near on the breaker, seen or not.
                if old.map(|s| shared.world.blocks().name_of(s)).is_some_and(guarded_by_piglins) {
                    shared.mobs.anger_piglins(shared, slot.uuid(), slot.position(), false);
                }
                // Everyone else sees the pieces fly and hears it break; the breaker's own client already does that.
                if let Some(state) = old {
                    shared.players.broadcast_except(frame(&titan_protocol::packets::play::LevelEvent { event: titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, data: i32::from(state) }), slot.entity_id());
                }
                // A shulker box keeps what is in it: it drops as one item that carries the lot.
                let shulker = old.map(|s| shared.world.blocks().name_of(s)).is_some_and(|n| n.ends_with("shulker_box"));
                if shulker {
                    // (Broken in creative only one that holds something is worth keeping.)
                    let contents = chest.take().unwrap_or_default();
                    if mode != 0 && contents.iter().any(|s| s.first().is_some_and(|c| *c != 0)) {
                        for stack in crate::script::loot::block(shared, pos, old.unwrap_or(0), None, kept.clone(), None) {
                            shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), stack);
                        }
                    }
                }
                // (In creative too, what a block holds comes out; the block itself does not drop.)
                if mode != 0 {
                    spill(shared, pos, chest.take());
                }
                // A hive's bees come out over it, unless a silky touch took it with them in it. In
                // creative one with bees or honey falls as it is.
                if let Some(state) = old.filter(|s| crate::mobs::hive::is_hive(shared.world.blocks().name_of(*s))) {
                    let bees = kept.as_ref().and_then(|k| k.get("bees")).map(crate::blockentity::Occupant::list).unwrap_or_default();
                    let bee_count = bees.len();
                    let held_name = crate::drops::item_name(slot.held_stack().item);
                    let silk_touch = crate::enchant::level(&slot.held_stack(), "silk_touch") > 0;
                    let silky = silk_touch || held_name == Some("shears");
                    if mode == 0 && !silky {
                        shared.mobs.empty_hive(shared, pos, state, bees, Some(slot.uuid()));
                        shared.mobs.anger_near_hive(shared, pos);
                    } else if mode == 1 && shared.rules.on(crate::gamerules::rule::BLOCK_DROPS) && (!bees.is_empty() || shared.world.blocks().property(state, "honey_level") != Some("0")) {
                        let silk = crate::enchant::named("silk_touch").map(|e| crate::enchant::replace(&crate::menu::Stack::new(crate::drops::item_named("shears").unwrap_or(1), 1), &[(e.id, 1)]));
                        for stack in crate::script::loot::block(shared, pos, state, silk.as_ref(), kept.clone(), None) {
                            shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0), f64::from(pos.1), f64::from(pos.2)), stack);
                        }
                    }
                    // A hive broken by a player with silk touch or shears: `bee_nest_destroyed`.
                    let blocks = shared.world.blocks();
                    crate::advancements::award(shared, slot.uuid(), "bee_nest_destroyed", &crate::advancements::Event { item: held_name, block: Some((blocks, state)), amount: Some(bee_count as f64), silk_touch, ..Default::default() });
                }
                if mode == 0 {
                    // What the tool gets nothing of tires nobody, and counts for nothing (`Block.playerDestroy`).
                    let harvested = old.is_some_and(|s| crate::mining::can_harvest(shared.world.blocks().name_of(s), &slot.held_stack()));
                    if harvested {
                        shared.players.tire(slot.uuid(), 0.005);
                    }
                    drop_for_break(shared, old, pos, (chest, kept), Some(&slot.held_stack()));
                    // Of turtle eggs only one breaks: the rest are still there.
                    if let Some(eggs) = old.filter(|s| shared.world.blocks().name_of(*s) == "turtle_egg") {
                        crate::nature::changing::break_egg(shared, pos, eggs);
                    }
                    if crate::wear::cost_of_breaking(&slot.held_stack()) > 0 {
                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                    }
                    if old.is_none_or(|s| crate::mining::takes_time(shared.world.blocks().name_of(s))) {
                        wear_held_tool(shared, slot, crate::wear::cost_of_breaking);
                    }
                    if let Some(block) = old.filter(|_| harvested).and_then(crate::statistics::block_id) {
                        shared.statistics.add(slot.uuid(), crate::statistics::kind::MINED, block, 1);
                    }
                    if let Some(name) = old.map(|s| shared.world.blocks().name_of(s)) {
                        // Ores give experience as orbs, in the game's ranges ;
                        // a spawner gives 15 to 43 points.
                        let roll = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
                        let (least, most) = match name.trim_start_matches("deepslate_") {
                            "coal_ore" => (0, 2),
                            "nether_gold_ore" => (0, 1),
                            "lapis_ore" | "nether_quartz_ore" => (2, 5),
                            "redstone_ore" => (1, 5),
                            "diamond_ore" | "emerald_ore" => (3, 7),
                            "sculk" => (1, 1),
                            "sculk_catalyst" | "sculk_sensor" | "sculk_shrieker" | "calibrated_sculk_sensor" => (5, 5),
                            "spawner" => (15, 43),
                            _ => (0, 0),
                        };
                        let points = if most == 0 { 0 } else { least + roll % (most - least + 1) };
                        // (Silk touch leaves none.)
                        let mut points = crate::powers::of_item(shared, &slot.held_stack(), "block_experience", f64::from(points), None).max(0.0) as u32;
                        // A creaking heart that grew in the world gives its own, whatever it is broken with.
                        if name == "creaking_heart" && old.is_some_and(|s| shared.world.blocks().property(s, "natural") == Some("true")) {
                            points = 20 + crate::enchant::chance(5);
                        }
                        if points > 0 {
                            points = crate::happen::tell(crate::happen::Of::BlockExperience, || about![slot.uuid(), pos.0, pos.1, pos.2, points]).number(points).unwrap_or(0);
                        }
                        if points > 0 {
                            shared.orbs.drop_xp(shared, (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5), points);
                        }
                    }
                }
            }
        }
        BlockAction::AbortDestroy => resync(shared, slot, action.pos),
        // Direction changes and item drops carry no sequence to acknowledge.
        BlockAction::ChangeDestroyDirection | BlockAction::Other(_) => return,
    }
    acknowledge(shared, slot, action.sequence);
}

/// Uses up some of the tool in hand (`cost` says how much for each kind) and
/// shows the player the result; if it breaks, everyone sees that.
pub fn wear_held_tool(shared: &Shared, slot: &PlayerSlot<'_>, cost: fn(&crate::menu::Stack) -> u32) {
    let held = slot.held_stack();
    if !held.is_empty() {
        crate::wear::change(shared, slot.uuid(), 36 + slot.selected_hotbar(), cost(&held) as i32);
    }
}

/// What a block keeps that the item it drops takes along: a banner's patterns, whose head it is.
pub fn kept_by(shared: &Shared, pos: (i32, i32, i32), state: Option<u16>) -> Option<crate::nbt::Tag> {
    let name = shared.world.blocks().name_of(state?);
    crate::blockuse::settle(shared, pos);
    let keeps = shared.world.entities().label(pos, "CustomName").is_some() || ["shulker_box", "_banner", "_head", "_skull", "decorated_pot", "bee_nest", "beehive", "copper_golem_statue"].iter().any(|e| name.ends_with(e));
    keeps.then(|| crate::script::data::block_nbt(shared, pos)).flatten()
}

/// What a broken block leaves lying where it stood: its own drop and, for a
/// chest, everything that was inside. `by` is the tool of whoever broke it: broken by the
/// world, a block drops what it has even where a player would need the right tool.
fn drop_for_break(shared: &Shared, old: Option<u16>, pos: (i32, i32, i32), (contents, kept): (Option<Vec<Vec<u8>>>, Option<crate::nbt::Tag>), by: Option<&crate::menu::Stack>) {
    // (A shulker box keeps what is in it.)
    if !old.is_some_and(|s| shared.world.blocks().name_of(s).ends_with("shulker_box")) {
        spill(shared, pos, contents);
    }
    if !shared.rules.on(crate::gamerules::rule::BLOCK_DROPS) {
        return;
    }
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.25, f64::from(pos.2) + 0.5);
    // (A player's hand or tool must be right for it; the world breaks a block whatever it is.)
    let stacks = match old {
        Some(state) if by.is_none_or(|b| crate::mining::can_harvest(shared.world.blocks().name_of(state), b)) => crate::script::loot::block(shared, pos, state, by, kept, None),
        _ => Vec::new(),
    };
    for stack in stacks {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
    }
    if let Some(state) = old {
        crate::nature::creeping::broken_open(shared, pos, shared.world.blocks().name_of(state), by);
    }
}

/// What a block that is gone held falls out.
fn spill(shared: &Shared, pos: (i32, i32, i32), contents: Option<Vec<Vec<u8>>>) {
    let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.25, f64::from(pos.2) + 0.5);
    for stack in contents.into_iter().flatten().filter(|s| s.first().is_some_and(|c| *c != 0)) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, stack);
    }
}

/// A block broken by the world rather than a player (a piston crushing a
/// plant, say): it drops what it would for a bare hand.
pub fn break_by_world(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    let kept = kept_by(shared, pos, Some(state));
    let held = shared.world.entities().contents(pos);
    if shared.take_block(pos).unwrap_or(false) {
        shared.world.entities().remove(pos);
        if shared.world.blocks().liquid_of(state).is_none() {
            drop_for_break(shared, Some(state), pos, (held, kept), None);
        }
    }
}

/// Drops what a block gives when nobody in particular broke it: leaves that wither,
/// crops trampled, what a wither or ravager goes through. The block is gone already.
pub fn let_fall(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    for stack in crate::script::loot::block(shared, pos, state, None, None, None) {
        shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.25, f64::from(pos.2) + 0.5), stack);
    }
}

/// An arrow, snowball, fireball or the like hit a block: a decorated pot goes to pieces
/// and a chorus flower comes off, while the `projectiles_can_break_blocks` rule is on.
/// (A player in adventure mode breaks nothing, nor do creatures without `mob_griefing`.)
/// Whatever hit it, a target gives its signal, a bell rings, a big dripleaf tips and amethyst chimes.
pub fn hit_by_projectile(shared: &Shared, pos: (i32, i32, i32), at: (f64, f64, f64), by: Option<uuid::Uuid>) {
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let blocks = shared.world.blocks();
    match blocks.name_of(state) {
        "target" => {
            let signal = crate::redstone::hit_target(shared, pos, at);
            if let Some(who) = by {
                shared.statistics.one(who, "target_hit");
                // A bullseye from thirty blocks off or more is something to be proud of.
                let far = shared.players.friend(who).is_some_and(|p| (p.0 - at.0).hypot(p.2 - at.2) >= 30.0);
                if far {
                    crate::advancements::award(shared, who, "target_hit", &crate::advancements::Event { amount: Some(f64::from(signal)), ..Default::default() });
                }
            }
        }
        "bell" => {
            let off = (at.0 - f64::from(pos.0) - 0.5, at.2 - f64::from(pos.2) - 0.5);
            let face = if off.0.abs() > off.1.abs() { if off.0 < 0.0 { 4 } else { 5 } } else if off.1 < 0.0 { 2 } else { 3 };
            if rings(blocks, state, face, at.1 - f64::from(pos.1)) {
                shared.mobs.ring_bell(shared, pos, face);
                if let Some(who) = by {
                    shared.statistics.one(who, "bell_ring");
                }
            }
        }
        "big_dripleaf" => crate::nature::changing::tip(shared, pos, state, "full"),
        "amethyst_block" | "budding_amethyst" | "amethyst_cluster" | "small_amethyst_bud" | "medium_amethyst_bud" | "large_amethyst_bud" => {
            let middle = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
            crate::sounds::play(shared, "block.amethyst_block.chime", titan_protocol::packets::play::sound_source::BLOCKS, middle, 1.0, 0.5 + shared.drops.roll() as f32 * 1.2);
        }
        "decorated_pot" | "chorus_flower" if projectile_breaks(shared, by) && !crate::java::block_changed(shared, (-1, "arrow", at), by, pos, 0) => smash(shared, pos, blocks.changed(state, &[("cracked", "true")])),
        _ => {}
    }
}

/// Something that burns hit a block: TNT is lit, and so are campfires and candles. `shot` is its
/// entity id, its kind and where it is.
pub fn hit_by_fire(shared: &Shared, pos: (i32, i32, i32), shot: (i32, &str, (f64, f64, f64)), by: Option<uuid::Uuid>, owner: i32) {
    let Some(state) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    if name == "tnt" && !crate::java::block_changed(shared, shot, by, pos, 0) {
        let _ = shared.edit_block(pos, 0);
        crate::explosion::prime_by(shared, pos, 80, owner, Some("projectile"));
    } else if (name.ends_with("campfire") || name.ends_with("candle") || name.ends_with("candle_cake")) && blocks.property(state, "lit") == Some("false") && blocks.property(state, "waterlogged") != Some("true") {
        let _ = shared.edit_block(pos, blocks.changed(state, &[("lit", "true")]));
    }
}

/// Whether what somebody (or something) shot may break a block.
pub fn projectile_breaks(shared: &Shared, by: Option<uuid::Uuid>) -> bool {
    shared.rules.on(crate::gamerules::rule::PROJECTILES_BREAK)
        && match by {
            Some(who) => shared.players.game_mode_of(who).is_some_and(|m| m < 2),
            None => shared.rules.on(crate::gamerules::rule::MOB_GRIEFING),
        }
}

/// Whether a bell struck on this face, so high up, swings (`BellBlock.isProperHit`): one on the
/// ground on its front and back, one on a wall on its sides, a hanging one all round.
fn rings(blocks: &crate::world::WorldBlocks, state: u16, face: i32, up: f64) -> bool {
    let across = matches!(blocks.property(state, "facing"), Some("east" | "west"));
    face >= 2
        && up <= 0.8124
        && match blocks.property(state, "attachment") {
            Some("floor") => across == (face >= 4),
            Some("single_wall" | "double_wall") => across != (face >= 4),
            _ => true,
        }
}

/// Breaks a block as a player would with nothing in hand: its pieces fly, and it drops
/// what it would and what it holds (`/setblock ... destroy`).
pub fn smash(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    washed_away(shared, pos, state, crate::fluid::left_behind(shared.world.blocks(), state));
}

/// As [`smash`], with something else where it stood: the water that washed it away.
pub fn washed_away(shared: &Shared, pos: (i32, i32, i32), state: u16, left: u16) {
    let kept = kept_by(shared, pos, Some(state));
    let held = shared.world.entities().contents(pos);
    shared.players.broadcast(frame(&titan_protocol::packets::play::LevelEvent { event: titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, data: i32::from(state) }));
    if shared.edit_block(pos, left).unwrap_or(false) {
        shared.world.entities().remove(pos);
        if shared.world.blocks().liquid_of(state).is_none() {
            drop_for_break(shared, Some(state), pos, (held, kept), None);
        }
    }
}

/// Makes what a block just put down keeps besides itself, empty: a chest's slots, a
/// furnace, a sign's text, a banner, a command block's command.
pub fn furnish(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    let kept = shared.world.entities();
    let name = shared.world.blocks().name_of(state);
    let mut shown = false;
    if crate::container::is_chest(name) {
        kept.create_chest(pos);
    } else if let Some((slots, _, _)) = crate::container::box_of(name) {
        kept.create_box(pos, slots);
    } else if let Some(kind) = crate::container::furnace_kind(name) {
        kept.create_furnace_kind(pos, kind);
    } else if kept.put(pos, name, crate::mapmaker::fresh(shared, state).unwrap_or_default()) {
        shown = true;
    } else if is_sign(shared.world.blocks(), state) {
        kept.create(pos, name.contains("hanging"));
        shown = true;
    } else if crate::script::blocks::is_command_block(name) {
        kept.create_command(pos, name == "chain_command_block", shared.rules.on(crate::gamerules::rule::SEND_COMMAND_FEEDBACK));
    }
    if shown {
        shared.world.forget_encoding((pos.0 >> 4, pos.2 >> 4));
    }
}

/// Handles using a bucket on whatever the player is looking at: an empty one
/// scoops up the water or lava source it points at, a full one pours at the
/// block it points at.
pub fn handle_use_item(shared: &Shared, slot: &PlayerSlot<'_>, packet: &UseItem) {
    use crate::fluid;
    const REACH: f64 = 5.0;
    let blocks = shared.world.blocks();
    // The stick a pig or strider follows, used while riding it, gives it a burst of speed.
    if matches!(slot.held_item().and_then(crate::drops::item_name), Some("carrot_on_a_stick" | "warped_fungus_on_a_stick")) && shared.mobs.boost(shared, slot.uuid()) {
        // A carrot on a stick wears by seven uses each time, a warped fungus on a stick by one.
        if slot.held_item().and_then(crate::drops::item_name) == Some("warped_fungus_on_a_stick") {
            crate::advancements::award(shared, slot.uuid(), "item_durability_changed", &crate::advancements::Event { item: Some("warped_fungus_on_a_stick"), ..Default::default() });
        }
        if slot.spends() {
            let held = slot.held_stack();
            let wears = if crate::drops::item_name(held.item) == Some("carrot_on_a_stick") { 7 } else { 1 };
            let worn = crate::wear::change(shared, slot.uuid(), 36 + slot.selected_hotbar(), wears);
            // Worn out, what is left is the fishing rod, with all it had but the wear.
            if let (crate::wear::Wear::Broken, Some(rod)) = (worn, crate::drops::item_named("fishing_rod")) {
                let rod = crate::enchant::with_damage(&crate::menu::Stack { item: rod, count: 1, ..held }, 0);
                shared.players.set_slot(slot.uuid(), 36 + slot.selected_hotbar(), rod.to_raw());
            }
        }
        return;
    }
    // A glass bottle dipped in water fills, as it does in the dragon's breath.
    if slot.held_item().and_then(crate::drops::item_name) == Some("glass_bottle") {
        let (x, y, z) = slot.position();
        let breath = shared.clouds.bottle(shared, (x, y, z));
        let found = crate::fluid::cast((x, y + slot.eye_height(), z), packet.yaw, packet.pitch, REACH, |c| shared.world.block_at(c.0, c.1, c.2).is_none_or(|s| !blocks.is_air(s)));
        let water = found.is_some_and(|ray| shared.world.block_at(ray.hit.0, ray.hit.1, ray.hit.2).and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water));
        let full = if breath { crate::drops::item_named("dragon_breath").map(|i| crate::drops::stack_of(i, 1)) } else { crate::effects::potion_stack("potion", "water", 1).filter(|_| water) };
        if let Some(full) = full {
            shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
            fill_held(shared, slot, full);
            if let Some(sound) = crate::sounds::id(if breath { "item.bottle.fill_dragonbreath" } else { "item.bottle.fill" }) {
                shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::PLAYERS, pos: (x, y, z), volume: 1.0, pitch: 1.0 }), x.floor() as i32, z.floor() as i32);
            }
        }
        return;
    }
    // A boat goes where they look: on the water, or on a block.
    if let Some(boat) = slot.held_item().and_then(crate::drops::item_name).filter(|n| n.ends_with("_boat") || n.ends_with("_raft")) {
        let (x, y, z) = slot.position();
        let stack = held_stack(slot);
        if let Some(at) = aimed_at(shared, (x, y + slot.eye_height(), z), packet.yaw, packet.pitch, REACH)
            && shared.vehicles.launch(shared, boat, Some(&stack), at, packet.yaw)
        {
            shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
            if slot.spends() {
                let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
            }
        }
        return;
    }
    let animal = slot.held_item().and_then(crate::drops::item_name).filter(|n| crate::mobs::touch::in_bucket(n).is_some());
    // (A sulfur cube's bucket has no water in it.)
    if animal == Some("sulfur_cube_bucket") {
        let (x, y, z) = slot.position();
        let found = fluid::cast((x, y + slot.eye_height(), z), packet.yaw, packet.pitch, REACH, |c| shared.world.block_at(c.0, c.1, c.2).is_none_or(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none()));
        if let Some(at) = found.and_then(|r| r.before) {
            if shared.mobs.out_of_bucket(shared, at, &slot.held_stack()) && slot.spends() {
                swap_held(shared, slot, "bucket");
            }
        }
        return acknowledge(shared, slot, packet.sequence);
    }
    let bucket = slot.held_item().and_then(|item| blocks.bucket(item)).or(animal.map(|_| Some(crate::fluid::Fluid::Water)));
    if let Some(held) = bucket {
        let (x, y, z) = slot.position();
        let eyes = (x, y + slot.eye_height(), z);
        let state_at = |c: (i32, i32, i32)| shared.world.block_at(c.0, c.1, c.2);
        match held {
            None => {
                // Stop at the first fluid source, or at any solid block.
                let found = fluid::cast(eyes, packet.yaw, packet.pitch, REACH, |c| {
                    state_at(c).is_none_or(|s| !blocks.is_air(s) && !matches!(blocks.liquid_of(s), Some((_, l)) if l != 0))
                });
                let hit = found.and_then(|ray| state_at(ray.hit).map(|s| (ray, s)));
                if let Some((ray, state)) = hit
                    && let Some((left, full)) = scoop(blocks, state, !slot.spends())
                    && !stopped_pouring(shared, slot, "fill", ray.hit, ray.before, full, packet.off_hand)
                    && shared.edit_block(ray.hit, left).is_ok()
                {
                    others_hear(shared, slot, fill_sound(full), ray.hit);
                    crate::vibrations::at_block(shared, "fluid_pickup", ray.hit, crate::vibrations::Who::Player(slot.uuid()));
                    crate::support::settle(shared);
                    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                    // The empty bucket becomes a full one.
                    swap_held(shared, slot, full);
                }
            }
            Some(kind) => {
                // Pour into the cell in front of the first solid block.
                let found = fluid::cast(eyes, packet.yaw, packet.pitch, REACH, |c| {
                    state_at(c).is_none_or(|s| !blocks.is_air(s) && blocks.liquid_of(s).is_none())
                });
                // (A block that can stand in water is filled with it, unless the player sneaks.)
                let holds = |r: &fluid::Ray| kind == crate::fluid::Fluid::Water && !slot.is_sneaking() && state_at(r.hit).is_some_and(|s| crate::fluid::fills(blocks, s) || !slot.spends() && blocks.name_of(s) == "barrier");
                let solid = found.as_ref().map(|r| r.hit);
                let before = found.and_then(|r| if holds(&r) { Some(r.hit) } else { r.before });
                let name = slot.held_item().and_then(crate::drops::item_name).unwrap_or("water_bucket");
                let before = before.filter(|to| !stopped_pouring(shared, slot, "empty", *to, solid, name, packet.off_hand));
                if let Some(target) = before
                    && kind == crate::fluid::Fluid::Water
                    && crate::environment::flag_at(shared, "gameplay/water_evaporates", target)
                {
                    // Water boils away in the nether, and wherever else a pack has it.
                    if let Some(sound) = crate::sounds::id("block.fire.extinguish") {
                        let at = (f64::from(target.0) + 0.5, f64::from(target.1) + 0.5, f64::from(target.2) + 0.5);
                        shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 0.5, pitch: 2.6 }), target.0, target.2);
                    }
                    if animal.is_some() {
                        shared.mobs.out_of_bucket(shared, target, &slot.held_stack());
                    }
                    if slot.spends() {
                        swap_held(shared, slot, "bucket");
                    }
                } else if let Some(target) = before {
                    let there = state_at(target).unwrap_or(0);
                    if pour(shared, target, there, kind) {
                        crate::vibrations::at_block(shared, "fluid_place", target, crate::vibrations::Who::Player(slot.uuid()));
                        if animal.is_some() {
                            shared.mobs.out_of_bucket(shared, target, &slot.held_stack());
                        } else {
                            others_hear(shared, slot, if kind == crate::fluid::Fluid::Lava { "item.bucket.empty_lava" } else { "item.bucket.empty" }, target);
                        }
                        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, slot.held_item(), 1);
                        if slot.spends() {
                            swap_held(shared, slot, "bucket");
                        }
                    }
                }
            }
        }
    }
    acknowledge(shared, slot, packet.sequence);
}

/// Whether a plugin stops a bucket being emptied into `at` or filled from it, with `other` the
/// block on the other side of the face it goes by. The player's game, which has shown it done
/// already, is then told how things stand.
fn stopped_pouring(shared: &Shared, slot: &PlayerSlot<'_>, what: &str, at: (i32, i32, i32), other: Option<(i32, i32, i32)>, item: &str, off_hand: bool) -> bool {
    let other = other.unwrap_or(at);
    // (Out of the block that is clicked.)
    let (from, to) = if what == "fill" { (at, other) } else { (other, at) };
    let face = match (to.0 - from.0, to.1 - from.1, to.2 - from.2) {
        (_, -1, _) => 0,
        (_, _, -1) => 2,
        (_, _, 1) => 3,
        (-1, ..) => 4,
        (1, ..) => 5,
        _ => 1,
    };
    if !crate::java::pouring(what, slot, at, face, item, off_hand) {
        return false;
    }
    resync(shared, slot, at);
    crate::books::show_hand(shared, slot);
    true
}

/// A sound the player's own client makes by itself, for everyone else.
fn others_hear(shared: &Shared, slot: &PlayerSlot<'_>, name: &str, at: (i32, i32, i32)) {
    if let Some(sound) = crate::sounds::id(name) {
        let pos = (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5);
        shared.players.broadcast_except(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos, volume: 1.0, pitch: 1.0 }), slot.entity_id());
    }
}

/// What is left where a bucket takes a source of water or lava, by itself or round a block.
pub fn scooped_out(blocks: &crate::world::WorldBlocks, state: u16) -> Option<u16> {
    match blocks.liquid_of(state) {
        Some((_, 0)) => Some(0),
        Some(_) => None,
        None if blocks.name_of(state) == "bubble_column" => Some(0),
        None => (blocks.property(state, "waterlogged") == Some("true")).then(|| blocks.changed(state, &[("waterlogged", "false")])),
    }
}

/// What an empty bucket takes from a block: what is left there, and the bucket it makes.
/// (`free` for somebody in creative: only they get at the water in a barrier.)
pub fn scoop(blocks: &crate::world::WorldBlocks, state: u16, free: bool) -> Option<(u16, &'static str)> {
    if !free && blocks.name_of(state) == "barrier" {
        return None;
    }
    if blocks.name_of(state) == "powder_snow" {
        return Some((0, "powder_snow_bucket"));
    }
    let left = scooped_out(blocks, state)?;
    Some((left, if blocks.fluid_of(state).is_some_and(|f| f.0 == crate::fluid::Fluid::Lava) { "lava_bucket" } else { "water_bucket" }))
}

/// How filling a bucket sounds.
pub fn fill_sound(full: &str) -> &'static str {
    match full {
        "lava_bucket" => "item.bucket.fill_lava",
        "powder_snow_bucket" => "item.bucket.fill_powder_snow",
        _ => "item.bucket.fill",
    }
}

/// Pours a bucket out where `there` is. Whether it could be.
pub fn pour(shared: &Shared, at: (i32, i32, i32), there: u16, kind: crate::fluid::Fluid) -> bool {
    let blocks = shared.world.blocks();
    if kind == crate::fluid::Fluid::Water && (crate::fluid::fills(blocks, there) || blocks.name_of(there) == "barrier") {
        crate::fluid::fill(shared, at, there);
        return true;
    }
    let source = blocks.fluid_state(kind, 0);
    if blocks.is_air(there) || blocks.liquid_of(there).is_some() {
        return shared.edit_block(at, source).is_ok();
    }
    // Plants, torches and the like make way.
    if !replaceable(blocks.name_of(there)) && !crate::physics::boxes_of(there).is_empty() {
        return false;
    }
    washed_away(shared, at, there, source);
    true
}

/// One of what is in hand becomes something of another kind (a bucket filling or emptying).
fn swap_held(shared: &Shared, slot: &PlayerSlot<'_>, item: &str) {
    if let Some(id) = crate::drops::item_named(item) {
        fill_held(shared, slot, crate::drops::stack_of(id, 1));
    }
}

/// One of what is in hand becomes `into` (`ItemUtils.createFilledResult`): in the hand if that was
/// the last of it, else wherever there is room, or on the ground. In creative nothing is used up,
/// and they are given one only if they have none like it.
pub fn fill_held(shared: &Shared, slot: &PlayerSlot<'_>, into: Vec<u8>) {
    let hand = slot.selected_hotbar();
    if !slot.spends() {
        let like = crate::menu::Stack::from_raw(&into);
        if !slot.inventory().is_some_and(|all| all.iter().any(|s| crate::menu::Stack::from_raw(s).same(&like))) {
            slot.give(&into);
        }
        return;
    }
    let left = slot.use_one(hand).unwrap_or_else(|| vec![0]);
    let last = crate::container::item_of(&left).is_none();
    let shown = if last { into.clone() } else { left };
    if last {
        slot.record_stack(36 + i16::from(hand), &into);
    }
    shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(hand), stack: shown }));
    if !last && !slot.give(&into) {
        shared.drops.throw(shared, slot, into);
    }
}

/// A water bottle emptied on a block that turns to mud does that, leaving the bottle behind.
fn use_water_bottle(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(click.pos.0, click.pos.1, click.pos.2) else { return false };
    if !crate::script::packs::in_tag("block", "convertible_to_mud", blocks.name_of(state)) {
        return false;
    }
    let held = slot.held_stack();
    if !crate::effects::is_water(&held) || !slot.reaches(click.pos) {
        return false;
    }
    let Some(mud) = blocks.state_of("mud") else { return false };
    if shared.edit_block(click.pos, mud).is_err() {
        return false;
    }
    let at = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 1.0, f64::from(click.pos.2) + 0.5);
    crate::particles::show(shared, "splash", at, (0.25, 0.0, 0.25), 1.0, 5);
    others_hear(shared, slot, "item.bottle.empty", click.pos);
    shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(held.item), 1);
    if slot.spends() {
        swap_held(shared, slot, "glass_bottle");
    }
    true
}

/// Handles right-clicking a block: place the block in hand next to it.
pub fn handle_use(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, click: &UseItemOn) {
    // A plugin may stop the click (on a door, a chest, a lever...).
    let clicked = shared.world.block_at(click.pos.0, click.pos.1, click.pos.2).map(|s| shared.world.blocks().name_of(s)).unwrap_or("air");
    // A spectator may look into what has a window, and no more.
    if slot.game_mode() == 3 {
        if !click.off_hand {
            open_window(shared, slot, hotbar, click.pos, clicked);
        }
        acknowledge(shared, slot, click.sequence);
        return;
    }
    let (stopped, empty_handed) = shared.plugins.on_interact(shared, slot.name(), click.pos, clicked, click.off_hand);
    if stopped || guarded(shared, slot, click.pos) {
        resync(shared, slot, click.pos);
        if let Some((dx, dy, dz)) = face_offset(click.face) {
            resync(shared, slot, (click.pos.0 + dx, click.pos.1 + dy, click.pos.2 + dz));
        }
        // (Their game took one from the stack in hand: it is shown again as it is.)
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: slot.held_stack().to_raw() }));
        acknowledge(shared, slot, click.sequence);
        return;
    }
    // A bell rings when struck, and the villages hear it.
    if !click.off_hand && clicked == "bell" && slot.reaches(click.pos) && shared.world.block_at(click.pos.0, click.pos.1, click.pos.2).is_some_and(|s| rings(shared.world.blocks(), s, i32::from(click.face), f64::from(click.cursor[1]))) {
        shared.mobs.ring_bell(shared, click.pos, i32::from(click.face));
        shared.statistics.one(slot.uuid(), "bell_ring");
        acknowledge(shared, slot, click.sequence);
        return;
    }
    let held = slot.held_item();
    // Whatever the player leads is tied to a fence they click.
    if !click.off_hand && clicked.ends_with("_fence") && (!slot.is_sneaking() || held.is_none() || held.and_then(crate::drops::item_name) == Some("lead")) && slot.reaches(click.pos) && shared.mobs.tie_to_fence(shared, slot.uuid(), click.pos) {
        acknowledge(shared, slot, click.sequence);
        return;
    }
    // Sneaking with something in either hand uses that rather than the block.
    let laden = held.is_some() || shared.players.slot_of(slot.uuid(), if click.off_hand { 36 + shared.players.selected_of(slot.uuid()) } else { 45 }).is_some();
    let block_first = !(slot.is_sneaking() && laden);
    let reaches = slot.reaches(click.pos);
    // What was in hand and what the block was, for advancements that ask what was used on what.
    let (item_before, block_before) = (slot.held_item().and_then(crate::drops::item_name), shared.world.block_at(click.pos.0, click.pos.1, click.pos.2));
    // (A jukebox takes the record from the hand, so whether it was playable is asked before.)
    let playable = crate::blockuse::song_of(&slot.held_stack()).is_some();
    crate::vibrations::handled(shared, click.pos, slot.uuid());
    let opened = block_first && reaches && (crate::hands::use_block(shared, slot, click, shared.world.block_at(click.pos.0, click.pos.1, click.pos.2).unwrap_or(0)) || crate::books::used(shared, slot, hotbar, click, shared.world.block_at(click.pos.0, click.pos.1, click.pos.2).unwrap_or(0)) || interact(shared, slot, hotbar, click));
    // (Where a plugin lets the block be used but not the item, a bed is still slept in; what else is done here takes something in hand.)
    let served = opened || block_first && reaches && (!empty_handed || clicked.ends_with("_bed")) && crate::farming::use_block(shared, slot, click);
    // (A vault takes its key in adventure mode too.)
    let served = served || !empty_handed && use_key(shared, slot, click);
    // Players in adventure mode use blocks, but what they hold on them only if it says it may be.
    if !served && (empty_handed || slot.game_mode() == 2 && !crate::uses::allows(shared, &slot.held_stack(), "can_place_on", click.pos)) {
        resync(shared, slot, click.pos);
        if let Some((dx, dy, dz)) = face_offset(click.face) {
            resync(shared, slot, (click.pos.0 + dx, click.pos.1 + dy, click.pos.2 + dz));
        }
        crate::books::show_hand(shared, slot);
        acknowledge(shared, slot, click.sequence);
        return;
    }
    let used = served || (crate::farming::use_on(shared, slot, click) || [use_spawn_egg, use_vehicle, use_frame, use_crystal].into_iter().any(|puts| {
        let put = puts(shared, slot, click);
        if put {
            crate::vibrations::at_block(shared, "entity_place", click.pos, crate::vibrations::Who::Player(slot.uuid()));
        }
        put
    }) || use_water_bottle(shared, slot, click));
    let held_name = slot.held_item().and_then(crate::drops::item_name);
    let placed = (!used).then(|| try_place(shared, slot, click)).flatten();
    if used || opened {
        // (Some ask for the block as it was, some as it has become.)
        let after = shared.world.block_at(click.pos.0, click.pos.1, click.pos.2);
        let biome = shared.world.biome_at(click.pos.0, click.pos.1, click.pos.2);
        let smokey = crate::mobs::hive::smoked(shared, click.pos);
        for state in [block_before, after.filter(|a| Some(*a) != block_before)].into_iter().flatten() {
            crate::advancements::award(shared, slot.uuid(), "item_used_on_block", &crate::advancements::Event { item: item_before, block: Some((shared.world.blocks(), state)), biome: Some(&biome), smokey, playable, ..Default::default() });
        }
    }
    if let Some(at) = placed
        && let Some(state) = shared.world.block_at(at.0, at.1, at.2)
    {
        let arrangement = arrangement(shared, at, state);
        crate::advancements::award(shared, slot.uuid(), "placed_block", &crate::advancements::Event { item: item_before, block: Some((shared.world.blocks(), state)), arrangement, ..Default::default() });
    }
    if (used && !opened && !clicked.ends_with("cake") && !clicked.ends_with("_bed") && clicked != "respawn_anchor") || placed.is_some() {
        shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, held, 1);
    }
    if used {
        acknowledge(shared, slot, click.sequence);
        return;
    }
    if placed.is_some() && held_name == Some("powder_snow_bucket") {
        others_hear(shared, slot, "item.bucket.empty_powder_snow", click.pos);
        if slot.spends() {
            swap_held(shared, slot, "bucket");
        }
    } else if placed.is_some() && slot.spends() {
        // Outside creative the block is used up; the client has already taken one off its own count.
        let _ = slot.use_one(slot.selected_hotbar());
    }
    // The last block of a wither or an iron golem brings it to life; a creaking heart looks for its logs.
    if let Some(pos) = placed {
        crate::golems::built(shared, pos);
        if shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| shared.world.blocks().name_of(s) == "creaking_heart") {
            shared.mobs.heart_found(shared, pos);
        }
    }
    // As the game does: say what the clicked block and the one beside it really
    // are, whatever the client guessed.
    resync(shared, slot, click.pos);
    if let Some((dx, dy, dz)) = face_offset(click.face) {
        let (x, y, z) = click.pos;
        resync(shared, slot, (x + dx, y + dy, z + dz));
    }
    if placed.is_none() && slot.spends() {
        // The client may have taken one off its count for a block that was refused.
        let hand = slot.selected_hotbar();
        let stack = slot.inventory().map_or_else(|| vec![0], |inv| inv[36 + usize::from(hand)].clone());
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(hand), stack }));
    }
    acknowledge(shared, slot, click.sequence);
}

/// The statistic that opening a block counts for.
fn statistic_of(name: &str) -> Option<&'static str> {
    Some(match name {
        n if n == "chest" || n.ends_with("copper_chest") => "open_chest",
        "trapped_chest" => "trigger_trapped_chest",
        "ender_chest" => "open_enderchest",
        "barrel" => "open_barrel",
        "crafting_table" => "interact_with_crafting_table",
        "furnace" => "interact_with_furnace",
        "blast_furnace" => "interact_with_blast_furnace",
        "smoker" => "interact_with_smoker",
        "stonecutter" => "interact_with_stonecutter",
        "smithing_table" => "interact_with_smithing_table",
        "grindstone" => "interact_with_grindstone",
        "loom" => "interact_with_loom",
        "cartography_table" => "interact_with_cartography_table",
        "brewing_stand" => "interact_with_brewingstand",
        "beacon" => "interact_with_beacon",
        "dispenser" => "inspect_dispenser",
        "dropper" => "inspect_dropper",
        "hopper" => "inspect_hopper",
        n if n.ends_with("anvil") => "interact_with_anvil",
        n if n.ends_with("shulker_box") => "open_shulker_box",
        _ => return None,
    })
}

/// What a player holds in the main hand, as raw bytes.
fn held_stack(slot: &PlayerSlot<'_>) -> Vec<u8> {
    slot.inventory().map_or_else(|| vec![0], |inv| inv[36 + usize::from(slot.selected_hotbar())].clone())
}

/// The spot on a block or on water a player looks at, if any is within reach.
fn aimed_at(shared: &Shared, eye: (f64, f64, f64), yaw: f32, pitch: f32, reach: f64) -> Option<(f64, f64, f64)> {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    let way = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let at = |t: f64| (eye.0 + way.0 * t, eye.1 + way.1 * t, eye.2 + way.2 * t);
    let blocks = shared.world.blocks();
    let inside = |p: (f64, f64, f64)| {
        let cell = (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
        let within = (p.0 - f64::from(cell.0), p.1 - f64::from(cell.1), p.2 - f64::from(cell.2));
        shared.world.block_at(cell.0, cell.1, cell.2).is_some_and(|state| {
            let wet = blocks.fluid_of(state).is_some_and(|(_, level)| {
                let above = shared.world.block_at(cell.0, cell.1 + 1, cell.2).is_some_and(|s| blocks.fluid_of(s).is_some());
                within.1 <= if above { 1.0 } else if level == 0 || level >= 8 { 8.0 / 9.0 } else { f64::from(8 - level) / 9.0 }
            });
            wet || crate::physics::boxes_of(state).iter().any(|b| {
                let side = |v: f64, i: usize| v * 64.0 >= f64::from(b[i]) && v * 64.0 <= f64::from(b[i + 3]);
                side(within.0, 0) && side(within.1, 1) && side(within.2, 2)
            })
        })
    };
    let steps = (reach / 0.05) as i32;
    let hit = (0..=steps).map(|i| f64::from(i) * 0.05).find(|t| inside(at(*t)))?;
    // To a hair of where it goes in, on this side.
    let (mut out, mut into) = ((hit - 0.05).max(0.0), hit);
    for _ in 0..20 {
        let half = (out + into) / 2.0;
        if inside(at(half)) { into = half } else { out = half }
    }
    let mut spot = at(out);
    // (On top of a block or water it stands right on it.)
    let top = at(into).1;
    if way.1 < 0.0 && (top * 64.0 - (top * 64.0).round()).abs() < 1.0e-3 {
        spot.1 = (top * 64.0).round() / 64.0;
    }
    Some(spot)
}

/// A minecart used on a rail: it is put there, and survival uses it up.
fn use_vehicle(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let Some(held) = slot.held_item().and_then(crate::drops::item_name).filter(|n| n.ends_with("minecart")) else { return false };
    if !slot.reaches(click.pos) || !shared.vehicles.place(shared, held, Some(&held_stack(slot)), click.pos) {
        return false;
    }
    if slot.spends() {
        let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
    }
    true
}

/// Something used on a vault: its key, or what does not fit it.
fn use_key(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    slot.reaches(click.pos) && shared.vaults.use_on(shared, slot, click.pos)
}

/// An end crystal put on obsidian or bedrock.
fn use_crystal(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    if slot.held_item().and_then(crate::drops::item_name) != Some("end_crystal") || !slot.reaches(click.pos) || !shared.fight.place_crystal(shared, click.pos) {
        return false;
    }
    if slot.spends() {
        let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
    }
    true
}

/// What a block put in the same place takes the place of.
pub fn replaceable(name: &str) -> bool {
    // (Water and lava are asked about on their own.)
    !matches!(name, "water" | "lava" | "bubble_column") && crate::script::packs::in_tag("block", "replaceable", name)
}

/// An item frame or painting put against a block's face, or an armor stand put on the ground.
fn use_frame(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let Some(held) = slot.held_item().and_then(crate::drops::item_name).filter(|n| matches!(*n, "item_frame" | "glow_item_frame" | "painting" | "armor_stand") || n.ends_with("_cushion")) else { return false };
    let Some((dx, dy, dz)) = face_offset(click.face) else { return false };
    // (An armor stand takes the place of grass, as a block does.)
    let soft = (held == "armor_stand" || held.ends_with("_cushion")) && shared.world.block_at(click.pos.0, click.pos.1, click.pos.2).is_some_and(|s| replaceable(shared.world.blocks().name_of(s)));
    let beside = if soft { click.pos } else { (click.pos.0 + dx, click.pos.1 + dy, click.pos.2 + dz) };
    let cushion = held.ends_with("_cushion");
    if cushion && click.face != 1 {
        return false;
    }
    if slot.reaches(click.pos) && crate::java::pouring("hang", slot, beside, i32::from(click.face), held, click.off_hand) {
        return false;
    }
    if !slot.reaches(click.pos) || !(if cushion {
        shared.props.lay(shared, &slot.held_stack().to_raw(), beside, f64::from(click.pos.1) + f64::from(click.cursor[1]), slot.rotation().0)
    } else {
        shared.props.place(shared, &slot.held_stack().to_raw(), beside, click.face, slot.rotation().0)
    }) {
        return false;
    }
    if slot.spends() {
        let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
    }
    true
}

/// A spawn egg used on a block: a spawner takes its creature, anywhere else
/// the creature appears beside the face clicked. Survival uses the egg up.
fn use_spawn_egg(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let Some(held) = slot.held_item().and_then(crate::drops::item_name).filter(|n| n.ends_with("_spawn_egg")) else { return false };
    let Some((dx, dy, dz)) = face_offset(click.face) else { return false };
    let beside = (click.pos.0 + dx, click.pos.1 + dy, click.pos.2 + dz);
    if !shared.mobs.use_egg(shared, held, click.pos, beside) {
        return false;
    }
    if slot.spends() {
        let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
        shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
    }
    true
}

/// The named block arrangements some advancements ask for around a block just placed.
fn arrangement(shared: &Shared, at: (i32, i32, i32), state: u16) -> Option<&'static str> {
    let blocks = shared.world.blocks();
    let here = blocks.name_of(state);
    let pale_log = |name: &str| crate::script::packs::in_tag("block", "pale_oak_logs", name);
    // A pale oak log with a creaking heart and another pale oak log along the same axis.
    if pale_log(here) {
        for (axis, (dx, dy, dz)) in [("x", (1, 0, 0)), ("y", (0, 1, 0)), ("z", (0, 0, 1))] {
            if blocks.property(state, "axis") != Some(axis) {
                continue;
            }
            let log = |pos: (i32, i32, i32)| shared.world.block_at(pos.0, pos.1, pos.2).is_some_and(|s| pale_log(blocks.name_of(s)) && blocks.property(s, "axis") == Some(axis));
            for sign in [-1, 1] {
                let heart = (at.0 + dx * sign, at.1 + dy * sign, at.2 + dz * sign);
                let end = (at.0 + dx * sign * 2, at.1 + dy * sign * 2, at.2 + dz * sign * 2);
                if shared.world.block_at(heart.0, heart.1, heart.2).is_some_and(|s| blocks.name_of(s) == "creaking_heart" && blocks.property(s, "axis") == Some(axis)) && log(end) {
                    return Some("heart_line");
                }
            }
        }
    }
    // A chiseled bookshelf with a comparator beside it facing it (or that comparator placed).
    if here == "chiseled_bookshelf" {
        for (dx, dz, facing) in [(1, 0, "west"), (-1, 0, "east"), (0, 1, "north"), (0, -1, "south")] {
            if shared.world.block_at(at.0 + dx, at.1, at.2 + dz).is_some_and(|s| blocks.name_of(s) == "comparator" && blocks.property(s, "facing") == Some(facing)) {
                return Some("powers_shelf");
            }
        }
    }
    if here == "comparator" {
        let (dx, dz) = match blocks.property(state, "facing")? {
            "north" => (0, -1),
            "south" => (0, 1),
            "west" => (-1, 0),
            "east" => (1, 0),
            _ => return None,
        };
        if shared.world.block_at(at.0 + dx, at.1, at.2 + dz).is_some_and(|s| blocks.name_of(s) == "chiseled_bookshelf") {
            return Some("powers_shelf");
        }
    }
    None
}

/// Whether a block stops players walking through it.
fn solid(blocks: &crate::world::WorldBlocks, state: u16) -> bool {
    // Everything gets in a player's way except the few blocks one can stand
    // in: plants, torches, signs, rails, buttons and the like.
    let n = blocks.name_of(state);
    let thin = ["torch", "_sign", "banner", "rail", "button", "pressure_plate", "lever", "redstone_wire", "tripwire", "vine", "sugar_cane", "kelp", "seagrass", "_fan", "coral", "mushroom", "roots", "sprouts", "fungus", "nether_wart", "wheat", "carrots", "potatoes", "beetroots", "_stem", "fire", "cobweb", "comparator", "repeater", "lichen", "sculk_vein", "propagule", "dripleaf", "spore_blossom", "pitcher", "torchflower", "eyeblossom"];
    let open = blocks.is_air(state) || blocks.liquid_of(state).is_some() || crate::mobs::walk_through(n) || (thin.iter().any(|t| n.contains(t)) && !n.ends_with("_block") && !n.contains("coral_block") && n != "mushroom_stem");
    !open
}

/// How a plant is put in the ground: cocoa on the side of a log, bamboo as a shoot first, and
/// long plants at an age that says how far they still grow. `None` where it does not go.
fn planted(shared: &Shared, pos: (i32, i32, i32), state: u16, face: u8) -> Option<u16> {
    let blocks = shared.world.blocks();
    Some(match blocks.name_of(state) {
        "cocoa" => blocks.changed(state, &[("facing", ["", "", "south", "north", "east", "west"].get(usize::from(face)).filter(|f| !f.is_empty())?)]),
        "bamboo" => match shared.world.block_at(pos.0, pos.1 - 1, pos.2).map_or("", |s| blocks.name_of(s)) {
            "bamboo" | "bamboo_sapling" => state,
            _ => blocks.state_of("bamboo_sapling")?,
        },
        "kelp" | "twisting_vines" | "weeping_vines" | "cave_vines" => blocks.changed(state, &[("age", &crate::enchant::chance(25).to_string())]),
        _ => state,
    })
}

/// Where scaffolding used on scaffolding goes: the first free place on top of it, or outwards when
/// its top is clicked (or that way from the face clicked, sneaking).
fn scaffold_end(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> Option<(i32, i32, i32)> {
    let blocks = shared.world.blocks();
    let look = match (slot.rotation().0 / 90.0 + 0.5).floor().rem_euclid(4.0) as i32 {
        0 => (0, 0, 1),
        1 => (-1, 0, 0),
        2 => (0, 0, -1),
        _ => (1, 0, 0),
    };
    let d = if slot.is_sneaking() { face_offset(click.face)? } else if click.face == 1 { look } else { (0, 1, 0) };
    let mut at = click.pos;
    let mut out = 0;
    while out < 7 {
        at = (at.0 + d.0, at.1 + d.1, at.2 + d.2);
        let there = shared.world.block_at(at.0, at.1, at.2)?;
        let name = blocks.name_of(there);
        if name != "scaffolding" {
            return (blocks.is_air(there) || blocks.liquid_of(there).is_some() || replaceable(name)).then_some(at);
        }
        out += i32::from(d.1 == 0);
    }
    None
}

/// A block that lost what held it pops off as if broken: pieces fly, and it drops what it would
/// (once, for a tall one).
pub fn come_loose(shared: &Shared, pos: (i32, i32, i32), state: u16) {
    if shared.world.blocks().property(state, "half") == Some("upper") {
        shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: titan_protocol::packets::play::LevelEvent::BLOCK_BROKEN, pos, data: i32::from(state) }), pos.0, pos.2);
        let _ = shared.take_block(pos);
    } else {
        smash(shared, pos, state);
    }
    connect::refresh(shared, pos);
}

/// Right-clicking a door, trapdoor, fence gate or lever flips it. Returns
/// whether the block was one of those.
fn interact(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, click: &UseItemOn) -> bool {
    let blocks = shared.world.blocks();
    let (x, y, z) = click.pos;
    let Some(state) = shared.world.block_at(x, y, z) else { return false };
    let name = blocks.name_of(state);
    // The off hand only puts things in and on blocks.
    if click.off_hand {
        return crate::blockuse::used(shared, slot, click.pos, name);
    }
    if open_window(shared, slot, hotbar, click.pos, name) {
        return true;
    }
    if crate::blockuse::used(shared, slot, click.pos, name) {
        return true;
    }
    if crate::script::blocks::is_command_block(name) && crate::script::blocks::may(slot) && slot.reaches(click.pos) {
        crate::script::blocks::open(shared, slot, click.pos);
        return true;
    }
    // Their game opens the screens of these by itself.
    if crate::mapmaker::is_ours(name) && crate::script::blocks::may(slot) && slot.reaches(click.pos) {
        if shared.world.entities().shown(click.pos).is_none() {
            furnish(shared, click.pos, state);
            crate::script::blocks::show(shared, click.pos);
        }
        return true;
    }
    // Redstone ore glows at a touch, and that is all that comes of it but for a block put on it.
    if matches!(name, "redstone_ore" | "deepslate_redstone_ore") && slot.reaches(click.pos) {
        crate::redstone::lit_ore(shared, click.pos);
        return !slot.held_item().is_some_and(|i| blocks.state_for_item(i).is_some());
    }
    // A head goes on top of a note block rather than changing its note.
    if name == "note_block" && click.face == 1 && slot.held_item().and_then(crate::drops::item_name).is_some_and(|n| crate::script::packs::in_tag("item", "note_block_top_instruments", n)) {
        return false;
    }
    set_by_hand(shared, slot, click, state)
}

/// Opens the window of a block that has one. A chest or furnace that has no contents recorded
/// yet (made by the terrain, or by an older version) gets an empty one.
pub(crate) fn open_window(shared: &Shared, slot: &PlayerSlot<'_>, hotbar: &Hotbar, pos: (i32, i32, i32), name: &str) -> bool {
    let has_window = matches!(name, "crafting_table" | "ender_chest") || crate::container::is_chest(name) || crate::container::furnace_kind(name).is_some() || crate::container::box_of(name).is_some() || crate::container::bench_of(name).is_some();
    if has_window && slot.reaches(pos) {
        if let Some(stat) = statistic_of(name) {
            shared.statistics.one(slot.uuid(), stat);
        }
        match name {
            "ender_chest" => crate::container::open_ender(shared, slot, hotbar, pos),
            n if crate::container::box_of(n).is_some() => crate::container::open_box(shared, slot, hotbar, pos, n),
            n if crate::container::bench_of(n).is_some() => crate::container::open_bench(shared, slot, hotbar, n, pos),
            n if crate::container::is_chest(n) => {
                looted(shared, slot, pos);
                shared.world.fill_loot(shared, pos, crate::blockentity::CHEST_SLOTS);
                shared.world.entities().create_chest(pos);
                crate::container::open_chest(shared, slot, hotbar, pos);
            }
            n if crate::container::furnace_kind(n).is_some() => {
                shared.world.entities().create_furnace_kind(pos, crate::container::furnace_kind(n).unwrap_or(0));
                crate::container::open_furnace(shared, slot, hotbar, pos);
            }
            _ => crate::container::open_table(shared, slot, hotbar),
        }
        return true;
    }
    false
}

/// What a click with nothing special in hand changes: redstone parts, signs, doors, levers.
fn set_by_hand(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16) -> bool {
    let blocks = shared.world.blocks();
    let (x, y, z) = click.pos;
    let Some(def) = blocks.def_of(state) else { return false };
    // Redstone parts set by hand: a repeater's delay, a comparator's mode, a
    // note block's note, a daylight detector turned night-side up, dust as a
    // dot or a cross. (In adventure mode only a note block may be changed.)
    if slot.reaches(click.pos) && (slot.game_mode() < 2 || def.name == "note_block") {
        let changed = match def.name.as_str() {
            "repeater" => {
                let next = match def.get(state, "delay") { Some("1") => "2", Some("2") => "3", Some("3") => "4", _ => "1" };
                Some(def.with(state, &[("delay", next)]))
            }
            "comparator" => Some(def.with(state, &[("mode", if def.get(state, "mode") == Some("compare") { "subtract" } else { "compare" })])),
            "daylight_detector" => Some(def.with(state, &[("inverted", if def.get(state, "inverted") == Some("true") { "false" } else { "true" })])),
            "note_block" => {
                let note = (def.get(state, "note").and_then(|n| n.parse::<u8>().ok()).unwrap_or(0) + 1) % 25;
                Some(def.with(state, &[("note", &note.to_string())]))
            }
            "redstone_wire" => {
                let sides = ["north", "south", "east", "west"];
                let dot = sides.iter().all(|k| def.get(state, k) == Some("none"));
                let cross = sides.iter().all(|k| def.get(state, k) == Some("side"));
                let lone = [(0, -1), (0, 1), (1, 0), (-1, 0)].iter().all(|(dx, dz)| {
                    let q = (x + dx, y, z + dz);
                    !shared.world.block_at(q.0, q.1, q.2).is_some_and(|s| blocks.name_of(s) == "redstone_wire")
                });
                if lone && (dot || cross) {
                    let to = if dot { "side" } else { "none" };
                    Some(def.with(state, &[("north", to), ("south", to), ("east", to), ("west", to)]))
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(next) = changed {
            let _ = shared.edit_block(click.pos, next);
            if def.name == "note_block" {
                shared.statistics.one(slot.uuid(), "tune_noteblock");
                crate::redstone::play_note(shared, click.pos);
                shared.statistics.one(slot.uuid(), "play_noteblock");
            }
            if def.name == "comparator" {
                let on = def.get(state, "mode") == Some("compare");
                if let Some(sound) = crate::sounds::id("block.comparator.click") {
                    shared.players.broadcast_near(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5), volume: 0.3, pitch: if on { 0.55 } else { 0.5 } }), x, z);
                }
            }
            return true;
        }
    }
    let works = def.has("open") && !def.name.starts_with("iron_") || def.name == "lever" || def.name.ends_with("_button");
    if !works || !(slot.reaches(click.pos) || def.name.ends_with("_button")) {
        return false;
    }
    if slot.reaches(click.pos) {
        flip(shared, click.pos, state);
        // What it sounds like. A lever's click and a button's are for everyone to hear; a door's
        // the player's own game makes for them, so only the others are told (as the game's server does).
        let on = def.get(state, "powered") != Some("true");
        if def.name == "lever" {
            crate::redstone::sound(shared, "block.lever.click", click.pos, 0.3, if on { 0.6 } else { 0.5 });
        } else if def.name.ends_with("_button") {
            if on {
                crate::redstone::pressed_sound(shared, &def.name, click.pos, true);
            }
        } else if let Some(sound) = crate::sounds::id(&crate::redstone::door_sound_name(&def.name, def.get(state, "open") != Some("true"))) {
            let pos = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 0.5, f64::from(click.pos.2) + 0.5);
            shared.players.broadcast_except(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos, volume: 1.0, pitch: 1.0 }), slot.entity_id());
        }
    }
    true
}

/// Works a door, trapdoor, gate, lever or button, by hand or by a gust of wind.
pub fn flip(shared: &Shared, (x, y, z): (i32, i32, i32), state: u16) {
    let Some(def) = shared.world.blocks().def_of(state) else { return };
    let property = if def.has("open") && !def.name.starts_with("iron_") {
        "open"
    } else if def.name == "lever" {
        "powered"
    } else if def.name.ends_with("_button") {
        // A button stays pressed for a moment, then pops back out.
        if def.get(state, "powered") == Some("false") {
            let _ = shared.edit_block((x, y, z), def.with(state, &[("powered", "true")]));
            shared.schedule(if def.name.contains("stone") { 20 } else { 30 }, (x, y, z));
        }
        return;
    } else {
        return;
    };
    let flipped = if def.get(state, property) == Some("true") { "false" } else { "true" };
    let _ = shared.edit_block((x, y, z), def.with(state, &[(property, flipped)]));
    // The other half of a door follows.
    let other_y = match def.get(state, "half") {
        Some("lower") if def.has("hinge") => Some(y + 1),
        Some("upper") if def.has("hinge") => Some(y - 1),
        _ => None,
    };
    if let Some(oy) = other_y
        && let Some(other) = shared.world.block_at(x, oy, z)
        && def.contains(other)
    {
        let _ = shared.edit_block((x, oy, z), def.with(other, &[(property, flipped)]));
    }
}

/// Returns the position of the new block if one was placed.
fn try_place(
    shared: &Shared,
    slot: &PlayerSlot<'_>,
    click: &UseItemOn,
) -> Option<(i32, i32, i32)> {
    let blocks = shared.world.blocks();
    let item = slot.held_item()?;
    let snow = || blocks.state_of("powder_snow").filter(|_| crate::drops::item_name(item) == Some("powder_snow_bucket"));
    let held = blocks.state_for_item(item).or_else(snow)?;
    let (cx, cy, cz) = click.pos;
    let clicked = shared.world.block_at(cx, cy, cz)?;
    if blocks.is_air(clicked) || !slot.reaches(click.pos) {
        return None;
    }
    let (yaw, pitch) = slot.rotation();
    let request = Click { pos: click.pos, face: click.face, cursor: click.cursor, yaw, pitch };
    let mut placement = placement::choose(blocks, held, &request, clicked)?;
    // One more candle (pickle, layer of snow...) where some already are.
    let merged = crate::fitting::stacked(shared, held, click.pos, placement.pos, click.face, slot.is_sneaking());
    if let Some((pos, state)) = merged {
        placement = placement::Placement { pos, state, extra: None };
    } else {
        // Rails, doors, heads and dripstone take their shape from what is round them.
        crate::fitting::fit(shared, &mut placement, click.pos, click.cursor, (yaw, pitch), slot.is_sneaking())?;
    }
    // A chest beside another one joins it into a double chest, unless sneaking.
    let mut joined = None;
    if let Some(def) = blocks.def_of(placement.state).filter(|d| crate::container::is_chest(&d.name)) {
        if !slot.is_sneaking() {
            let facing = def.get(placement.state, "facing").unwrap_or("north").to_owned();
            if let Some((kind, other)) = container::join_on_placement(shared, placement.pos, &facing, &def.name) {
                placement.state = def.with(placement.state, &[("type", kind)]);
                joined = Some((other, kind));
            }
        }
    }
    // Scaffolding used on scaffolding goes on at its end: up, or out the way the player looks.
    if blocks.name_of(clicked) == "scaffolding" && blocks.name_of(placement.state) == "scaffolding" {
        placement.pos = scaffold_end(shared, slot, click)?;
    }
    // Clicking grass, a fern or thin snow puts the block in its place, not beside it.
    if merged.is_none() && placement.extra.is_none() && placement.pos != click.pos && replaceable(blocks.name_of(clicked)) && blocks.name_of(clicked) != blocks.name_of(placement.state) {
        placement.pos = click.pos;
    }
    let (x, y, z) = placement.pos;
    // No higher than this world may be built in (and no lower).
    let (low, high) = shared.limits();
    if !(low..=high).contains(&y) {
        if y > high {
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChat { text: format!("Height limit for building is {high}"), color: Some("red"), overlay: true }));
        }
        return None;
    }
    // A block goes into air, takes the place of grass and the like, or fills the other half of a slab.
    let existing = shared.world.block_at(x, y, z)?;
    let replaced = replaceable(blocks.name_of(existing)).then(|| blocks.name_of(existing).to_owned());
    let free = blocks.is_air(existing) || blocks.liquid_of(existing).is_some() || replaced.is_some() || placement.pos == click.pos || merged.is_some();
    let ok = free && slot.reaches(placement.pos);
    // In water it stands in it, if it can; water plants grow nowhere else.
    let soaked = matches!(blocks.fluid_of(existing), Some((crate::fluid::Fluid::Water, 0 | 8)));
    let name = blocks.name_of(placement.state);
    if matches!(name, "kelp" | "seagrass") && !soaked {
        return None;
    }
    // What clings to more sides of the same place keeps those it had.
    if blocks.name_of(existing) == name && matches!(name, "vine" | "glow_lichen" | "sculk_vein" | "resin_clump") {
        let sides: Vec<(&str, &str)> = ["north", "south", "west", "east", "up", "down"].into_iter().filter(|s| blocks.property(placement.state, s) == Some("true")).map(|s| (s, "true")).collect();
        let more = blocks.changed(existing, &sides);
        if more == existing {
            return None;
        }
        placement.state = more;
    }
    if name == "scaffolding" {
        placement.state = crate::support::scaffolding(shared, placement.pos, placement.state);
        if blocks.property(placement.state, "distance") == Some("7") && blocks.name_of(clicked) != "scaffolding" {
            return None;
        }
    }
    placement.state = in_water(blocks, placement.state, existing);
    placement.state = planted(shared, placement.pos, placement.state, click.face)?;
    // An item may say more of the block it makes (a statue its pose, a light how bright).
    placement.state = as_item_says(blocks, placement.state, &slot.held_stack());
    placement.state = crate::support::under_what_is(shared, placement.pos, placement.state);
    if !ok
        || !crate::support::may_stand(shared, placement.pos, placement.state)
        || (crate::mapmaker::is_masters(blocks.name_of(placement.state)) && !crate::script::blocks::may(slot))
        || (solid(blocks, placement.state) && shared.players.occupies(placement.pos))
        || shared.plugins.on_block_place(shared, slot.name(), placement.pos, blocks.name_of(placement.state))
    {
        return None;
    }
    if let Some(((ex, ey, ez), extra)) = placement.extra {
        let there = shared.world.block_at(ex, ey, ez).filter(|s| blocks.is_air(*s) || blocks.liquid_of(*s).is_some());
        if there.is_none_or(|s| shared.edit_block((ex, ey, ez), in_water(blocks, extra, s)).is_err()) {
            resync(shared, slot, (ex, ey, ez));
            return None;
        }
    }
    // A shulker box holding something the server cannot read stays an item, so nothing is lost.
    let held_stack = slot.held_stack();
    if blocks.name_of(placement.state).ends_with("shulker_box") {
        crate::station::unpack_box(&held_stack.to_raw(), 27)?;
    }
    // A wire takes the shape and power its neighbours give it the moment it is placed, so the
    // client is not first shown a cross that the next redstone tick then changes (which flickers).
    if blocks.name_of(placement.state) == "redstone_wire" {
        placement.state = crate::redstone::placed(shared, placement.pos, placement.state);
    }
    let done = shared.edit_block(placement.pos, placement.state).is_ok();
    if done {
        // The other half of a tall plant that was replaced goes too.
        if let Some(tall) = replaced.filter(|n| matches!(n.as_str(), "tall_grass" | "large_fern" | "tall_seagrass" | "tall_dry_grass")) {
            for other in [(x, y + 1, z), (x, y - 1, z)] {
                if shared.world.block_at(other.0, other.1, other.2).is_some_and(|s| blocks.name_of(s) == tall) {
                    let _ = shared.edit_block(other, 0);
                }
            }
        }
        // (Their own game plays them the sound of it.)
        if let Some((set, place)) = crate::sounds::of(blocks.name_of(placement.state)).and_then(|s| Some((s, s.place?))) {
            let middle = (f64::from(placement.pos.0) + 0.5, f64::from(placement.pos.1) + 0.5, f64::from(placement.pos.2) + 0.5);
            crate::sounds::near(shared, place, titan_protocol::packets::play::sound_source::BLOCKS, middle, ((set.volume + 1.0) / 2.0, set.pitch * 0.8), Some(slot.entity_id()));
        }
        crate::nature::joined(shared, placement.pos, placement.state);
        connect::refresh(shared, placement.pos);
        crate::fitting::after(shared, placement.pos, placement.state);
        match blocks.name_of(placement.state) {
            "pale_moss_carpet" => {
                crate::support::moss_climbs(shared, placement.pos, || crate::enchant::chance(2) == 0);
            }
            "dried_ghast" => {
                let wet = blocks.property(placement.state, "waterlogged") == Some("true");
                crate::redstone::sound(shared, if wet { "block.dried_ghast.place_in_water" } else { "block.dried_ghast.place" }, placement.pos, 1.0, 1.0);
            }
            _ => {}
        }
        if crate::container::is_chest(blocks.name_of(placement.state)) {
            shared.world.entities().create_chest(placement.pos);
        }
        if let Some((slots, _, _)) = crate::container::box_of(blocks.name_of(placement.state)) {
            shared.world.entities().create_box(placement.pos, slots);
        }
        if let Some(kind) = crate::container::furnace_kind(blocks.name_of(placement.state)) {
            shared.world.entities().create_furnace_kind(placement.pos, kind);
        }
        settle_in(shared, placement.pos, blocks.name_of(placement.state), &held_stack);
        if let Some((other, kind)) = joined {
            if let Some(state) = shared.world.block_at(other.0, other.1, other.2) {
                if let Some(def) = blocks.def_of(state) {
                    let _ = shared.edit_block(other, def.with(state, &[("type", container::partner_kind(kind))]));
                }
            }
        }
        if crate::script::blocks::is_command_block(blocks.name_of(placement.state)) {
            furnish(shared, placement.pos, placement.state);
        }
        // A banner's patterns, a pot's sherds, whose head it is: everyone is shown them.
        let name = blocks.name_of(placement.state);
        let mut holds = crate::mapmaker::fresh(shared, placement.state).unwrap_or_else(|| crate::blockuse::data_of_item(name, &slot.held_stack()));
        if name == "structure_block" {
            crate::script::snbt::put(&mut holds, "author", crate::nbt::Tag::String(slot.name().to_owned()));
        }
        if shared.world.entities().put(placement.pos, name, holds) {
            crate::script::blocks::show(shared, placement.pos);
        }
        // What the item says the block's own data is.
        if let Some(Some(said)) = crate::components::own(&held_stack.data, "block_entity_data") {
            let kind = crate::blockentity::id_of(name);
            let same = kind.is_some() && said.get("id").and_then(crate::nbt::Tag::as_str).map(|n| n.trim_start_matches("minecraft:")) == kind;
            // (What commands and spawners do is for operators.)
            let anyone = !matches!(kind, Some("command_block" | "lectern" | "sign" | "hanging_sign" | "mob_spawner" | "trial_spawner"));
            if is_sign(blocks, placement.state) {
                shared.world.entities().create(placement.pos, name.contains("hanging"));
            }
            if same && (anyone || crate::script::blocks::may(slot)) {
                let mut now = crate::script::data::block_nbt(shared, placement.pos).unwrap_or_else(|| crate::nbt::Tag::Compound(Vec::new()));
                crate::script::snbt::merge(&mut now, &said);
                crate::script::data::set_block_nbt(shared, placement.pos, &now);
                // (A lectern shows the book it came with.)
                if kind == Some("lectern") && said.get("Book").is_some() {
                    let _ = shared.edit_block(placement.pos, blocks.changed(placement.state, &[("has_book", "true")]));
                }
            }
        }
        // A new sign gets its (blank) text and the player writes on it.
        if is_sign(blocks, placement.state) {
            shared.world.entities().create(placement.pos, blocks.def_of(placement.state).is_some_and(|d| d.name.contains("hanging")));
            shared.world.forget_encoding((placement.pos.0 >> 4, placement.pos.2 >> 4));
            write_on(shared, slot, placement.pos, true);
        }
    }
    done.then_some(placement.pos)
}

/// A container just put down has what its item had in it, and is called and locked as that was.
pub fn settle_in(shared: &Shared, pos: (i32, i32, i32), name: &str, item: &crate::menu::Stack) {
    let kept = shared.world.entities();
    if item.data.len() < 3 {
        return;
    }
    if kept.shown(pos).is_none() && !matches!(name, "campfire" | "soul_campfire" | "decorated_pot" | "jukebox") && !name.ends_with("_banner") && !name.ends_with("_head") && !name.ends_with("_skull") {
        let labels = crate::blockuse::data_of_item(name, item);
        if !labels.is_empty() {
            kept.set_labels(pos, labels);
        }
    }
    if crate::mobs::hive::is_hive(name) {
        if let Some(Some(bees)) = crate::components::own(&item.data, "bees") {
            kept.set_bees(pos, crate::blockentity::Occupant::list(&bees));
        }
    }
    if !matches!(crate::components::own(&item.data, "container"), Some(Some(_))) {
        return;
    }
    if crate::container::furnace_kind(name).is_some() {
        if let Some(items) = crate::station::unpack_box(&item.to_raw(), 3).and_then(|s| s.try_into().ok()) {
            kept.set_furnace_items(pos, items);
        }
    } else if let Some(contents) = crate::container::slots_of(name).filter(|s| *s > 1).and_then(|slots| crate::station::unpack_box(&item.to_raw(), slots)) {
        kept.set_chest(pos, contents);
    }
}

/// A block with the properties its item carries for it (the game's `block_state` component).
fn as_item_says(blocks: &crate::world::WorldBlocks, state: u16, item: &crate::menu::Stack) -> u16 {
    if item.data.len() < 3 {
        return state;
    }
    let parts = crate::components::to_nbt(&item.data);
    let Some((_, crate::nbt::Tag::Compound(said))) = parts.iter().find(|(k, _)| k.trim_start_matches("minecraft:") == "block_state") else { return state };
    let Some(def) = blocks.def_of(state) else { return state };
    said.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.as_str(), v))).filter(|(k, v)| def.values(k).is_some_and(|all| all.iter().any(|a| a == v))).fold(state, |s, change| blocks.changed(s, &[change]))
}

/// A block to be put where `existing` is: with the water there round it, if it can stand in water
/// (a campfire is out then).
fn in_water(blocks: &crate::world::WorldBlocks, state: u16, existing: u16) -> u16 {
    let same = blocks.name_of(existing) == blocks.name_of(state);
    let Some(now) = blocks.property(state, "waterlogged") else { return state };
    let wet = blocks.fluid_of(existing) == Some((crate::fluid::Fluid::Water, 0)) && crate::fluid::fills(blocks, state);
    // (A second slab or candle on the first keeps what that one had.)
    if (now == "true") == wet && !same {
        return state;
    }
    let state = blocks.changed(state, &[("waterlogged", if wet { "true" } else { "false" })]);
    if wet && blocks.name_of(state).ends_with("campfire") { blocks.changed(state, &[("lit", "false")]) } else { state }
}

/// Whether the state is a standing or wall sign.
fn is_sign(blocks: &crate::world::WorldBlocks, state: u16) -> bool {
    blocks.name_of(state).ends_with("_sign")
}

/// Whether somebody else is writing on the sign at `pos`, still near enough to.
pub fn being_written(shared: &Shared, slot: &PlayerSlot<'_>, pos: (i32, i32, i32)) -> bool {
    let Some(who) = shared.writers().get(&pos).copied().filter(|w| *w != slot.uuid()) else { return false };
    let there = shared.players.someone(who).is_some_and(|(_, _, _, view, at, _)| view.dim == shared.dim && within_reach(at, pos, 4.0));
    if !there {
        shared.writers().remove(&pos);
    }
    there
}

/// The player starts writing on a sign, and nobody else may meanwhile.
pub fn write_on(shared: &Shared, slot: &PlayerSlot<'_>, pos: (i32, i32, i32), front: bool) {
    if crate::happen::tell(crate::happen::Of::OpenSign, || about![slot.uuid(), pos.0, pos.1, pos.2, front]).no() {
        return;
    }
    let mut writers = shared.writers();
    // (One at a time each: whatever they wrote on before, they are done with.)
    writers.retain(|_, w| *w != slot.uuid());
    writers.insert(pos, slot.uuid());
    drop(writers);
    shared.players.send_to(slot.entity_id(), frame(&OpenSignEditor { pos, front }));
}

/// The player finished writing on a sign.
pub fn handle_sign_update(shared: &Shared, slot: &PlayerSlot<'_>, update: &UpdateSign) {
    if slot.game_mode() >= 2 || shared.writers().get(&update.pos) != Some(&slot.uuid()) {
        return;
    }
    shared.writers().remove(&update.pos);
    let lines: [String; 4] = std::array::from_fn(|i| update.lines[i].chars().filter(|c| !c.is_control()).take(crate::blockentity::MAX_LINE).collect());
    let Some(lines) = crate::java::sign_written(slot.uuid(), update.pos, update.front, lines) else {
        // (Their game shows what they wrote: it is told what stands there.)
        if let Some(sign) = shared.world.entities().get(update.pos) {
            shared.players.send_to(slot.entity_id(), frame(&BlockEntityData { pos: update.pos, kind: sign.kind(), nbt: sign.nbt() }));
        }
        return;
    };
    if shared.world.entities().edit(update.pos, update.front, lines) {
        let chunk = (update.pos.0 >> 4, update.pos.2 >> 4);
        shared.world.forget_encoding(chunk);
        if let Some(sign) = shared.world.entities().get(update.pos) {
            shared.players.broadcast(frame(&BlockEntityData { pos: update.pos, kind: sign.kind(), nbt: sign.nbt() }));
        }
    }
}

/// The blocks piglins guard (the game's `guarded_by_piglins` tag).
fn guarded_by_piglins(name: &str) -> bool {
    matches!(name, "gold_block" | "barrel" | "chest" | "ender_chest" | "gilded_blackstone" | "trapped_chest" | "raw_gold_block" | "gold_ore" | "deepslate_gold_ore" | "nether_gold_ore")
        || name.ends_with("shulker_box")
        || name.contains("copper_chest")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_projectile_does_to_a_block() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let at = (4, -60, 4);
        let hit = |name: &str| {
            shared.edit_block(at, blocks.parse_state(name).unwrap()).unwrap();
            hit_by_projectile(&shared, at, (4.0, -59.5, 4.5), None);
            shared.world.block_at(4, -60, 4).unwrap()
        };
        assert_eq!(blocks.property(hit("big_dripleaf"), "tilt"), Some("full"));
        assert_ne!(blocks.property(hit("target"), "power"), Some("0"));
        assert_eq!(hit("chorus_flower"), 0);
        // A bell on the floor swings on its front and back, one on a wall on its sides.
        let bell = |a: &str| blocks.parse_state(&format!("bell[attachment={a},facing=north]")).unwrap();
        assert!(rings(blocks, bell("floor"), 2, 0.5) && !rings(blocks, bell("floor"), 4, 0.5) && !rings(blocks, bell("floor"), 2, 0.9));
        assert!(rings(blocks, bell("single_wall"), 5, 0.5) && !rings(blocks, bell("single_wall"), 3, 0.5));
        assert!(rings(blocks, bell("ceiling"), 5, 0.5) && !rings(blocks, bell("ceiling"), 1, 0.5));
    }

    #[test]
    fn a_new_world_may_start_with_a_bonus_chest() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let at = bonus_chest(&shared).expect("there is room by the spawn");
        let blocks = shared.world.blocks();
        let name = |p: (i32, i32, i32)| blocks.name_of(shared.world.block_at(p.0, p.1, p.2).unwrap());
        assert_eq!(name(at), "chest");
        let spawn = shared.world.spawn();
        assert!((at.0 >> 4, at.2 >> 4) == ((spawn.0.floor() as i32) >> 4, (spawn.2.floor() as i32) >> 4));
        assert_eq!([(1, 0), (-1, 0), (0, 1), (0, -1)].iter().filter(|d| name((at.0 + d.0, at.1, at.2 + d.1)) == "torch").count(), 4);
        let inside = shared.world.entities().chest(at).expect("it holds something");
        assert!(inside.iter().any(|s| s.first().is_some_and(|c| *c != 0)), "tools and food");
    }

    #[test]
    fn the_protected_square_is_measured_from_the_spawn() {
        let spawn = (8.5, 70.0, -3.5);
        assert!(near_spawn(spawn, (8, 0, -4), 16) && near_spawn(spawn, (24, 300, -20), 16) && near_spawn(spawn, (-8, 64, 12), 16));
        assert!(!near_spawn(spawn, (25, 64, -4), 16) && !near_spawn(spawn, (8, 64, 13), 16));
        // With no operators, or for one, or with the setting at 0, nothing is protected.
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(88), "Nobody", shared.next_entity_id()).unwrap();
        let spawn = shared.world.spawn();
        assert!(!guarded(&shared, &slot, (spawn.0 as i32, 0, spawn.2 as i32)));
    }

    #[test]
    fn one_player_at_a_time_writes_on_a_sign() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let join = |n: u128, name: &str| {
            let slot = shared.players.reserve(uuid::Uuid::from_u128(n), name, shared.next_entity_id()).unwrap();
            slot.announce();
            shared.players.teleport(name, (4.5, -59.0, 6.5));
            slot
        };
        let (a, b) = (join(71, "First"), join(72, "Second"));
        let at = (4, -59, 4);
        shared.edit_block(at, shared.world.blocks().state_of("oak_sign").unwrap()).unwrap();
        shared.world.entities().create(at, false);
        write_on(&shared, &a, at, true);
        assert!(being_written(&shared, &b, at) && !being_written(&shared, &a, at));
        let write = |slot: &PlayerSlot<'_>, text: &str| {
            handle_sign_update(&shared, slot, &UpdateSign { pos: at, front: true, lines: std::array::from_fn(|_| text.to_owned()) });
            shared.world.entities().get(at).unwrap().front[0].clone()
        };
        assert_eq!(write(&b, "no"), "", "it is not theirs to write on");
        assert_eq!(write(&a, "mine"), "mine");
        assert_eq!(write(&a, "again"), "mine", "only what they opened it for");
        write_on(&shared, &a, at, true);
        shared.players.teleport("First", (90.0, -59.0, 6.5));
        assert!(!being_written(&shared, &b, at), "whoever left is done with it");
    }

    /// In creative a piston's base goes with its head and leaves nothing.
    #[test]
    fn a_pistons_head_broken_in_creative_takes_the_base_and_drops_nothing() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(7), "Maker", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        for (mode, left) in [(1, 0), (0, 1)] {
            shared.players.set_game_mode_for_tests(slot.uuid(), mode);
            for (pos, spec) in [((2, -60, 0), "piston[extended=true,facing=up]"), ((2, -59, 0), "piston_head[facing=up,short=false,type=normal]")] {
                shared.edit_unseen(&[(pos, shared.world.blocks().parse_state(spec).unwrap())]);
            }
            if mode == 1 {
                handle_action(&shared, &slot, &PlayerAction { action: BlockAction::StartDestroy, pos: (2, -59, 0), face: 1, sequence: 1 });
            } else {
                shared.take_block((2, -59, 0)).unwrap();
            }
            assert_eq!((shared.world.block_at(2, -60, 0), shared.world.block_at(2, -59, 0)), (Some(0), Some(0)));
            assert_eq!(shared.drops.swept().len(), left);
        }
    }

    #[test]
    fn a_block_dug_too_fast_breaks_when_its_time_has_come() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(7), "Fast", 99).unwrap();
        let _ = slot.announce();
        shared.players.set_game_mode_for_tests(slot.uuid(), 0);
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 0.5)), rotation: None, on_ground: true });
        let (first, second) = ((1, -61, 0), (0, -61, 1));
        let there = |p: (i32, i32, i32)| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| !shared.world.blocks().is_air(s));
        let dig = |action, pos| handle_action(&shared, &slot, &PlayerAction { action, pos, face: 1, sequence: 1 });
        dig(BlockAction::StartDestroy, first);
        dig(BlockAction::StopDestroy, first);
        // On to the next already.
        dig(BlockAction::StartDestroy, second);
        finish_dig(&shared, &slot);
        assert!(there(first), "grass takes a moment by hand");
        std::thread::sleep(std::time::Duration::from_millis(950));
        finish_dig(&shared, &slot);
        assert!(!there(first) && there(second));
        assert!(slot.dig_time(second).is_some(), "still at the second");
    }

    #[test]
    fn only_empty_slots_of_a_crafter_are_switched_off() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let at = (4, -59, 4);
        let state = shared.world.blocks().state_of("crafter").unwrap();
        shared.edit_block(at, state).unwrap();
        furnish(&shared, at, state);
        let kept = shared.world.entities();
        kept.set_mark(at, 0b101);
        assert_eq!(kept.switched_off(at), 0b101);
        let mut slots = kept.chest(at).unwrap();
        slots[0] = crate::drops::stack_of(1, 1);
        kept.set_chest(at, slots);
        assert_eq!(kept.switched_off(at), 0b100);
    }

    #[test]
    fn a_container_keeps_its_name_lock_and_things() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let made = |text: &str| crate::menu::Stack::from_raw(&crate::playerdata::item_from_tag(&crate::script::snbt::parse(text).unwrap()).unwrap());
        let at = (4, -60, 4);
        for (block, extra) in [("shulker_box", ",lock:{items:\"stick\"}"), ("barrel", ""), ("furnace", ""), ("chest", "")] {
            let state = blocks.state_of(block).unwrap();
            shared.edit_block(at, state).unwrap();
            furnish(&shared, at, state);
            settle_in(&shared, at, block, &made(&format!("{{id:\"{block}\",count:1,components:{{custom_name:\"Mine\",container:[{{slot:1,item:{{id:\"coal\",count:3}}}}]{extra}}}}}")));
            let data = crate::script::data::block_nbt(&shared, at).unwrap();
            assert_eq!(data.get("CustomName").and_then(crate::nbt::Tag::as_str), Some("Mine"), "{block}");
            assert_eq!(data.get("Items").and_then(crate::nbt::Tag::as_list).map(<[_]>::len), Some(1), "{block}");
            assert_eq!(data.get("lock").is_some(), !extra.is_empty());
            // It is the same told again, and goes with the block.
            crate::script::data::set_block_nbt(&shared, at, &data);
            assert_eq!(shared.world.entities().label(at, "CustomName"), Some(crate::nbt::Tag::String("Mine".to_owned())));
            let kept = kept_by(&shared, at, Some(state));
            let fallen = crate::script::loot::block(&shared, at, state, Some(&made("{id:\"iron_pickaxe\",count:1}")), kept, None);
            let stack = crate::menu::Stack::from_raw(&fallen[0]);
            assert_eq!(crate::enchant::name(&stack).as_deref(), Some("Mine"), "{block}");
            let inside = crate::station::unpack_box(&fallen[0], 27).unwrap().iter().filter(|s| s.len() > 1).count();
            assert_eq!(inside, usize::from(block == "shulker_box"), "{block}");
            shared.edit_block(at, 0).unwrap();
            shared.world.entities().remove(at);
            assert!(shared.world.entities().label(at, "CustomName").is_none());
        }
    }

    #[test]
    fn hotbar_selection_takes_only_nine_slots() {
        let mut bar = Hotbar::default();
        assert!(bar.select(2) && bar.select(8));
        assert!(!bar.select(9) && !bar.select(-1), "only slots 0 to 8 exist");
    }

    #[test]
    fn reach_is_measured_from_the_eyes() {
        let feet = (0.5, -60.0, 0.5);
        assert!(within_reach(feet, (0, -61, 0), 0.0));
        assert!(within_reach(feet, (5, -60, 0), 0.0));
        assert!(!within_reach(feet, (20, -60, 0), 0.0));
        assert!(!within_reach(feet, (0, 40, 0), 0.0));
        // Eight blocks straight up from the eyes is just reachable.
        assert!(within_reach((0.5, 0.0, 0.5), (0, 8, 0), 0.0));
        assert!(!within_reach((0.5, 0.0, 0.5), (0, 12, 0), 0.0));
    }

    #[test]
    fn a_bucket_from_a_stack_fills_one_and_keeps_the_rest() {
        let shared = crate::script::tests::flat(None);
        let slot = shared.players.reserve(uuid::Uuid::from_u128(5), "Filler", 99).unwrap();
        let item = |n: &str| crate::drops::item_named(n).unwrap();
        slot.record_stack(36, &crate::menu::Stack::new(item("bucket"), 3).to_raw());
        fill_held(&shared, &slot, crate::menu::Stack::new(item("water_bucket"), 1).to_raw());
        assert_eq!((slot.held_stack().item, slot.held_stack().count), (item("bucket"), 2));
        assert!(slot.inventory().unwrap().iter().any(|s| crate::container::item_of(s) == Some(item("water_bucket"))));
        slot.record_stack(36, &crate::menu::Stack::new(item("bucket"), 1).to_raw());
        fill_held(&shared, &slot, crate::menu::Stack::new(item("lava_bucket"), 1).to_raw());
        assert_eq!(slot.held_stack().item, item("lava_bucket"));
        std::mem::forget(slot);
    }
}
