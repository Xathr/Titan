//! What an item does by its data rather than by its kind: eating and drinking, what is left
//! over, how long it rests, what it is worn as, what it saves from. A stack may say so itself
//! (`/give @s stick[consumable={}]`); where it does not, it goes by what all of its kind have.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::effects::Effect;
use crate::menu::Stack;
use crate::nbt::Tag;
use crate::players::PlayerSlot;
use crate::script::snbt::{entries, number, parse};
use crate::state::Shared;

/// What a stack says about something (`consumable`, `tool`), by itself or by its kind.
pub fn says(stack: &Stack, what: &str) -> Option<Tag> {
    if stack.is_empty() {
        return None;
    }
    crate::iteminfo::component(stack, what)
}

/// Starting or finishing to use something, for sculk to hear, if it is a thing that makes one
/// (`ItemStack.causeUseVibration`).
pub fn used_vibration(shared: &Shared, slot: &PlayerSlot<'_>, stack: &Stack, event: &'static str) {
    if says(stack, "use_effects").is_some_and(|t| yes(&t, "interact_vibrations", true)) {
        crate::vibrations::by(shared, slot, event);
    }
}

/// Whether somebody can glide with this in the slot (by the numbers of the player's own window):
/// it is a glider, worn there, and not about to break (`LivingEntity.canGlideUsing`).
pub fn glides(stack: &Stack, key: u8) -> bool {
    crate::iteminfo::has(stack, "glider")
        && says(stack, "equippable").and_then(|how| how.get("slot")?.as_str().map(|s| s == slot_name(key))).unwrap_or(false)
        && crate::iteminfo::uses(stack).is_none_or(|max| crate::enchant::damage(stack) + 1 < max)
}

fn slot_name(key: u8) -> &'static str {
    match key {
        5 => "head",
        6 => "chest",
        7 => "legs",
        8 => "feet",
        45 => "offhand",
        _ => "mainhand",
    }
}

/// The slots of a player that hold something to glide with.
pub fn gliders(shared: &Shared, slot: &PlayerSlot<'_>) -> Vec<u8> {
    [36 + slot.selected_hotbar(), 45, 8, 7, 6, 5].into_iter().filter(|key| shared.players.slot_of(slot.uuid(), *key).is_some_and(|raw| glides(&Stack::from_raw(&raw), *key))).collect()
}

fn float(tag: &Tag, key: &str, or: f32) -> f32 {
    tag.get(key).and_then(number).map_or(or, |n| n as f32)
}

pub(crate) fn yes(tag: &Tag, key: &str, or: bool) -> bool {
    tag.get(key).and_then(number).map_or(or, |n| n != 0.0)
}

/// Whether a set as components write it (`#tag`, one name or several) has `name` in it.
pub fn among(set: &Tag, registry: &str, name: &str) -> bool {
    let bare = |s: &str| s.trim_start_matches("minecraft:").to_owned();
    let one = |t: &Tag| t.as_str().is_some_and(|s| bare(s) == name);
    match set {
        Tag::String(s) => match s.strip_prefix('#') {
            Some(tag) => crate::script::packs::in_tag(registry, &bare(tag), name),
            None => one(set),
        },
        list => entries(list).iter().any(one),
    }
}

/// The name of a sound as components write it.
pub(crate) fn sound_of(tag: Option<&Tag>) -> Option<String> {
    let tag = tag?;
    let name = tag.as_str().or_else(|| tag.get("sound_id")?.as_str())?;
    Some(name.trim_start_matches("minecraft:").to_owned())
}

/// Something being eaten or drunk.
pub struct Eating {
    since: Instant,
    /// The hotbar slot, or [`crate::players::OFF_HAND`].
    pub hand: u8,
    pub stack: Stack,
    long: Duration,
    sound: Option<String>,
    drunk: bool,
}

impl Eating {
    /// A player starts on what they hold, if that can be eaten or drunk (and they are hungry,
    /// or `whole`: in creative nobody needs to be).
    pub fn start(stack: Stack, hand: u8, vitals: &crate::vitals::Vitals, whole: bool) -> Option<Self> {
        let how = says(&stack, "consumable")?;
        if crate::iteminfo::food(&stack).is_some_and(|f| !vitals.can_eat(f.always || whole)) {
            return None;
        }
        let ticks = (float(&how, "consume_seconds", 1.6).clamp(0.0, 1e6) * 20.0) as u64;
        Some(Self { since: Instant::now(), hand, long: Duration::from_millis(ticks * 50), sound: sound_of(how.get("sound")), drunk: how.get("animation").and_then(Tag::as_str) == Some("drink"), stack })
    }

