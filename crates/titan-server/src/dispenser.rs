//! What dispensers do with what is in them (the game's `dispense_behavior`), and what else
//! lets fly by the same rules.

use serde_json::Value;

use crate::menu::Stack;
use crate::script::bare;
use crate::state::Shared;
use crate::things::V3;

/// Something that flies: how fast and how far off its line it goes, and the sound of it with
/// its volume and pitch.
pub struct Flight {
    pub power: f64,
    pub off: f64,
    pub sound: Option<(&'static str, f32, (f64, f64))>,
}

/// How an item flies, if it is one that does.
pub fn flight(name: &str) -> Option<Flight> {
    let (power, off, sound) = match name {
        "arrow" | "spectral_arrow" | "tipped_arrow" | "snowball" | "ice_ball" | "egg" | "blue_egg" | "brown_egg" => (1.1, 6.0, None),
        "splash_potion" | "lingering_potion" | "experience_bottle" => (1.375, 3.0, None),
        "fire_charge" => (1.0, 6.666_666_5, Some(("entity.blaze.shoot", 2.0, (0.8, 1.2)))),
        "wind_charge" => (1.0, 6.666_666_5, Some(("entity.wind_charge.throw", 0.5, (1.0 / 3.0, 0.5)))),
        "firework_rocket" => (0.5, 1.0, Some(("entity.firework_rocket.shoot", 1.0, (1.2, 1.2)))),
        _ => return None,
    };
    Some(Flight { power, off, sound })
}

/// Lets one of `stack` fly from `from` the way `dir` goes. False if it is nothing that flies.
pub fn launch(shared: &Shared, stack: &[u8], from: V3, dir: V3) -> bool {
    let one = Stack { count: 1, ..Stack::from_raw(stack) };
    let Some(name) = crate::drops::item_name(one.item) else { return false };
    let Some(how) = flight(name) else { return false };
    send_off(shared, one, name, from, crate::arrows::scattered(shared, dir, how.power, how.off))
}

/// Lets one fly from `from` as fast as `vel`. False if it is nothing that flies.
fn send_off(shared: &Shared, one: Stack, name: &str, from: V3, vel: V3) -> bool {
    match name {
        "arrow" | "spectral_arrow" | "tipped_arrow" | "trident" => crate::arrows::send(shared, crate::arrows::Launch { pickup: crate::arrows::Pickup::Anyone, ..crate::arrows::Launch::of(one, from, vel) }),
        "splash_potion" | "lingering_potion" => shared.splashes.hurl(shared, (0, None), from, vel, one.to_raw()),
        "fire_charge" => shared.shots.shoot(shared, crate::shots::Kind::Small, from, vel, one.to_raw()),
        "wind_charge" => shared.shots.throw(shared, (uuid::Uuid::nil(), 0), from, vel),
        "firework_rocket" => shared.rockets.shoot(shared, from, vel, None, &one),
        _ => {
            let Some(kind) = crate::throwables::Kind::of_item(name) else { return false };
            shared.throws.hurl(shared, kind, 0, from, vel, one.to_raw());
        }
    }
    true
}

/// What came of trying one thing with an item.
enum Out {
    /// It does not apply: the next thing is tried.
    No,
    /// It applies and could not be done.
    Stuck,
    /// Done, with this left in the slot.
    Done(Stack),
    /// Done, with a sound of its own (or none).
    Quiet(Stack),
    /// Put in a container without a sound or a puff of smoke, or found it full.
    Into(Option<Stack>),
}

use Out::{Done, Into, No, Quiet, Stuck};

type Pos = (i32, i32, i32);

/// A dispenser or dropper going off.
struct Going<'a> {
    shared: &'a Shared,
    at: Pos,
    face: Pos,
    front: Pos,
}

fn less(stack: &Stack) -> Stack {
    if stack.count > 1 { Stack { count: stack.count - 1, ..stack.clone() } } else { Stack::EMPTY }
}