    pub fn done(&self, now: Instant) -> bool {
        now.duration_since(self.since) >= self.long
    }

    /// Munching, for the others to hear (the player's own game makes it for them).
    pub fn munch(&self, shared: &Shared, slot: &PlayerSlot<'_>, now: Instant) {
        if now.duration_since(self.since).as_secs_f32() > self.long.as_secs_f32() * 0.218_75 {
            self.sound(shared, slot);
        }
    }

    fn sound(&self, shared: &Shared, slot: &PlayerSlot<'_>) {
        if let Some(sound) = &self.sound {
            let r = shared.drops.roll() as f32;
            let (volume, pitch) = if self.drunk { (0.5, 0.9 + r * 0.1) } else { (if r < 0.5 { 0.5 } else { 1.0 }, 1.0 + (shared.drops.roll() as f32 - r) * 0.2) };
            crate::hands::others_hear(shared, slot, sound, volume, pitch);
        }
    }

    /// It is eaten: the food is in the player, what it does is done, and what is left over is in
    /// their hand. Returns the effects it gives.
    pub fn finish(&self, shared: &Shared, slot: &PlayerSlot<'_>, vitals: &mut crate::vitals::Vitals) -> Vec<Effect> {
        let who = slot.uuid();
        self.sound(shared, slot);
        shared.statistics.item(who, crate::statistics::kind::USED, Some(self.stack.item), 1);
        let name = crate::drops::item_name(self.stack.item).unwrap_or("");
        crate::vibrations::by(shared, slot, if self.drunk { "drink" } else { "eat" });
        used_vibration(shared, slot, &self.stack, "item_interact_finish");
        crate::advancements::award(shared, who, "consume_item", &crate::advancements::Event { item: Some(name), ..Default::default() });
        if let Some(food) = crate::iteminfo::food(&self.stack) {
            vitals.eat(food.nutrition, food.saturation);
            crate::sounds::play(shared, "entity.player.burp", titan_protocol::packets::play::sound_source::PLAYERS, slot.position(), 0.5, 0.9 + shared.drops.roll() as f32 * 0.1);
        }
        let mut given = crate::effects::effects_of_stack(&self.stack.to_raw());
        if let Some(scale) = says(&self.stack, "potion_duration_scale").as_ref().and_then(number) {
            given.iter_mut().filter(|e| e.ticks > 1).for_each(|e| e.ticks = ((f64::from(e.ticks) * scale) as i32).max(1));
        }
        for e in says(&self.stack, "suspicious_stew_effects").iter().flat_map(entries) {
            given.extend(e.get("id").and_then(Tag::as_str).and_then(crate::effects::effect_id).map(|id| Effect { id, amplifier: 0, ticks: e.get("duration").and_then(number).unwrap_or(160.0) as i32, how: 0 }));
        }
        let omen = says(&self.stack, "ominous_bottle_amplifier").as_ref().and_then(number).or((name == "ominous_bottle").then_some(0.0));
        given.extend(omen.zip(crate::effects::effect_id("bad_omen")).map(|(amplifier, id)| Effect { id, amplifier: amplifier as u8, ticks: 120_000, how: 0 }));
        if let Some(how) = says(&self.stack, "consumable") {
            given.extend(does(shared, slot, how.get("on_consume_effects")));
        }
        if slot.spends() {
            let key = 36 + self.hand;
            shared.players.set_slot(who, key, Stack { count: self.stack.count - 1, ..self.stack.clone() }.to_raw());
            leave_behind(shared, slot, key, &self.stack);
        }
        given
    }
}

/// What is left of something once it is used: a bowl, a bottle, in the hand if that is empty.
pub fn leave_behind(shared: &Shared, slot: &PlayerSlot<'_>, key: u8, used: &Stack) {
    let Some(left) = says(used, "use_remainder").and_then(|t| crate::playerdata::item_from_tag(&whole(t))) else { return };
    if shared.players.slot_of(slot.uuid(), key).is_none() {
        shared.players.set_slot(slot.uuid(), key, left);
    } else if !shared.players.give(slot.uuid(), &left) {
        shared.drops.throw(shared, slot, left);
    }
}

/// An item's NBT with its count, which one alone may leave out.
pub fn whole(mut item: Tag) -> Tag {
    if let Tag::Compound(fields) = &mut item {
        if !fields.iter().any(|(k, _)| k == "count") {
            fields.push(("count".to_owned(), Tag::Int(1)));
        }
    }
    item
}

/// Does what eating something (or being saved by it) does besides; returns the effects that gives.
pub fn does(shared: &Shared, slot: &PlayerSlot<'_>, what: Option<&Tag>) -> Vec<Effect> {
    let mut given = Vec::new();
    for one in what.map(entries).unwrap_or_default() {
        match one.get("type").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:") {
            "apply_effects" if shared.drops.roll() < f64::from(float(&one, "probability", 1.0)) => {
                given.extend(one.get("effects").map(entries).unwrap_or_default().iter().filter_map(Effect::from_nbt));
            }
            "remove_effects" => {
                let Some(set) = one.get("effects") else { continue };
                given.extend((0..crate::effects::EFFECTS.len()).filter(|i| among(set, "mob_effect", crate::effects::EFFECTS[*i])).map(|i| Effect { id: i as u8, amplifier: 0, ticks: 0, how: 0 }));
            }
            "clear_all_effects" => given.push(Effect { id: 255, amplifier: 0, ticks: 0, how: 0 }),
            "teleport_randomly" => {
                whisk_away(shared, slot, f64::from(float(&one, "diameter", 16.0)));
            }
            "play_sound" => {
                if let Some(sound) = sound_of(one.get("sound")) {
                    crate::sounds::play(shared, &sound, titan_protocol::packets::play::sound_source::PLAYERS, slot.position(), 1.0, 1.0);
                }
            }
            _ => {}
        }
    }
    given
}

/// Puts a player somewhere near where they can stand, as chorus fruit does.
fn whisk_away(shared: &Shared, slot: &PlayerSlot<'_>, across: f64) -> bool {
    let from = slot.position();
    let Some(to) = landing(shared, from, across) else { return false };
    crate::vibrations::by(shared, slot, "teleport");
    shared.vehicles.dismount(shared, slot.uuid());
    shared.mobs.dismount(shared, slot.uuid());
    shared.players.teleport(slot.name(), to);
    whisked(shared, "item.chorus_fruit.teleport", titan_protocol::packets::play::sound_source::PLAYERS, from, to);
    true
}

/// The sound and sparkle of something whisked from one place to another.
pub fn whisked(shared: &Shared, sound: &str, source: i32, from: (f64, f64, f64), to: (f64, f64, f64)) {
    crate::sounds::play(shared, sound, source, to, 1.0, 1.0);
    for at in [from, to] {
        crate::particles::show(shared, "portal", (at.0, at.1 + 1.0, at.2), (0.3, 0.9, 0.3), 0.5, 32);
    }
}

/// Somewhere within `across` round a place where one can stand. Sixteen tries.
pub fn landing(shared: &Shared, from: (f64, f64, f64), across: f64) -> Option<(f64, f64, f64)> {
    let (low, high) = shared.limits();
    let blocks = shared.world.blocks();
    let named = |x: i32, y: i32, z: i32| shared.world.block_at_resident(x, y, z).map(|s| blocks.name_of(s));
    for _ in 0..16 {
        let near = || (shared.drops.roll() - 0.5) * across;
        let (x, mut y, z) = (from.0 + near(), (from.1 + near()).clamp(f64::from(low), f64::from(high)), from.2 + near());
        let (cx, cz) = (x.floor() as i32, z.floor() as i32);
        // Down to the first thing that can be stood on.
        let under = loop {
            let below = y.floor() as i32 - 1;
            match named(cx, below, cz) {
                Some(name) if crate::script::packs::in_tag("block", "entities_can_teleport_to", name) => break Some(name),
                Some(_) if below > low => y -= 1.0,
                _ => break None,
            }
        };
        let Some(under) = under else { continue };
        let foot = y.floor() as i32;
        let clear = |y: i32| crate::mobs::passable(shared, cx, y, cz) && shared.world.block_at_resident(cx, y, cz).is_some_and(|s| blocks.fluid_of(s).is_none());
        if crate::script::packs::in_tag("block", "consumable_does_not_teleport_to", under) || !clear(foot) || !clear(foot + 1) || shared.border.harm_at((x, z), shared.world_ticks()) > 0.0 {
            continue;
        }
        return Some((x, y, z));
    }
    None
}