fn named(name: &str) -> Stack {
    crate::drops::item_named(name).map_or(Stack::EMPTY, |i| Stack::new(i, 1))
}

/// A tool a little more worn (gone, if that was the end of it).
fn worn(stack: &Stack, by: u32) -> Stack {
    let Some(most) = crate::iteminfo::uses(stack) else { return stack.clone() };
    let unbreaking = crate::enchant::level(stack, "unbreaking") as u32;
    let by = (0..by).filter(|_| crate::enchant::chance(unbreaking + 1) == 0).count() as u32;
    let now = crate::enchant::damage(stack) + by;
    if now >= most { Stack::EMPTY } else { crate::enchant::with_damage(stack, now) }
}

impl Going<'_> {
    fn centre(&self) -> V3 {
        let one = |a: i32, d: i32| f64::from(a) + 0.5 + f64::from(d) * 0.7;
        (one(self.at.0, self.face.0), one(self.at.1, self.face.1), one(self.at.2, self.face.2))
    }

    fn sound(&self, name: &str, pitch: f32) {
        crate::redstone::sound(self.shared, name, self.at, 1.0, pitch);
    }

    fn there(&self) -> u16 {
        let p = self.front;
        self.shared.world.block_at(p.0, p.1, p.2).unwrap_or(0)
    }

    /// Thrown out as an item (`DropItemDispenseBehavior`).
    fn throw(&self, one: &Stack) {
        let (shared, face, mut from) = (self.shared, self.face, self.centre());
        from.1 -= if face.1 == 0 { 0.156_25 } else { 0.125 };
        let roll = || shared.drops.roll();
        let speed = roll() * 0.1 + 0.2;
        let about = |mid: f64| mid + 0.103_365 * (roll() - roll());
        let vel = (about(f64::from(face.0) * speed), about(0.2), about(f64::from(face.2) * speed));
        shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), from, vel, one.to_raw(), 10);
    }

    fn drop(&self, stack: &Stack) -> Out {
        self.throw(&Stack { count: 1, ..stack.clone() });
        Done(less(stack))
    }

    /// One used up and something left of it (an empty bucket), which stays in the dispenser if
    /// there is room and is thrown out if not.
    fn leaving(&self, items: &mut [Vec<u8>], slot: usize, stack: &Stack, left: Stack) -> Stack {
        let rest = less(stack);
        if rest.is_empty() {
            return left;
        }
        for (_, place) in items.iter_mut().enumerate().filter(|(i, _)| *i != slot) {
            let there = Stack::from_raw(place);
            if there.is_empty() || there.item == left.item && there.data == left.data && there.count < there.max() {
                *place = Stack { count: there.count.max(0) + 1, ..left }.to_raw();
                return rest;
            }
        }
        self.throw(&left);
        self.sound("block.dispenser.dispense", 1.0);
        rest
    }

    fn poured(&self, name: &str, stack: &Stack) -> bool {
        let (shared, front, there) = (self.shared, self.front, self.there());
        let blocks = shared.world.blocks();
        if name == "powder_snow_bucket" {
            let Some(snow) = blocks.state_of("powder_snow").filter(|_| blocks.is_air(there) || blocks.liquid_of(there).is_some()) else { return false };
            crate::redstone::sound(shared, "item.bucket.empty_powder_snow", front, 1.0, 1.0);
            return shared.edit_block(front, snow).is_ok();
        }
        let fluid = if name == "lava_bucket" { crate::fluid::Fluid::Lava } else { crate::fluid::Fluid::Water };
        if name == "sulfur_cube_bucket" {
            return blocks.is_air(there) && shared.mobs.out_of_bucket(shared, front, stack);
        }
        // (Only somebody in creative puts water in a barrier.)
        if blocks.name_of(there) == "barrier" {
            return false;
        }
        let boils = fluid == crate::fluid::Fluid::Water && crate::environment::flag_at(shared, "gameplay/water_evaporates", front);
        if boils {
            crate::redstone::sound(shared, "block.fire.extinguish", front, 0.5, 2.6);
        } else if !crate::building::pour(shared, front, there, fluid) {
            return false;
        }
        if crate::mobs::touch::in_bucket(name).is_some() {
            shared.mobs.out_of_bucket(shared, front, stack);
        } else if !boils {
            crate::redstone::sound(shared, if name == "lava_bucket" { "item.bucket.empty_lava" } else { "item.bucket.empty" }, front, 1.0, 1.0);
        }
        true
    }

    /// Sets alight what is in front: fire, a campfire, candles or TNT.
    fn lit(&self) -> bool {
        let (shared, front, there) = (self.shared, self.front, self.there());
        let blocks = shared.world.blocks();
        if shared.mobs.light_cube(shared, front) || crate::fire::light(shared, front, "FLINT_AND_STEEL", None) {
            return true;
        }
        let name = blocks.name_of(there);
        let wick = name.ends_with("campfire") || name.ends_with("candle") || name.ends_with("candle_cake");
        if wick && blocks.property(there, "lit") == Some("false") && blocks.property(there, "waterlogged") != Some("true") {
            return shared.edit_block(front, blocks.changed(there, &[("lit", "true")])).is_ok();
        }
        name == "tnt" && shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) && crate::explosion::ignite(shared, "flint_and_steel", front)
    }

    /// Takes the honey from a full hive in front.
    fn honey(&self) -> bool {
        let (shared, there) = (self.shared, self.there());
        let blocks = shared.world.blocks();
        matches!(blocks.name_of(there), "bee_nest" | "beehive") && blocks.property(there, "honey_level") == Some("5") && {
            let done = shared.edit_block(self.front, blocks.changed(there, &[("honey_level", "0")])).is_ok();
            shared.mobs.hive_milked(shared, self.front, there);
            done
        }
    }

    /// Dresses whoever stands in front: a player, an armor stand or a creature.
    fn dress(&self, name: &str, stack: &Stack) -> bool {
        let (shared, f) = (self.shared, self.front);
        let one = Stack { count: 1, ..stack.clone() };
        if shared.mobs.dispensed(shared, f, &one) {
            return true;
        }
        let Some(key) = (if name == "shield" { Some(45) } else { crate::menu::Menu::armor_slot(stack.item).map(|s| s as u8) }) else { return false };
        let inside = |p: V3| p.0 + 0.3 > f64::from(f.0) && p.0 - 0.3 < f64::from(f.0) + 1.0 && p.2 + 0.3 > f64::from(f.2) && p.2 - 0.3 < f64::from(f.2) + 1.0 && p.1 + 1.8 > f64::from(f.1) && p.1 < f64::from(f.1) + 1.0;
        let someone = shared.players.targets_all().into_iter().find(|(who, at)| inside(*at) && shared.players.game_mode_of(*who) != Some(3) && shared.players.slot_of(*who, key).is_none_or(|s| crate::container::item_of(&s).is_none()));
        if let Some((who, _)) = someone {
            shared.players.set_slot(who, key, one.to_raw());
            return true;
        }
        shared.props.dress(shared, f, key, &one.to_raw())
    }

    /// Puts a head on a body of blocks that only wants one, which then comes to life.
    fn finish(&self, head: &str) -> bool {
        let blocks = self.shared.world.blocks();
        blocks.is_air(self.there()) && crate::golems::finish(self.shared, self.front, head)
    }

    /// Blocks are put down, shulker boxes with what is in them.
    fn place(&self, name: &str, stack: &Stack) -> bool {
        let (shared, front, there) = (self.shared, self.front, self.there());
        let blocks = shared.world.blocks();
        if !(blocks.is_air(there) || blocks.liquid_of(there).is_some()) || shared.players.occupies(front) {
            return false;
        }
        let contents = name.ends_with("shulker_box").then(|| crate::station::unpack_box(&stack.to_raw(), 27));
        if contents.as_ref().is_some_and(Option::is_none) {
            return false;
        }
        let below = shared.world.block_at(front.0, front.1 - 1, front.2).unwrap_or(0);
        let toward = if blocks.is_air(below) { crate::redstone::side_name(self.face) } else { "up" };
        let Some(plain) = blocks.state_of(name) else { return false };
        let state = blocks.changed(plain, &[("facing", toward)]);
        if !crate::support::may_stand(shared, front, state) || shared.edit_block(front, state).is_err() {
            return false;
        }
        if let Some(contents) = contents.flatten() {
            shared.world.entities().create_box(front, 27);
            shared.world.entities().set_chest(front, contents);
        }
        crate::connect::refresh(shared, front);
        crate::building::settle_in(shared, front, name, stack);
        true
    }

    /// One used up and something left of it, if that is what came of it.
    fn swapped(&self, items: &mut [Vec<u8>], slot: usize, stack: &Stack, left: Option<Stack>) -> Out {
        left.map_or(No, |left| Done(self.leaving(items, slot, stack, left)))
    }

    /// One thing a dispenser may do with what is in it.
    fn try_out(&self, how: &Value, items: &mut [Vec<u8>], slot: usize, stack: &Stack) -> Out {
        let (shared, front) = (self.shared, self.front);
        let name = crate::drops::item_name(stack.item).unwrap_or("");
        let blocks = shared.world.blocks();
        let raw = stack.to_raw();
        let used = |done: bool| if done { Done(less(stack)) } else { No };
        match how["type"].as_str().map(bare).unwrap_or("") {
            "drop_item" => self.drop(stack),
            "insert_into_container" => self.drop_in(stack),
            "shoot_projectile" => {
                let (scale, off) = (how["scale"].as_f64().unwrap_or(0.7), [0, 1, 2].map(|i| how["offset"][i].as_f64().unwrap_or(0.0)));
                let one = |a: i32, d: i32, off: f64| f64::from(a) + 0.5 + f64::from(d) * scale + off;
                let from = (one(self.at.0, self.face.0, off[0]), one(self.at.1, self.face.1, off[1]), one(self.at.2, self.face.2, off[2]));
                let dir = (f64::from(self.face.0), f64::from(self.face.1), f64::from(self.face.2));
                let vel = crate::arrows::scattered(shared, dir, how["power"].as_f64().unwrap_or(1.1), how["uncertainty"].as_f64().unwrap_or(6.0));
                if !send_off(shared, Stack { count: 1, ..stack.clone() }, name, from, vel) {
                    return No;
                }
                let (sound, roll) = (&how["sound"], || shared.drops.roll());
                let what = sound["sound"].as_str().or_else(|| sound["sound"]["sound_id"].as_str()).map_or("block.dispenser.launch", bare);
                let (volume, pitch) = (crate::environment::sampled_float(&sound["volume"], 1.0, &roll), crate::environment::sampled_float(&sound["pitch"], 1.2, &roll));
                crate::redstone::sound(shared, what, self.at, volume as f32, pitch as f32);
                Quiet(less(stack))
            }
            "place_armor_stand" => {
                let yaw = match self.face {
                    (1, _, _) => -90.0,
                    (-1, _, _) => 90.0,
                    (_, _, -1) => 180.0,
                    _ => 0.0,
                };
                used(shared.props.dispense(shared, &raw, front, yaw))
            }
            "equip_sulfur_cube" => used(shared.mobs.fed_cube(shared, front, stack)),
            "spawn_tnt" => {
                if !shared.rules.on(crate::gamerules::rule::TNT_EXPLODES) {
                    return No;
                }
                crate::explosion::prime(shared, front, 80);
                Done(less(stack))
            }
            "grow_plant" => used(crate::farming::bone_meal_at(shared, front)),
            "ignite" => {
                if !self.lit() {
                    return No;
                }
                crate::redstone::sound(shared, "item.flintandsteel.use", front, 1.0, 0.8 + 0.4 * shared.drops.roll() as f32);
                Quiet(worn(stack, 1))
            }
            "shear" => {
                if self.honey() {
                    crate::redstone::sound(shared, "block.beehive.shear", front, 1.0, 1.0);
                    let at = (f64::from(front.0) + 0.5, f64::from(front.1) + 0.5, f64::from(front.2) + 0.5);
                    if let Some(comb) = crate::drops::item_named("honeycomb") {
                        shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(comb, 3));
                    }
                } else if !shared.mobs.cut_leads(shared, front) && !shared.mobs.dispensed(shared, front, &as_if(stack, "shears")) {
                    return No;
                }
                Done(worn(stack, 1))
            }
            "brush_armadillo" => if shared.mobs.dispensed(shared, front, &as_if(stack, "brush")) { Done(worn(stack, 16)) } else { No },
            "spawn_golem_from_carved_pumpkin" => used(self.finish("carved_pumpkin")),
            "spawn_wither_from_wither_skeleton_skull" => used(self.finish("wither_skeleton_skull")),
            "equip" => used(wearable(name) && self.dress(name, stack)),
            "equip_chest" => if shared.mobs.dispensed(shared, front, &as_if(stack, "chest")) { Quiet(less(stack)) } else { No },
            "fill_bucket" => {
                let Some((left, full)) = crate::building::scoop(blocks, self.there(), false) else { return No };
                if shared.edit_block(front, left).is_err() {
                    return No;
                }
                crate::redstone::sound(shared, crate::building::fill_sound(full), front, 1.0, 1.0);
                self.swapped(items, slot, stack, Some(named(full)))
            }
            "empty_bucket" => {
                let full = name.ends_with("_bucket") && name != "milk_bucket";
                self.swapped(items, slot, stack, (full && self.poured(name, stack)).then(|| named("bucket")))
            }
            "fill_bottle" => {
                let filled = if self.honey() {
                    Some(named("honey_bottle"))
                } else {
                    let wet = matches!(blocks.fluid_of(self.there()), Some((crate::fluid::Fluid::Water, _)));
                    wet.then(|| crate::effects::potion_stack("potion", "water", 1)).flatten().map(|raw| Stack::from_raw(&raw))
                };
                let Some(filled) = filled else { return No };
                crate::redstone::sound(shared, "item.bottle.fill", self.at, 1.0, 1.0);
                Quiet(self.leaving(items, slot, stack, filled))
            }
            "convert_to_mud" => {
                let turns = crate::effects::is_water(stack) && crate::script::packs::in_tag("block", "convertible_to_mud", blocks.name_of(self.there()));
                if !turns || !blocks.state_of("mud").is_some_and(|m| shared.edit_block(front, m).is_ok()) {
                    return No;
                }
                let top = (f64::from(self.at.0) + 0.5, f64::from(self.at.1) + 1.0, f64::from(self.at.2) + 0.5);
                crate::particles::show(shared, "splash", top, (0.25, 0.0, 0.25), 1.0, 5);
                crate::redstone::sound(shared, "item.bottle.empty", self.at, 1.0, 1.0);
                self.swapped(items, slot, stack, Some(named("glass_bottle")))
            }
            "charge_respawn_anchor" => {
                if blocks.name_of(self.there()) != "respawn_anchor" {
                    return No;
                }
                let charges = blocks.property(self.there(), "charges").and_then(|c| c.parse::<u8>().ok()).unwrap_or(4);
                if charges >= 4 {
                    return Stuck;
                }
                let _ = shared.edit_block(front, blocks.changed(self.there(), &[("charges", &(charges + 1).to_string())]));
                crate::redstone::sound(shared, "block.respawn_anchor.charge", front, 1.0, 1.0);
                Done(less(stack))
            }
            "transform_block" => {
                // (By name, or written out there.)
                let ways = &how["transformer"];
                let ways = ways.as_str().map_or(ways, |n| crate::transform::entry("block_transformer", n));
                let back = crate::redstone::face_index((-self.face.0, -self.face.1, -self.face.2));
                match crate::transform::turn(shared, ways, front, back, None, stack) {
                    Some(cost) if stack.max() > 1 => Done(if cost.consumed { less(stack) } else { stack.clone() }),
                    Some(cost) => Done(worn(stack, cost.worn)),
                    None => No,
                }
            }
            "place_block" => used(self.place(name, stack)),
            "spawn_mob" => used(name.ends_with("_spawn_egg") && shared.mobs.use_egg(shared, name, front, front)),
            "place_boat" | "place_minecart" => used(crate::vehicles::is_vehicle(name) && shared.vehicles.dispense(shared, name, &raw, self.at, self.face).is_some()),
            _ => No,
        }
    }

    /// What a dispenser or dropper does with an item: each thing its list has, until one works.
    fn dispense(&self, list: &Value, items: &mut [Vec<u8>], slot: usize, stack: &Stack) -> Out {
        list.as_array().into_iter().flatten().map(|how| self.try_out(how, items, slot, stack)).find(|out| !matches!(out, No)).unwrap_or(No)
    }

    /// Puts it in the container in front.
    fn drop_in(&self, stack: &Stack) -> Out {
        let Some(mut store) = crate::store::Store::at(self.shared, self.front) else { return No };
        if !store.put(&Stack { count: 1, ..stack.clone() }.to_raw(), Some(crate::redstone::into_side(self.face))) {
            return Into(None);
        }
        store.save();
        Into(Some(less(stack)))
    }
}