/// What eating something does to a creature, or a totem that saves it: the effects it is left
/// with, and where it is whisked off to, if anywhere.
pub fn does_to_one(shared: &Shared, pos: (f64, f64, f64), what: Option<&Tag>, under: &mut Vec<Effect>, kind: &str) -> Option<(f64, f64, f64)> {
    let mut whisked = None;
    for one in what.map(entries).unwrap_or_default() {
        match one.get("type").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:") {
            "apply_effects" if shared.drops.roll() < f64::from(float(&one, "probability", 1.0)) => {
                for e in one.get("effects").map(entries).unwrap_or_default().iter().filter_map(Effect::from_nbt).filter(|e| crate::effects::takes(kind, e.id)) {
                    under.retain(|u| u.id != e.id);
                    under.push(e);
                }
            }
            "remove_effects" => {
                if let Some(set) = one.get("effects") {
                    under.retain(|u| !crate::effects::EFFECTS.get(usize::from(u.id)).is_some_and(|n| among(set, "mob_effect", n)));
                }
            }
            "clear_all_effects" => under.clear(),
            "teleport_randomly" => whisked = landing(shared, pos, f64::from(float(&one, "diameter", 16.0))),
            _ => {}
        }
    }
    whisked
}

/// What saves a player from death, if they hold it (a totem of undying): it is used up, and
/// they get what it gives.
pub fn saved(shared: &Shared, slot: &PlayerSlot<'_>, cause: &str) -> Option<Vec<Effect>> {
    if crate::powers::harm_is(shared, cause, "bypasses_invulnerability") {
        return None;
    }
    let who = slot.uuid();
    let hands = [36 + shared.players.selected_of(who), 45];
    let (key, stack, how) = hands.into_iter().find_map(|key| {
        let stack = Stack::from_raw(&shared.players.slot_of(who, key)?);
        let how = says(&stack, "death_protection")?;
        Some((key, stack, how))
    })?;
    if crate::happen::tell(crate::happen::Of::Totem, || about![who, key, crate::java::looks::item(&stack.to_raw())]).no() {
        return None;
    }
    shared.statistics.item(who, crate::statistics::kind::USED, Some(stack.item), 1);
    crate::advancements::award(shared, who, "used_totem", &crate::advancements::Event { item: crate::drops::item_name(stack.item), ..Default::default() });
    // Everyone sees it burst from their hands, so that is told before it is gone.
    shared.players.broadcast(crate::players::frame(&titan_protocol::packets::play::EntityEvent { entity_id: slot.entity_id(), event: 35 }));
    shared.players.set_slot(who, key, Stack { count: stack.count - 1, ..stack }.to_raw());
    Some(does(shared, slot, how.get("death_effects")))
}

/// What of a player's is resting, by the group it rests in, and until when.
#[derive(Default)]
pub struct Resting(HashMap<String, Instant>);

fn group_of(stack: &Stack) -> String {
    says(stack, "use_cooldown").and_then(|t| t.get("cooldown_group")?.as_str().map(str::to_owned)).unwrap_or_else(|| format!("minecraft:{}", crate::drops::item_name(stack.item).unwrap_or("air")))
}

impl Resting {
    pub fn on(&self, stack: &Stack) -> bool {
        !self.0.is_empty() && !stack.is_empty() && self.0.get(&group_of(stack)).is_some_and(|until| Instant::now() < *until)
    }

    /// Lets a kind of item rest for so many ticks; what to tell the player's game.
    pub fn rest(&mut self, stack: &Stack, ticks: i32) -> titan_protocol::packets::play::Cooldown {
        let (group, now) = (group_of(stack), Instant::now());
        self.0.retain(|_, until| *until > now);
        self.0.insert(group.clone(), now + Duration::from_millis(ticks.max(0) as u64 * 50));
        titan_protocol::packets::play::Cooldown { group, ticks }
    }