/// The same thing in the shape of another item, for what goes by the item.
fn as_if(stack: &Stack, name: &str) -> Stack {
    Stack { item: crate::drops::item_named(name).unwrap_or(stack.item), ..stack.clone() }
}

/// What the game has dispensers put on someone (its `equipment` list).
fn wearable(name: &str) -> bool {
    const ENDS: [&str; 10] = ["_helmet", "_chestplate", "_leggings", "_boots", "_head", "_skull", "_carpet", "_harness", "_horse_armor", "_nautilus_armor"];
    matches!(name, "saddle" | "shield" | "elytra" | "wolf_armor" | "carved_pumpkin") || name != "moss_carpet" && name != "pale_moss_carpet" && ENDS.iter().any(|e| name.ends_with(e))
}

/// The list of things a dispenser tries with a stack, by what its data says or what it is.
fn list_for(stack: &Stack) -> &'static Value {
    let name = match crate::transform::says(stack, "dispense_behavior") {
        Some(Some(name)) => name,
        // (Its behaviour taken away: nothing can be done with it.)
        Some(None) => return &Value::Null,
        None => {
            let item = crate::drops::item_name(stack.item).unwrap_or("");
            let usual = crate::transform::game()["items"].as_object().and_then(|all| all.iter().find(|(_, items)| items.as_array().is_some_and(|l| l.iter().any(|i| i == item))));
            usual.map_or("default", |(name, _)| name).to_owned()
        }
    };
    crate::transform::entry("dispense_behavior", &name)
}