    /// Lets something just used rest as long as it says it does.
    pub fn used(&mut self, stack: &Stack) -> Option<titan_protocol::packets::play::Cooldown> {
        let ticks = (float(&says(stack, "use_cooldown")?, "seconds", 0.0).clamp(0.0, 1e6) * 20.0) as i32;
        (ticks > 0).then(|| self.rest(stack, ticks))
    }
}

/// Where a stack is worn, by the numbers of the player's own window, and how.
pub fn worn_at(stack: &Stack) -> Option<(u8, Tag)> {
    let how = says(stack, "equippable")?;
    let key = match how.get("slot")?.as_str()? {
        "head" => 5,
        "chest" => 6,
        "legs" => 7,
        "feet" => 8,
        "offhand" => 45,
        _ => return None,
    };
    how.get("allowed_entities").is_none_or(|set| among(set, "entity_type", "player")).then_some((key, how))
}

/// A player puts on what is in their hand, and takes off what was there. True if that is what
/// using it does.
pub fn put_on(shared: &Shared, slot: &PlayerSlot<'_>) -> bool {
    let stack = slot.held_stack();
    let Some((key, how)) = worn_at(&stack).filter(|(_, how)| yes(how, "swappable", true)) else { return false };
    let who = slot.uuid();
    let hand = 36 + slot.selected_hotbar();
    let was = shared.players.slot_of(who, key).map_or(Stack::EMPTY, |s| Stack::from_raw(&s));
    let creative = slot.game_mode() == 1;
    if hand == key || (!creative && crate::powers::has(&was, "prevent_armor_change")) || (!was.is_empty() && was.same(&stack)) {
        // The player's game may have thought otherwise.
        for k in [hand, key] {
            let now = shared.players.slot_of(who, k).unwrap_or_else(|| vec![0]);
            shared.players.set_slot(who, k, now);
        }
        return true;
    }
    shared.statistics.item(who, crate::statistics::kind::USED, Some(stack.item), 1);
    let _ = how;
    if stack.count <= 1 {
        if !was.is_empty() || !creative {
            shared.players.set_slot(who, hand, was.to_raw());
        }
        shared.players.set_slot(who, key, stack.to_raw());
    } else {
        if !creative {
            shared.players.set_slot(who, hand, Stack { count: stack.count - 1, ..stack.clone() }.to_raw());
        }
        shared.players.set_slot(who, key, Stack { count: 1, ..stack }.to_raw());
        if !was.is_empty() && !shared.players.give(who, &was.to_raw()) {
            shared.drops.throw(shared, slot, was.to_raw());
        }
    }
    true
}

/// The sound of what a player has just put on, for everyone; `before` is what they wore.
pub fn dressed(shared: &Shared, slot: &PlayerSlot<'_>, before: &mut Option<[Vec<u8>; 4]>) {
    let now: [Vec<u8>; 4] = std::array::from_fn(|i| shared.players.slot_of(slot.uuid(), 5 + i as u8).unwrap_or_default());
    if let Some(was) = before.as_ref().filter(|was| **was != now && slot.game_mode() != 3) {
        if was.iter().zip(&now).any(|(was, now)| crate::container::item_of(was).is_some() && crate::container::item_of(now).is_none()) {
            crate::vibrations::by(shared, slot, "unequip");
        }
        for (i, (was, now)) in was.iter().zip(&now).enumerate().filter(|(_, (a, b))| a != b && !b.is_empty()) {
            crate::happen::tell(crate::happen::Of::ArmorChange, || about![slot.uuid(), ["head", "chest", "legs", "feet"][i], crate::java::looks::item(was), crate::java::looks::item(now)]);
            let (was, now) = (Stack::from_raw(if was.is_empty() { &[0] } else { was }), Stack::from_raw(now));
            // (Worn a little more, it is still what they had on.)
            let same = was.item == now.item && crate::enchant::with_damage(&was, 0).data == crate::enchant::with_damage(&now, 0).data;
            if !same {
                crate::vibrations::by(shared, slot, "equip");
            }
            if let Some((_, how)) = worn_at(&now).filter(|(key, _)| !same && *key == 5 + i as u8) {
                let sound = sound_of(how.get("equip_sound")).unwrap_or_else(|| "item.armor.equip_generic".to_owned());
                crate::sounds::play(shared, &sound, titan_protocol::packets::play::sound_source::PLAYERS, slot.position(), 1.0, 1.0);
            }
        }
    }
    *before = Some(now);
}

/// Whether something lying about, or worn, comes through a kind of harm unharmed.
pub fn withstands(stack: &Stack, cause: &str) -> bool {
    says(stack, "damage_resistant").is_some_and(|t| t.get("types").is_some_and(|set| among(set, "damage_type", cause)))
}

/// Whether what a player in adventure mode holds lets them break (`can_break`) or use it on
/// (`can_place_on`) a block.
pub fn allows(shared: &Shared, stack: &Stack, what: &str, pos: (i32, i32, i32)) -> bool {
    let Some(rules) = says(stack, what) else { return false };
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let blocks = shared.world.blocks();
    let name = blocks.name_of(state);
    let rules = if let Tag::List(l) = rules { l } else { vec![rules] };
    rules.iter().any(|rule| {
        rule.get("blocks").is_none_or(|set| among(set, "block", name))
            && match rule.get("state") {
                Some(Tag::Compound(want)) => want.iter().all(|(k, want)| {
                    let Some(have) = blocks.property(state, k) else { return false };
                    match want {
                        Tag::Compound(_) => {
                            let end = |key: &str| want.get(key).and_then(Tag::as_str);
                            // Numbers go by their size; other values only by being the same.
                            match have.parse::<i32>() {
                                Ok(have) => end("min").is_none_or(|m| m.parse().is_ok_and(|m: i32| have >= m)) && end("max").is_none_or(|m| m.parse().is_ok_and(|m: i32| have <= m)),
                                Err(_) => end("min").or(end("max")).is_none_or(|m| m == have),
                            }
                        }
                        _ => want.as_str() == Some(have),
                    }
                }),
                _ => true,
            }
            && rule.get("nbt").is_none_or(|want| {
                let want = want.as_str().and_then(|t| parse(t).ok()).unwrap_or_else(|| want.clone());
                crate::script::data::block_nbt(shared, pos).is_some_and(|have| crate::script::snbt::covers(&want, &have))
            })
    })
}

/// How a raised shield (or whatever blocks) takes a blow.
pub struct Guard(Tag);

impl Guard {
    pub fn of(stack: &Stack) -> Option<Self> {
        says(stack, "blocks_attacks").map(Self)
    }

    /// How long it must be up before it blocks.
    pub fn delay(&self) -> Duration {
        Duration::from_secs_f32(float(&self.0, "block_delay_seconds", 0.0).clamp(0.0, 1e6))
    }

    /// How much of a blow it takes: `angle` is how far round from where they look it came.
    pub fn takes(&self, cause: &str, dealt: f32, angle: f32) -> f32 {
        if self.0.get("bypassed_by").is_some_and(|set| among(set, "damage_type", cause)) {
            return 0.0;
        }
        let one = |r: &Tag| {
            if angle > float(r, "horizontal_blocking_angle", 90.0) || r.get("type").is_some_and(|set| !among(set, "damage_type", cause)) {
                return 0.0;
            }
            (float(r, "base", 0.0) + float(r, "factor", 1.0) * dealt).clamp(0.0, dealt)
        };
        let all = match self.0.get("damage_reductions") {
            Some(list) => entries(list).iter().map(one).sum(),
            None => one(&Tag::Compound(Vec::new())),
        };
        f32::min(all, dealt)
    }

    /// What that costs it.
    pub fn wears(&self, taken: f32) -> i32 {
        let none = Tag::Compound(Vec::new());
        let how = self.0.get("item_damage").unwrap_or(&none);
        if taken < float(how, "threshold", 1.0) { 0 } else { (float(how, "base", 0.0) + float(how, "factor", 1.0) * taken).floor() as i32 }
    }

    /// How many ticks it rests for when a weapon knocks it aside for so many seconds.
    pub fn rests(&self, seconds: f32) -> i32 {
        (seconds * float(&self.0, "disable_cooldown_scale", 1.0) * 20.0).clamp(0.0, 1e6) as i32
    }

    /// Its sound when it takes a blow, or is knocked aside.
    pub fn sound(&self, aside: bool) -> Option<String> {
        sound_of(self.0.get(if aside { "disabled_sound" } else { "block_sound" }))
    }
}