/// A dispenser or dropper at `at`, facing `face`, goes off.
pub fn fire(shared: &Shared, at: Pos, face: Pos, dispenser: bool) {
    let from = Going { shared, at, face, front: (at.0 + face.0, at.1 + face.1, at.2 + face.2) };
    let items = shared.world.entities().chest(at).unwrap_or_default();
    let filled: Vec<usize> = (0..items.len()).filter(|&i| crate::container::item_of(&items[i]).is_some()).collect();
    if filled.is_empty() {
        return from.sound("block.dispenser.fail", 1.2);
    }
    let slot = filled[crate::enchant::chance(filled.len() as u32) as usize % filled.len()];
    let stack = Stack::from_raw(&items[slot]);
    let stack = match crate::happen::tell(crate::happen::Of::Dispense, || about![shared.dim, at.0, at.1, at.2, crate::java::looks::item(&stack.to_raw())]) {
        crate::happen::Answer::Yes => stack,
        crate::happen::Answer::No => return,
        crate::happen::Answer::Instead(other) => Stack { count: stack.count, ..Stack::from_raw(&crate::java::looks::stack_of(&other)) },
    };
    let mut items = items;
    let list = if dispenser { list_for(&stack) } else { crate::transform::entry("dispense_behavior", "dropper") };
    let out = from.dispense(list, &mut items, slot, &stack);
    let into = matches!(out, Into(_));
    match out {
        Done(left) => {
            items[slot] = left.to_raw();
            shared.world.entities().set_chest(at, items);
            from.sound("block.dispenser.dispense", 1.0);
        }
        Quiet(left) | Into(Some(left)) => {
            items[slot] = left.to_raw();
            shared.world.entities().set_chest(at, items);
        }
        Into(None) => {}
        No | Stuck => from.sound("block.dispenser.fail", 1.2),
    }
    // The puff of smoke, but for a dropper filling a container.
    if !into {
        shared.players.broadcast_near(crate::players::frame(&titan_protocol::packets::play::LevelEvent { event: 2000, pos: at, data: crate::redstone::face_index(face) }), at.0, at.2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Pos = (4, -60, 4);
    const FRONT: Pos = (5, -60, 4);

    /// A dispenser facing east with this in it, set off once. What is in it then.
    fn goes_off(shared: &Shared, stack: Stack) -> Vec<Stack> {
        let blocks = shared.world.blocks();
        shared.edit_block(AT, blocks.changed(blocks.state_of("dispenser").unwrap(), &[("facing", "east")])).unwrap();
        shared.world.entities().create_box(AT, 9);
        let mut items = vec![vec![0]; 9];
        items[0] = stack.to_raw();
        shared.world.entities().set_chest(AT, items);
        fire(shared, AT, (1, 0, 0), true);
        shared.world.entities().chest(AT).unwrap().iter().map(|s| Stack::from_raw(s)).filter(|s| !s.is_empty()).collect()
    }

    fn name(s: &Stack) -> &'static str {
        crate::drops::item_name(s.item).unwrap()
    }

    fn put(shared: &Shared, at: Pos, state: &str) {
        shared.edit_block(at, shared.world.blocks().parse_state(state).unwrap()).unwrap();
    }

    fn front(shared: &Shared, key: &str) -> (&'static str, Option<&'static str>) {
        let state = shared.world.block_at(FRONT.0, FRONT.1, FRONT.2).unwrap();
        (shared.world.blocks().name_of(state), shared.world.blocks().property(state, key))
    }

    #[test]
    fn a_dispenser_uses_what_it_can_on_what_is_in_front() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let few = |n: &str, count| Stack { count, ..named(n) };
        put(&shared, FRONT, "beehive[honey_level=5]");
        let left = goes_off(&shared, few("glass_bottle", 3));
        assert_eq!(left.iter().map(|s| (name(s), s.count)).collect::<Vec<_>>(), [("glass_bottle", 2), ("honey_bottle", 1)]);
        assert_eq!(front(&shared, "honey_level"), ("beehive", Some("0")));
        put(&shared, FRONT, "beehive[honey_level=5]");
        let left = goes_off(&shared, few("shears", 1));
        assert_eq!((crate::enchant::damage(&left[0]), front(&shared, "honey_level").1), (1, Some("0")));
        // With nothing to shear they stay as they are.
        assert_eq!(crate::enchant::damage(&goes_off(&shared, few("shears", 1))[0]), 0);
        put(&shared, FRONT, "copper_block");
        assert!(goes_off(&shared, few("honeycomb", 1)).is_empty());
        assert_eq!(front(&shared, "").0, "waxed_copper_block");
        put(&shared, FRONT, "dirt");
        let water = Stack::from_raw(&crate::effects::potion_stack("potion", "water", 1).unwrap());
        assert_eq!(goes_off(&shared, water).iter().map(name).collect::<Vec<_>>(), ["glass_bottle"]);
        assert_eq!(front(&shared, "").0, "mud");
        put(&shared, FRONT, "candle[lit=false]");
        assert_eq!(goes_off(&shared, few("flint_and_steel", 1)).len(), 1);
        assert_eq!(front(&shared, "lit"), ("candle", Some("true")));
        put(&shared, FRONT, "powder_snow");
        assert_eq!(goes_off(&shared, few("bucket", 1)).iter().map(name).collect::<Vec<_>>(), ["powder_snow_bucket"]);
        assert_eq!(goes_off(&shared, few("powder_snow_bucket", 1)).iter().map(name).collect::<Vec<_>>(), ["bucket"]);
        assert_eq!(front(&shared, "").0, "powder_snow");
        put(&shared, FRONT, "respawn_anchor[charges=4]");
        assert_eq!(goes_off(&shared, few("glowstone", 2))[0].count, 2);
        put(&shared, FRONT, "air");
        assert!(goes_off(&shared, few("shulker_box", 1)).is_empty());
        assert_eq!(front(&shared, "facing"), ("shulker_box", Some("up")));
        // A bucket with a fish in it leaves the water and the fish.
        put(&shared, FRONT, "air");
        assert_eq!(goes_off(&shared, few("cod_bucket", 1)).iter().map(name).collect::<Vec<_>>(), ["bucket"]);
        assert_eq!(front(&shared, "").0, "water");
        assert!(shared.mobs.seen().iter().any(|m| m.kind == "cod"));
    }

    #[test]
    fn a_dispenser_finishes_a_golem_and_dresses_who_is_there() {
        let shared = crate::mobs::tests::flat_with_a_player();
        // Nothing to finish and nobody to put it on: it stays in.
        assert_eq!(goes_off(&shared, named("carved_pumpkin")).len(), 1);
        assert_eq!(front(&shared, "").0, "air");
        for (z, y) in [(3, -61), (4, -61), (5, -61), (4, -62)] {
            put(&shared, (5, y, z), "iron_block");
        }
        for z in [3, 5] {
            put(&shared, (5, -62, z), "air");
        }
        assert!(goes_off(&shared, named("carved_pumpkin")).is_empty());
        assert!(shared.mobs.seen().iter().any(|m| m.kind == "iron_golem"));
        shared.players.place(uuid::Uuid::from_u128(1), (5.5, -60.0, 4.5), None);
        assert!(goes_off(&shared, named("iron_helmet")).is_empty());
        let head = shared.players.slot_of(uuid::Uuid::from_u128(1), 5).unwrap();
        assert_eq!(name(&Stack::from_raw(&head)), "iron_helmet");
    }
    #[test]
    fn a_pack_may_have_dispensers_do_otherwise() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let from = Going { shared: &shared, at: AT, face: (1, 0, 0), front: FRONT };
        let mut items = vec![vec![0]; 9];
        // Stone that strips logs (and is used up at it), and is put down where there is no log.
        let list = serde_json::json!([{ "type": "minecraft:transform_block", "transformer": "minecraft:axe" }, { "type": "place_block" }]);
        put(&shared, FRONT, "oak_log");
        let stone = named("stone");
        assert!(matches!(from.dispense(&list, &mut items, 0, &stone), Done(left) if left.is_empty()));
        assert_eq!(front(&shared, "").0, "stripped_oak_log");
        assert!(matches!(from.dispense(&list, &mut items, 0, &stone), No));
        put(&shared, FRONT, "air");
        assert!(matches!(from.dispense(&list, &mut items, 0, &stone), Done(left) if left.is_empty()));
        assert_eq!(front(&shared, "").0, "stone");
        // What an item's data says goes before what it is.
        let odd = Stack { data: crate::components::from_nbt(Some(&crate::nbt::compound([("minecraft:dispense_behavior", crate::nbt::Tag::String("minecraft:tnt".to_owned()))]))), ..named("stick") };
        assert_eq!(list_for(&odd)[1]["type"], "spawn_tnt");
        assert_eq!((list_for(&named("stick"))[0]["type"].as_str(), list_for(&named("arrow"))[0]["power"].as_f64()), (Some("equip_sulfur_cube"), Some(1.1)));
    }
}