/// For how many seconds a weapon knocks a raised shield aside.
pub fn knocks_aside(weapon: &Stack) -> f32 {
    says(weapon, "weapon").map_or(0.0, |t| float(&t, "disable_blocking_for_seconds", 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn made(text: &str) -> Stack {
        let tag = parse(text).unwrap();
        Stack::from_raw(&crate::playerdata::item_from_tag(&tag).unwrap())
    }

    fn someone(shared: &Shared) -> PlayerSlot<'_> {
        let slot = shared.players.reserve(uuid::Uuid::from_u128(2), "Hungry", 99).unwrap();
        let _ = slot.announce();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((12.0, -60.0, 14.0)), rotation: None, on_ground: true });
        shared.players.set_game_mode("Hungry", 0);
        slot
    }

    #[test]
    fn an_item_is_what_its_data_says() {
        let stick = made("{id:\"stick\",count:3,components:{max_stack_size:16,food:{nutrition:4,saturation:2.0f},max_damage:10,damage:3}}");
        assert_eq!(stick.max(), 16);
        assert_eq!(crate::iteminfo::uses(&stick), Some(10));
        assert_eq!(crate::iteminfo::food(&stick).map(|f| (f.nutrition, f.always)), Some((4, false)));
        // One that has its use taken away, and one that never wears.
        assert_eq!(crate::iteminfo::food(&made("{id:\"apple\",count:1,components:{\"!food\":{}}}")), None);
        assert_eq!(crate::iteminfo::uses(&made("{id:\"iron_pickaxe\",count:1,components:{unbreakable:{}}}")), None);
        assert!(crate::iteminfo::uses(&made("{id:\"iron_pickaxe\",count:1}")).is_some());
        assert!(withstands(&made("{id:\"netherite_sword\",count:1}"), "lava") && !withstands(&made("{id:\"iron_sword\",count:1}"), "lava"));
        assert!(withstands(&made("{id:\"stick\",count:1,components:{damage_resistant:{types:\"#is_fire\"}}}"), "in_fire"));
        assert_eq!(knocks_aside(&made("{id:\"iron_axe\",count:1}")), 5.0);
        // Digging as its own data says.
        let quick = made("{id:\"stick\",count:1,components:{tool:{rules:[{blocks:\"#minecraft:mineable/pickaxe\",speed:20.0f,correct_for_drops:1b}]}}}");
        assert_eq!(crate::mining::suits("stone", &quick), (20.0, true));
        assert_eq!(crate::mining::suits("dirt", &quick), (1.0, false));
    }

    #[test]
    fn stew_leaves_its_bowl_and_a_totem_saves() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = someone(&shared);
        let who = slot.uuid();
        let mut vitals = crate::vitals::Vitals::default();
        let hold = |text: &str| shared.players.set_slot(who, 36, made(text).to_raw());
        let held = || crate::drops::item_name(slot.held_stack().item).unwrap_or("").to_owned();
        assert!(Eating::start(made("{id:\"mushroom_stew\",count:1}"), 0, &vitals, false).is_none(), "full");
        vitals.exhaust(40.0);
        vitals.tick(200, false, false, 0.0);
        vitals.hurt(5.0);
        hold("{id:\"mushroom_stew\",count:1}");
        let stew = Eating::start(slot.held_stack(), 0, &vitals, false).unwrap();
        assert!(!stew.done(Instant::now()) && stew.done(Instant::now() + Duration::from_millis(1600)));
        assert!(stew.finish(&shared, &slot, &mut vitals).is_empty());
        assert_eq!(held(), "bowl");
        // Honey takes poison away, and dried kelp is quick.
        hold("{id:\"honey_bottle\",count:1}");
        let honey = Eating::start(slot.held_stack(), 0, &vitals, false).unwrap();
        assert_eq!(honey.finish(&shared, &slot, &mut vitals).iter().map(|e| (e.id, e.ticks)).collect::<Vec<_>>(), [(crate::effects::id::POISON, 0)]);
        assert_eq!(held(), "glass_bottle");
        assert!(Eating::start(made("{id:\"golden_apple\",count:1}"), 0, &vitals, false).unwrap().finish(&shared, &slot, &mut vitals).len() == 2);
        // A stick that can be eaten, and rests after.
        let odd = made("{id:\"stick\",count:1,components:{consumable:{consume_seconds:0.0f},use_cooldown:{seconds:3.0f,cooldown_group:\"a:b\"}}}");
        assert!(Eating::start(odd.clone(), 0, &vitals, false).unwrap().done(Instant::now()));
        let mut resting = Resting::default();
        assert!(!resting.on(&odd));
        assert_eq!(resting.used(&odd).map(|c| (c.group, c.ticks)), Some(("a:b".to_owned(), 60)));
        assert!(resting.on(&odd) && !resting.on(&made("{id:\"stick\",count:1}")));
        // A totem, but not from the void.
        hold("{id:\"totem_of_undying\",count:1}");
        assert!(saved(&shared, &slot, "out_of_world").is_none());
        assert_eq!(saved(&shared, &slot, "mob_attack").unwrap().len(), 4);
        assert!(slot.held_stack().is_empty() && saved(&shared, &slot, "mob_attack").is_none());
    }

    #[test]
    fn armour_goes_on_from_the_hand() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let slot = someone(&shared);
        let who = slot.uuid();
        let name = |key: u8| shared.players.slot_of(who, key).map(|s| crate::drops::item_name(Stack::from_raw(&s).item).unwrap_or("")).unwrap_or("");
        shared.players.set_slot(who, 36, made("{id:\"iron_helmet\",count:1}").to_raw());
        assert!(put_on(&shared, &slot));
        assert_eq!((name(5), name(36)), ("iron_helmet", ""));
        shared.players.set_slot(who, 36, made("{id:\"diamond_helmet\",count:1}").to_raw());
        assert!(put_on(&shared, &slot));
        assert_eq!((name(5), name(36)), ("diamond_helmet", "iron_helmet"));
        // Pumpkins and heads are not put on that way, nor what players cannot wear.
        for other in ["carved_pumpkin", "player_head", "saddle", "stick"] {
            shared.players.set_slot(who, 36, made(&format!("{{id:\"{other}\",count:1}}")).to_raw());
            assert!(!put_on(&shared, &slot), "{other}");
        }
        // What a curse holds on stays.
        shared.players.set_slot(who, 5, made("{id:\"iron_helmet\",count:1,components:{enchantments:{\"minecraft:binding_curse\":1}}}").to_raw());
        shared.players.set_slot(who, 36, made("{id:\"diamond_helmet\",count:1}").to_raw());
        assert!(put_on(&shared, &slot));
        assert_eq!((name(5), name(36)), ("iron_helmet", "diamond_helmet"));
    }

    #[test]
    fn adventure_mode_goes_by_what_is_held() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let at = (12, -61, 12);
        let ground = shared.world.block_at(at.0, at.1, at.2).map(|s| shared.world.blocks().name_of(s)).unwrap();
        let with = |rules: &str| allows(&shared, &made(&format!("{{id:\"stick\",count:1,components:{{can_break:{rules}}}}}")), "can_break", at);
        assert!(with(&format!("{{blocks:\"{ground}\"}}")));
        assert!(with(&format!("[{{blocks:\"stone\"}},{{blocks:[\"dirt\",\"{ground}\"]}}]")));
        assert!(!with("{blocks:\"diamond_block\"}"));
        assert!(with("{blocks:\"#minecraft:mineable/shovel\"}"));
        assert!(!with(&format!("{{blocks:\"{ground}\",state:{{snowy:\"true\"}}}}")));
        assert!(!allows(&shared, &made("{id:\"stick\",count:1}"), "can_break", at));
    }

    #[test]
    fn a_shield_takes_what_comes_from_in_front() {
        let shield = Guard::of(&made("{id:\"shield\",count:1}")).unwrap();
        assert_eq!(shield.delay(), Duration::from_millis(250));
        assert_eq!((shield.takes("mob_attack", 6.0, 80.0), shield.takes("mob_attack", 6.0, 100.0), shield.takes("fall", 6.0, 0.0)), (6.0, 0.0, 0.0));
        assert_eq!((shield.wears(2.9), shield.wears(6.0), shield.rests(5.0)), (0, 7, 100));
        let half = Guard::of(&made("{id:\"stick\",count:1,components:{blocks_attacks:{damage_reductions:[{base:0.0f,factor:0.5f}]}}}")).unwrap();
        assert_eq!(half.takes("mob_attack", 6.0, 0.0), 3.0);
    }
}
