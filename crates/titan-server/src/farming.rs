//! Farming: tilling soil, planting, crops that grow, bone meal, and beds.

use titan_protocol::packets::play::{LevelEvent, SystemChat, UseItemOn};

use crate::players::{PlayerSlot, frame};
use crate::menu::Stack;
use crate::script::loot::{Case, number};
use crate::script::packs::to_json;
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The crop a seed item plants.
fn crop_of(item: &str) -> Option<&'static str> {
    match item {
        "wheat_seeds" => Some("wheat"),
        "carrot" => Some("carrots"),
        "potato" => Some("potatoes"),
        "beetroot_seeds" => Some("beetroots"),
        "pumpkin_seeds" => Some("pumpkin_stem"),
        "melon_seeds" => Some("melon_stem"),
        "torchflower_seeds" => Some("torchflower_crop"),
        "pitcher_pod" => Some("pitcher_crop"),
        _ => None,
    }
}

/// A block's sound, for everyone.
pub fn play(shared: &Shared, name: &str, pos: Pos) {
    if let Some(sound) = crate::sounds::id(name) {
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        shared.players.broadcast(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }));
    }
}

/// Whether there is water within four blocks of farmland at `pos` (level with it or one above).
pub fn water_near(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    (-4..=4).any(|dx| (-4..=4).any(|dz| (0..=1).any(|dy| shared.world.block_at_resident(pos.0 + dx, pos.1 + dy, pos.2 + dz).is_some_and(|s| blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water)))))
}

/// Whether something can go into a composter.
pub fn composts(stack: &Stack) -> bool {
    crate::iteminfo::has(stack, "compostable")
}

/// Something goes into a composter, which may raise its level.
pub fn fill_composter(shared: &Shared, at: (i32, i32, i32), held: &Stack) {
    let rose = into_composter(shared, at, held);
    shared.players.broadcast_near(frame(&LevelEvent { event: 1500, pos: at, data: i32::from(rose) }), at.0, at.2);
}

/// As [`fill_composter`], with nobody told: whether its level rose.
pub fn into_composter(shared: &Shared, at: (i32, i32, i32), held: &Stack) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(at.0, at.1, at.2) else { return false };
    let (Some(level), Some(says)) = (blocks.property(state, "level").and_then(|l| l.parse::<i32>().ok()), crate::iteminfo::component(held, "compostable")) else { return false };
    let case = Case { state: Some(state), ..Case::at(shared, (f64::from(at.0) + 0.5, f64::from(at.1) + 0.5, f64::from(at.2) + 0.5)) };
    let layers = if level < 7 { says.get("layers").map_or(0, |l| number(&to_json(l), &case, true) as i32) } else { 0 };
    let rose = crate::happen::tell(crate::happen::Of::Compost, || about![shared.dim, at.0, at.1, at.2, crate::java::looks::item(&held.to_raw()), u8::from(layers > 0)]).number(u8::from(layers > 0)).unwrap_or(0) > 0 && level < 7;
    if rose {
        let now = (level + layers.max(1)).min(7);
        let _ = shared.edit_block(at, blocks.changed(state, &[("level", &now.to_string())]));
        // A seventh level is ready a second later.
        if now == 7 {
            shared.schedule(20, at);
        }
    }
    rose
}

/// A composter seven levels full is ready.
pub fn composter_ready(shared: &Shared, at: (i32, i32, i32)) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(at.0, at.1, at.2).filter(|s| blocks.name_of(*s) == "composter" && blocks.property(*s, "level") == Some("7")) else { return };
    let _ = shared.edit_block(at, blocks.changed(state, &[("level", "8")]));
    play(shared, "block.composter.ready", at);
}

/// Bone meal was taken out of a composter.
pub fn empty_composter(shared: &Shared, at: (i32, i32, i32)) {
    let blocks = shared.world.blocks();
    if let Some(state) = shared.world.block_at(at.0, at.1, at.2) {
        let _ = shared.edit_block(at, blocks.changed(state, &[("level", "0")]));
    }
}

/// Washes one pattern off a banner: the last one goes, as in the game.
/// True if a pattern was taken away.
fn washed_pattern(washed: &mut crate::menu::Stack) -> bool {
    let mut all: Vec<(String, crate::nbt::Tag)> = crate::components::to_nbt(&washed.data);
    let Some((_, crate::nbt::Tag::List(patterns))) = all.iter_mut().find(|(k, _)| k == "minecraft:banner_patterns") else { return false };
    if patterns.pop().is_none() {
        return false;
    }
    let compound = crate::nbt::Tag::Compound(all);
    washed.data = crate::components::from_nbt(Some(&compound));
    true
}

/// A composter, cauldron, cake or respawn anchor used: what each does with
/// what is held. `None` if the block is none of these.
fn use_on_vessel(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn, state: u16, name: &str, held: &str) -> Option<bool> {
    let blocks = shared.world.blocks();
    let int = |p: &str| blocks.property(state, p).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
    let set = |new: u16| {
        let _ = shared.edit_block(click.pos, new);
    };
    let creative = slot.game_mode() == 1;
    let use_up = || {
        if !creative {
            let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }));
        }
    };
    // Swaps the held item for another (a bucket for a full one, a bottle for a potion).
    let swap = |into: Vec<u8>| crate::building::fill_held(shared, slot, into);
    let stack = |name: &str| crate::drops::item_named(name).map(|i| crate::drops::stack_of(i, 1));
    match name {
        "composter" => {
            let level = int("level");
            if level == 8 {
                // Ready: out comes bone meal.
                if let Some(meal) = stack("bone_meal") {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 1.1, f64::from(click.pos.2) + 0.5), meal);
                }
                empty_composter(shared, click.pos);
                play(shared, "block.composter.empty", click.pos);
                return Some(true);
            }
            let stack = slot.held_stack();
            if !composts(&stack) {
                return None;
            }
            if level >= 7 {
                return Some(true);
            }
            use_up();
            fill_composter(shared, click.pos, &stack);
            Some(true)
        }
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => {
            let level = int("level");
            // What is in it changes, unless a plugin would not have it.
            macro_rules! to {
                ($state:expr, $why:expr) => {{
                    let to = $state;
                    if crate::happen::tell(crate::happen::Of::Cauldron, || about![shared.dim, click.pos.0, click.pos.1, click.pos.2, blocks.describe(to), $why, slot.uuid()]).no() {
                        return Some(true);
                    }
                    set(to);
                }};
            }
            match (name, held) {
                // A full bucket goes in whatever was in it before; lava and powder snow not under water.
                (_, "water_bucket" | "lava_bucket" | "powder_snow_bucket") => {
                    let under = shared.world.block_at(click.pos.0, click.pos.1 + 1, click.pos.2).and_then(|s| blocks.fluid_of(s)).is_some_and(|f| f.0 == crate::fluid::Fluid::Water);
                    if held != "water_bucket" && under {
                        return Some(true);
                    }
                    let (into, sound) = match held {
                        "water_bucket" => ("water_cauldron[level=3]", "item.bucket.empty"),
                        "lava_bucket" => ("lava_cauldron", "item.bucket.empty_lava"),
                        _ => ("powder_snow_cauldron[level=3]", "item.bucket.empty_powder_snow"),
                    };
                    to!(blocks.parse_state(into).ok()?, "bucket_empty");
                    swap(stack("bucket")?);
                    play(shared, sound, click.pos);
                    shared.statistics.one(slot.uuid(), "fill_cauldron");
                }
                // And an empty one takes out a whole one's worth.
                ("water_cauldron" | "lava_cauldron" | "powder_snow_cauldron", "bucket") => {
                    if name != "lava_cauldron" && level < 3 {
                        return None;
                    }
                    let (full, sound) = match name {
                        "water_cauldron" => ("water_bucket", "item.bucket.fill"),
                        "lava_cauldron" => ("lava_bucket", "item.bucket.fill_lava"),
                        _ => ("powder_snow_bucket", "item.bucket.fill_powder_snow"),
                    };
                    to!(blocks.state_of("cauldron")?, "bucket_fill");
                    swap(stack(full)?);
                    play(shared, sound, click.pos);
                    shared.statistics.one(slot.uuid(), "use_cauldron");
                }
                ("water_cauldron", "glass_bottle") => {
                    to!(if level <= 1 { blocks.state_of("cauldron")? } else { blocks.changed(state, &[("level", &(level - 1).to_string())]) }, "bottle_fill");
                    swap(crate::effects::potion_stack("potion", "water", 1)?);
                    play(shared, "item.bottle.fill", click.pos);
                    shared.statistics.one(slot.uuid(), "use_cauldron");
                }
                ("cauldron" | "water_cauldron", "potion") if level < 3 && crate::effects::potion_of(&slot.held_stack().to_raw()).is_some_and(|(_, p)| crate::effects::POTIONS.get(p as usize).is_some_and(|p| p.0 == "water")) => {
                    to!(blocks.parse_state(&format!("water_cauldron[level={}]", level + 1)).ok()?, "bottle_empty");
                    swap(stack("glass_bottle")?);
                    play(shared, "item.bottle.empty", click.pos);
                    shared.statistics.one(slot.uuid(), "use_cauldron");
                }
                // Water washes the dye out of leather, the colour off a shulker box, and the
                // last pattern off a banner: a third of a cauldron each.
                ("water_cauldron", _) => {
                    let mut washed = slot.held_stack();
                    let why;
                    let dye = crate::components::names().iter().position(|n| *n == "dyed_color").map(|i| i as u32);
                    let mut patch = crate::components::Patch::of(&washed.data)?;
                    if let Some(dye) = dye.filter(|d| patch.has(*d)) {
                        patch.take(dye);
                        washed.data = if patch.is_empty() { Vec::new() } else { patch.to_bytes() };
                        why = "armor_wash";
                    } else if held.ends_with("_shulker_box") {
                        washed.item = crate::drops::item_named("shulker_box")?;
                        why = "shulker_wash";
                    } else if held.ends_with("_banner") && washed_pattern(&mut washed) {
                        why = "banner_wash";
                    } else {
                        return None;
                    }
                    to!(if level <= 1 { blocks.state_of("cauldron")? } else { blocks.changed(state, &[("level", &(level - 1).to_string())]) }, why);
                    shared.statistics.one(slot.uuid(), match why {
                        "armor_wash" => "clean_armor",
                        "shulker_wash" => "clean_shulker_box",
                        _ => "clean_banner",
                    });
                    // (Armour is washed as it is held; of banners and boxes, one at a time.)
                    if why == "armor_wash" {
                        shared.players.set_slot(slot.uuid(), 36 + slot.selected_hotbar(), washed.to_raw());
                    } else {
                        swap(crate::menu::Stack { count: 1, ..washed }.to_raw());
                    }
                }
                _ => return None,
            }
            Some(true)
        }
        "cake" => {
            // A slice: two food and a little saturation, when hungry (or in creative).
            if slot.food() >= 20 && !creative {
                return None;
            }
            let bites = int("bites");
            // (`eat(2, 0.1)`: twice the food times a modifier of 0.1.)
            slot.feed(2, 0.4);
            shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::EAT_CAKE_SLICE, 1);
            set(if bites >= 6 { 0 } else { blocks.changed(state, &[("bites", &(bites + 1).to_string())]) });
            play(shared, "entity.generic.eat", click.pos);
            Some(true)
        }
        "respawn_anchor" => {
            let charges = int("charges");
            if held == "glowstone" && charges < 4 {
                use_up();
                set(blocks.changed(state, &[("charges", &(charges + 1).to_string())]));
                play(shared, "block.respawn_anchor.charge", click.pos);
                return Some(true);
            }
            // Charged, outside the nether, it blows up.
            let works = crate::environment::flag_at(shared, "gameplay/respawn_anchor_works", click.pos);
            if charges > 0 && !works {
                set(0);
                let at = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 0.5, f64::from(click.pos.2) + 0.5);
                crate::explosion::explode(shared, at, 5.0, crate::explosion::By::Bed);
                return Some(true);
            }
            // In the nether it is where they come back to.
            if charges > 0 {
                let at = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1), f64::from(click.pos.2) + 0.5);
                let already = slot.bed_dim() == shared.dim && !slot.spawn_forced() && slot.bed().is_some_and(|b| (b.0.floor(), b.1.floor(), b.2.floor()) == (at.0.floor(), at.1, at.2.floor()));
                if !already && !crate::happen::tell(crate::happen::Of::Home, || about![slot.uuid(), shared.dim, at.0, at.1, at.2, "respawn_anchor"]).no() {
                    slot.set_bed(Some(at), shared.dim);
                    play(shared, "block.respawn_anchor.set_spawn", click.pos);
                    shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(crate::lang::tr("bed_spawn_set"))));
                }
                return Some(true);
            }
            None
        }
        _ => None,
    }
}

/// Whether bees take nectar from a block of this name (the game's `flowers`).
pub fn flower(name: &str) -> bool {
    matches!(
        name,
        "dandelion" | "poppy" | "blue_orchid" | "allium" | "azure_bluet" | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy" | "cornflower" | "lily_of_the_valley" | "wither_rose" | "torchflower" | "sunflower" | "lilac" | "rose_bush" | "peony" | "pitcher_plant" | "pink_petals" | "wildflowers" | "flowering_azalea" | "flowering_azalea_leaves" | "mangrove_propagule" | "cherry_leaves" | "spore_blossom" | "chorus_flower" | "open_eyeblossom" | "cactus_flower"
    )
}

/// Using a block that does something of its own with a click: a bed is slept in, TNT lit,
/// a cauldron or composter filled, a hive emptied, a pumpkin carved. True if the click was used up.
pub fn use_block(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let blocks = shared.world.blocks();
    let (x, y, z) = click.pos;
    let Some(state) = shared.world.block_at(x, y, z) else { return false };
    let name = blocks.name_of(state);
    if name.ends_with("_bed") {
        if click.off_hand {
            return false;
        }
        sleep(shared, slot, click.pos);
        return true;
    }
    let held = slot.held_item().and_then(crate::drops::item_name).unwrap_or("");
    if crate::explosion::ignite(shared, held, click.pos) {
        burn_up(shared, slot, held);
        return true;
    }
    if let Some(done) = use_on_vessel(shared, slot, click, state, name, held) {
        return done;
    }
    // A full nest or hive gives three honeycomb to shears and a honey bottle to a glass bottle;
    // its bees go for whoever took it, unless a campfire smokes them out below.
    if matches!(name, "bee_nest" | "beehive") && blocks.property(state, "honey_level") == Some("5") && matches!(held, "shears" | "glass_bottle") {
        let _ = shared.edit_block(click.pos, blocks.changed(state, &[("honey_level", "0")]));
        if held == "shears" {
            // (What the game's table for it gives: three honeycomb, unless a data pack says otherwise.)
            for comb in crate::script::loot::harvest(shared, "harvest/beehive", click.pos, state) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5), comb);
            }
            play(shared, "block.beehive.shear", click.pos);
            if slot.spends() {
                crate::building::wear_held_tool(shared, slot, |_| 1);
            }
        } else if let Some(honey) = crate::drops::item_named("honey_bottle").map(|h| crate::drops::stack_of(h, 1)) {
            play(shared, "item.bottle.fill", click.pos);
            if slot.spends() {
                let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                if crate::container::item_of(&left).is_none() {
                    slot.record_stack(36 + i16::from(slot.selected_hotbar()), &honey);
                    shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: honey }));
                } else {
                    shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }));
                    if !slot.give(&honey) {
                        shared.drops.spawn(&shared.players, shared.next_entity_id(), slot.position(), honey);
                    }
                }
            }
        }
        shared.mobs.hive_robbed(shared, click.pos, state, slot.uuid());
        return true;
    }
    // Shears carve a face into a pumpkin, and four seeds fall out.
    if held == "shears" && name == "pumpkin" {
        // (From the top or underneath the face looks at whoever carves it.)
        let side = if click.face >= 2 { usize::from(click.face.min(5)) } else { [2, 5, 3, 4][((slot.rotation().0 / 90.0 + 0.5).floor() as i64).rem_euclid(4) as usize] };
        let facing = ["down", "up", "north", "south", "west", "east"][side];
        if let Ok(carved) = blocks.parse_state(&format!("carved_pumpkin[facing={facing}]")) {
            if shared.edit_block(click.pos, carved).is_ok() {
                play(shared, "block.pumpkin.carve", click.pos);
                // (What the game's table for it gives: four seeds, unless a data pack says otherwise.)
                for seeds in crate::script::loot::harvest(shared, "carve/pumpkin", click.pos, state) {
                    let face = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][side];
                    let at = (f64::from(x) + 0.5 + f64::from(face.0) * 0.65, f64::from(y) + 0.1, f64::from(z) + 0.5 + f64::from(face.2) * 0.65);
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), at, seeds);
                }
                if slot.spends() {
                    crate::building::wear_held_tool(shared, slot, |_| 1);
                }
            }
            return true;
        }
    }
    false
}

/// What lights a fire wears, or is gone (a fire charge).
fn burn_up(shared: &Shared, slot: &PlayerSlot<'_>, held: &str) {
    if held == "fire_charge" {
        crate::books::take_one(shared, slot);
    } else if slot.spends() {
        crate::building::wear_held_tool(shared, slot, |_| 1);
    }
}

/// Using the held item on a block: a hoe tills, seeds are planted, bone meal
/// feeds a crop. True if the click was used up.
pub fn use_on(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let blocks = shared.world.blocks();
    let (x, y, z) = click.pos;
    let Some(state) = shared.world.block_at(x, y, z) else { return false };
    let name = blocks.name_of(state);
    let Some(held) = slot.held_item().and_then(crate::drops::item_name) else { return false };
    if crate::hands::use_on(shared, slot, click, state, name, held) {
        return true;
    }
    if crate::portal::insert_eye(shared, held, click.pos) {
        if slot.spends() {
            let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
            shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack }));
        }
        return true;
    }
    if crate::fire::ignite(shared, held, click.pos, click.face, Some(slot.uuid())) {
        burn_up(shared, slot, held);
        return true;
    }
    let above = (x, y + 1, z);
    let air_above = shared.world.block_at(above.0, above.1, above.2).is_some_and(|s| blocks.is_air(s));
    // An axe strips a log, a shovel makes a path, a hoe tills.
    if crate::transform::use_on(shared, slot, click.pos, i32::from(click.face)) {
        return true;
    }
    if let Some(crop) = crop_of(held) {
        if name == "farmland" && click.face == 1 && air_above {
            if let Ok(planted) = blocks.parse_state(if crop == "pitcher_crop" { "pitcher_crop[half=lower]" } else { crop }) {
                if shared.edit_block(above, planted).is_ok() {
                    play(shared, "item.crop.plant", above);
                    if slot.spends() {
                        let _ = slot.use_one(slot.selected_hotbar());
                    }
                }
            }
            return true;
        }
    }
    if held == "bone_meal" {
        if crate::happen::tell(crate::happen::Of::Fertilize, || about![slot.uuid(), click.pos.0, click.pos.1, click.pos.2]).no() {
            return true;
        }
        let on = match crate::nature::feed(shared, click.pos) {
            Some(true) => click.pos,
            _ if crate::nature::feed_water(shared, click.pos, click.face) => beside(click),
            // (What takes bone meal but cannot grow now lets it be.)
            other => return other.is_some(),
        };
        shared.players.broadcast_near(frame(&LevelEvent { event: 1505, pos: on, data: 15 }), on.0, on.2);
        if slot.spends() {
            let _ = slot.use_one(slot.selected_hotbar());
        }
        return true;
    }
    false
}

/// The spot before the clicked face of a block.
fn beside(click: &UseItemOn) -> Pos {
    let d = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(click.face).min(5)];
    (click.pos.0 + d.0, click.pos.1 + d.1, click.pos.2 + d.2)
}

/// Bone meal from a dispenser: grows the crop or sapling at `pos`. Returns
/// whether it did anything.
pub fn bone_meal_at(shared: &Shared, pos: Pos) -> bool {
    let grew = crate::nature::feed(shared, pos) == Some(true) || crate::nature::feed_water(shared, (pos.0, pos.1 - 1, pos.2), 1);
    if grew {
        shared.players.broadcast(frame(&LevelEvent { event: 1505, pos, data: 15 }));
    }
    grew
}

/// The farmland somebody with their feet here stands on, if it is that.
pub fn farmland_at(shared: &Shared, feet: Pos) -> Option<Pos> {
    [feet, (feet.0, feet.1 - 1, feet.2)].into_iter().find(|p| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| shared.world.blocks().name_of(s) == "farmland"))
}

/// Farmland landed on hard turns back to dirt; the crop on it breaks off.
pub fn trample(shared: &Shared, feet: Pos) {
    let blocks = shared.world.blocks();
    let Some(pos) = farmland_at(shared, feet) else { return };
    let above = (pos.0, pos.1 + 1, pos.2);
    if let Some(crop) = shared.world.block_at(above.0, above.1, above.2).filter(|s| crate::script::packs::in_tag("block", "maintains_farmland", blocks.name_of(*s)) && !blocks.name_of(*s).contains("_gate")) {
        if shared.take_block(above).is_ok() {
            crate::building::let_fall(shared, above, crop);
        }
    }
    back_to_dirt(shared, pos);
}

/// Something on fire is put out by what is in a cauldron, which costs it a level; powder snow
/// melts to water (`LayeredCauldronBlock.handleEntityOnFireInside`).
pub fn douse(shared: &Shared, pos: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2).filter(|s| matches!(blocks.name_of(*s), "water_cauldron" | "powder_snow_cauldron")) else { return };
    let left = blocks.property(state, "level").and_then(|l| l.parse::<u8>().ok()).unwrap_or(1).saturating_sub(1);
    let now = if left == 0 { blocks.state_of("cauldron") } else { blocks.state_of("water_cauldron").map(|s| blocks.changed(s, &[("level", &left.to_string())])) };
    if let Some(now) = now {
        let _ = shared.edit_block(pos, now);
    }
}

/// Farmland turns to dirt, which is a sixteenth higher: whatever stands on it is lifted with it
/// (the game's `pushEntitiesUp`), or it would sink in and fall through.
pub fn back_to_dirt(shared: &Shared, pos: Pos) {
    let Some(dirt) = shared.world.blocks().state_of("dirt") else { return };
    // (Players before their games hear of the block.)
    shared.players.in_dim(shared.dim).lift_onto(pos);
    if shared.edit_block(pos, dirt).is_ok() {
        shared.mobs.note_raised(pos);
    }
}

/// Shows a player a few words over what they hold, by the game's name for them, so that each
/// game says it in its own language.
fn say_over(shared: &Shared, slot: &PlayerSlot<'_>, text: &crate::nbt::Tag) {
    shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChatNbt { nbt: crate::nbt::write_network(text), overlay: true }));
}

fn words(key: &str) -> crate::nbt::Tag {
    crate::nbt::compound([("translate", crate::nbt::Tag::String(key.to_owned()))])
}

/// Which way a bed's head is from its foot, and whether a state is the head's half.
pub(crate) fn lies(blocks: &crate::world::WorldBlocks, state: u16) -> ((i32, i32), bool) {
    let step = match blocks.property(state, "facing").unwrap_or("north") { "north" => (0, -1), "south" => (0, 1), "east" => (1, 0), _ => (-1, 0) };
    (step, blocks.property(state, "part") != Some("foot"))
}

/// Lying down in a bed (`AbstractBedBlock.useWithoutItem`, `ServerPlayer.startSleepInBed`):
/// what comes of it goes by the rule for beds where and when this is.
fn sleep(shared: &Shared, slot: &PlayerSlot<'_>, bed: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(bed.0, bed.1, bed.2) else { return };
    let name = blocks.name_of(state);
    // The head of the bed, whichever half was clicked.
    let (step, is_head) = lies(blocks, state);
    let head = if is_head { bed } else { (bed.0 + step.0, bed.1, bed.2 + step.1) };
    let foot = (head.0 - step.0, head.1, head.2 - step.1);
    let other = if is_head { foot } else { head };
    if !shared.world.block_at(other.0, other.1, other.2).is_some_and(|s| blocks.name_of(s) == name && lies(blocks, s).1 != is_head) {
        return;
    }
    let straw = name == "straw_bed";
    let rule = crate::environment::bed_rule(shared, straw, head);
    let refuse = |rule: &crate::environment::BedRule| {
        if let Some(text) = &rule.refusal {
            // (The usual words are the ones in lang.toml, which an operator may have changed.)
            if text["translate"] == "block.minecraft.bed.no_sleep" {
                shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChat { text: crate::lang::tr("bed_not_night"), color: None, overlay: true }));
            } else {
                say_over(shared, slot, &crate::script::packs::from_json(text));
            }
        }
    };
    if rule.destroy_on_use {
        refuse(&rule);
        if straw {
            fall_apart(shared, head);
            return;
        }
        for part in [foot, head] {
            let _ = shared.edit_block(part, 0);
        }
        let at = (f64::from(head.0) + 0.5, f64::from(head.1) + 0.5, f64::from(head.2) + 0.5);
        crate::explosion::explode(shared, at, 5.0, crate::explosion::By::Bed);
        return;
    }
    if shared.world.block_at(head.0, head.1, head.2).is_some_and(|s| blocks.property(s, "occupied") == Some("true")) {
        if !shared.mobs.out_of_bed(shared, head) {
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SystemChat { text: crate::lang::tr("bed_occupied"), color: None, overlay: true }));
        }
        return;
    }
    if slot.sleeping().is_some() {
        return;
    }
    // Close enough to either half, and with room over it.
    let me = slot.position();
    let near = |p: Pos| (me.0 - f64::from(p.0) - 0.5).abs() <= 3.0 && (me.1 - f64::from(p.1)).abs() <= 2.0 && (me.2 - f64::from(p.2) - 0.5).abs() <= 3.0;
    if !near(head) && !near(foot) {
        return say_over(shared, slot, &words("block.minecraft.bed.too_far_away"));
    }
    let shut = |p: Pos| shared.world.block_at(p.0, p.1 + 1, p.2).is_some_and(|s| crate::physics::boxes_of(s) == [[0, 0, 0, 64, 64, 64]] && blocks.dampening(s) >= 15);
    if shut(head) || shut(foot) {
        return say_over(shared, slot, &words("block.minecraft.bed.obstructed"));
    }
    if rule.set_spawn {
        let at = (f64::from(head.0) + 0.5, f64::from(head.1) + 0.6, f64::from(head.2) + 0.5);
        let already = slot.bed_dim() == shared.dim && !slot.spawn_forced() && slot.bed() == Some(at);
        if already {
            slot.set_bed(Some(at), shared.dim);
        } else if !crate::happen::tell(crate::happen::Of::Home, || about![slot.uuid(), shared.dim, at.0, at.1, at.2, "bed"]).no() {
            slot.set_bed(Some(at), shared.dim);
            shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(crate::lang::tr("bed_spawn_set"))));
        }
    }
    if !rule.sleep {
        return refuse(&rule);
    }
    if slot.game_mode() != 1 && shared.mobs.monsters_by_bed(head, slot.uuid()) {
        return say_over(shared, slot, &words("block.minecraft.bed.not_safe"));
    }
    if crate::java::heard::bed(slot.uuid(), true, head) {
        return;
    }
    set_occupied(shared, &[head, foot], true);
    slot.set_sleeping(Some(head));
    // A straw bed counts in its own right, as in the game.
    shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, if straw { crate::statistics::custom::SLEEP_IN_STRAW_BED } else { crate::statistics::custom::SLEEP_IN_BED }, 1);
    shared.statistics.set(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::TIME_SINCE_REST, 0);
    if rule.set_spawn {
        crate::advancements::award(shared, slot.uuid(), "slept_in_bed", &crate::advancements::Event::default());
    }
    if shared.rules.number(crate::gamerules::rule::SLEEPING_PERCENTAGE) > 100 {
        say_over(shared, slot, &words("sleep.not_possible"));
    }
    tell_sleepers(shared);
}

/// Tells everybody here how many are in bed and how many it takes (`announceSleepStatus`).
fn tell_sleepers(shared: &Shared) {
    let percent = shared.rules.number(crate::gamerules::rule::SLEEPING_PERCENTAGE).max(0) as usize;
    if percent > 100 {
        return;
    }
    let (asleep, total) = shared.players.in_bed();
    let needed = (total * percent).div_ceil(100).max(1);
    let text = if asleep >= needed {
        words("sleep.skipping_night")
    } else {
        let number = |n: usize| crate::nbt::Tag::String(n.to_string());
        crate::nbt::compound([("translate", crate::nbt::Tag::String("sleep.players_sleeping".to_owned())), ("with", crate::nbt::Tag::List(vec![number(asleep), number(needed)]))])
    };
    shared.players.broadcast(frame(&titan_protocol::packets::play::SystemChatNbt { nbt: crate::nbt::write_network(&text), overlay: true }));
}

/// A straw bed goes to pieces: slept in once, or lain down in where it cannot be.
fn fall_apart(shared: &Shared, head: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(head.0, head.1, head.2) else { return };
    let (step, _) = lies(blocks, state);
    play(shared, "block.straw_bed.break_leave", head);
    for part in [head, (head.0 - step.0, head.1, head.2 - step.1)] {
        let _ = shared.edit_block(part, 0);
    }
}

fn set_occupied(shared: &Shared, parts: &[Pos], occupied: bool) {
    let blocks = shared.world.blocks();
    for &p in parts {
        if let Some(s) = shared.world.block_at(p.0, p.1, p.2).filter(|s| blocks.name_of(*s).ends_with("_bed")) {
            let _ = shared.edit_block(p, blocks.changed(s, &[("occupied", if occupied { "true" } else { "false" })]));
        }
    }
}

/// Both halves of the bed whose head is at `head`.
fn halves(shared: &Shared, head: Pos) -> Option<[Pos; 2]> {
    let (step, _) = lies(shared.world.blocks(), shared.world.block_at(head.0, head.1, head.2)?);
    Some([head, (head.0 - step.0, head.1, head.2 - step.1)])
}

/// The bed at `head` (its head half) is slept in now (by a villager).
pub fn take_bed(shared: &Shared, head: Pos) {
    if let Some(parts) = halves(shared, head) {
        set_occupied(shared, &parts, true);
    }
}

/// The bed at `head` (its head half) is no longer slept in: whoever was in it is gone from here.
pub fn free_bed(shared: &Shared, head: Pos) {
    if let Some(parts) = halves(shared, head) {
        set_occupied(shared, &parts, false);
    }
}

/// Somebody got up from the bed at `head`. One of straw does not last another night.
pub fn leave_bed(shared: &Shared, head: Pos) {
    free_bed(shared, head);
    let Some(state) = shared.world.block_at(head.0, head.1, head.2) else { return };
    let name = shared.world.blocks().name_of(state);
    if name.ends_with("_bed") && crate::environment::bed_rule(shared, name == "straw_bed", head).destroy_on_leave {
        if name == "straw_bed" {
            fall_apart(shared, head);
        } else {
            for part in halves(shared, head).into_iter().flatten() {
                let _ = shared.edit_block(part, 0);
            }
            crate::explosion::explode(shared, (f64::from(head.0) + 0.5, f64::from(head.1) + 0.5, f64::from(head.2) + 0.5), 5.0, crate::explosion::By::Bed);
        }
    }
}

/// Somebody gets up from the bed at `head`: they stand beside it, looking at it
/// (`LivingEntity.stopSleeping`). To be done while the bed is still there.
pub fn stand_by(shared: &Shared, who: uuid::Uuid, head: Pos) {
    let blocks = shared.world.blocks();
    if !shared.world.block_at(head.0, head.1, head.2).is_some_and(|s| blocks.name_of(s).ends_with("_bed")) {
        return;
    }
    let yaw = shared.players.look_at(who).map_or(0.0, |l| l.0);
    let middle = (f64::from(head.0) + 0.5, f64::from(head.1), f64::from(head.2) + 0.5);
    let to = crate::respawn::stand_up(shared, head, yaw).unwrap_or((middle.0, middle.1 + 1.1, middle.2));
    shared.players.place(who, to, Some((crate::play::facing(to, middle), 0.0)));
}

/// A player got up of their own accord.
pub fn got_up(shared: &Shared, slot: &PlayerSlot<'_>, head: Pos) {
    if crate::java::heard::bed(slot.uuid(), false, head) {
        return;
    }
    slot.set_sleeping(None);
    stand_by(shared, slot.uuid(), head);
    leave_bed(shared, head);
    tell_sleepers(shared);
}

/// Every tick: beds whose sleeper was hurt, was moved, went elsewhere or left the game are free
/// again, and nobody sleeps on in a bed that is no longer there.
pub fn see_beds(shared: &Shared) {
    let blocks = shared.world.blocks();
    let now = shared.players.abed();
    let mut before = shared.beds.lock().unwrap_or_else(|e| e.into_inner());
    if now.is_empty() && before.is_empty() {
        return;
    }
    let left: Vec<Pos> = before.iter().filter(|(_, bed)| !now.iter().any(|(_, b)| b == bed)).map(|(_, bed)| *bed).collect();
    before.clone_from(&now);
    drop(before);
    for head in &left {
        if shared.world.block_at(head.0, head.1, head.2).is_some_and(|s| blocks.property(s, "occupied") == Some("true")) {
            leave_bed(shared, *head);
        }
    }
    let mut woken = !left.is_empty();
    for (who, head) in now {
        if shared.world.block_at_resident(head.0, head.1, head.2).is_some_and(|s| !blocks.name_of(s).ends_with("_bed")) {
            woken |= shared.players.wake(who);
        }
    }
    if woken {
        tell_sleepers(shared);
    }
}

/// Once a second: when enough players here have slept a while (the
/// players_sleeping_percentage rule), morning comes, the weather clears and everyone gets
/// up; and nobody sleeps on where it is no longer the time for it.
pub fn pass_night(shared: &Shared) {
    let (slept, total) = shared.players.sleepers();
    let percent = shared.rules.number(crate::gamerules::rule::SLEEPING_PERCENTAGE).max(0) as usize;
    if slept == 0 || slept < (total * percent).div_ceil(100).max(1) {
        // (A bed says for itself whether it may still be slept in.)
        let late = |head: &Pos| {
            let straw = shared.world.block_at(head.0, head.1, head.2).map(|s| shared.world.blocks().name_of(s)).filter(|n| n.ends_with("_bed")).map(|n| n == "straw_bed");
            straw.is_some_and(|straw| !crate::environment::bed_rule(shared, straw, *head).sleep)
        };
        for (who, head) in shared.players.wake_where(late) {
            stand_by(shared, who, head);
            leave_bed(shared, head);
        }
        return;
    }
    if shared.rules.on(crate::gamerules::rule::ADVANCE_TIME) && crate::clock::of_dimension(shared.dim) == Some(crate::clock::OVERWORLD)
        && !crate::happen::tell(crate::happen::Of::TimeSkip, || about![24_000 - shared.day_time().rem_euclid(24_000)]).no()
    {
        shared.set_day_time(0);
    }
    if crate::environment::weathers(shared) && shared.raining() && shared.rules.on(crate::gamerules::rule::ADVANCE_WEATHER) {
        shared.skies.reset();
    }
    let woken = shared.players.wake_where(|_| true);
    shared.mobs.morning_gifts(shared, &woken.iter().map(|w| w.1).collect::<Vec<_>>());
    for (who, head) in woken {
        stand_by(shared, who, head);
        leave_bed(shared, head);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_plant_their_crops_and_crops_know_when_they_are_grown() {
        assert_eq!(crop_of("wheat_seeds"), Some("wheat"));
        assert_eq!(crop_of("potato"), Some("potatoes"));
        assert_eq!(crop_of("stone"), None);
    }

    #[test]
    fn a_bed_sets_spawn_at_its_head_whichever_half_is_clicked() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        // A bed facing north: foot at (0, -60, 0), head at (0, -60, -1).
        shared.edit_block((0, -60, 0), blocks.parse_state("red_bed[facing=north,part=foot]").unwrap()).unwrap();
        shared.edit_block((0, -60, -1), blocks.parse_state("red_bed[facing=north,part=head]").unwrap()).unwrap();
        let slot = shared.players.reserve(uuid::Uuid::from_u128(7), "Sleeper", 99).unwrap();
        sleep(&shared, &slot, (0, -60, 0));
        assert_eq!(slot.bed(), Some((0.5, -59.4, -0.5)), "clicking the foot sets spawn on the head");
        sleep(&shared, &slot, (0, -60, -1));
        assert_eq!(slot.bed(), Some((0.5, -59.4, -0.5)), "clicking the head agrees");
        std::mem::forget(slot);
    }

    /// A bed is free again however its sleeper leaves it, and they do not sleep on without it.
    #[test]
    fn a_bed_is_free_once_its_sleeper_is_out_of_it() {
        let shared = crate::script::tests::flat(None);
        let blocks = shared.world.blocks();
        let (foot, head) = ((0, -60, 0), (0, -60, -1));
        let make = || {
            for (pos, part) in [(foot, "foot"), (head, "head")] {
                shared.edit_unseen(&[(pos, blocks.parse_state(&format!("red_bed[facing=north,part={part}]")).unwrap())]);
            }
        };
        let taken = || shared.world.block_at(0, -60, -1).and_then(|s| blocks.property(s, "occupied")) == Some("true");
        shared.set_day_time(14_000);
        let join = || {
            let slot = shared.players.reserve(uuid::Uuid::from_u128(7), "Sleeper", 99).unwrap();
            let _ = slot.announce();
            slot
        };
        for way in ["hurt", "moved", "elsewhere", "left"] {
            make();
            let slot = join();
            slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 1.5)), rotation: None, on_ground: true });
            sleep(&shared, &slot, foot);
            see_beds(&shared);
            assert!(slot.sleeping().is_some() && taken(), "{way}: in bed");
            see_beds(&shared);
            assert!(taken());
            let slot = match way {
                "hurt" => shared.players.wake(slot.uuid()).then_some(slot),
                "moved" => shared.players.teleport("Sleeper", (9.0, -60.0, 9.0)).map(|_| slot),
                "elsewhere" => {
                    slot.change_dim(1, (0.0, 70.0, 0.0), (0.0, 0.0));
                    Some(slot)
                }
                _ => {
                    drop(slot);
                    None
                }
            };
            assert!(slot.as_ref().is_none_or(|s| s.sleeping().is_none()), "{way}: up");
            see_beds(&shared);
            assert!(!taken(), "{way}: free");
            drop(slot);
        }
        // The bed is taken from under them.
        make();
        let slot = join();
        slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((0.5, -60.0, 1.5)), rotation: None, on_ground: true });
        sleep(&shared, &slot, foot);
        see_beds(&shared);
        shared.edit_unseen(&[(head, 0), (foot, 0)]);
        see_beds(&shared);
        assert!(slot.sleeping().is_none());
    }

    #[test]
    fn trampled_farmland_lifts_whoever_stands_on_it() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let field = (3, -61, 3);
        shared.edit_block(field, blocks.state_of("farmland").unwrap()).unwrap();
        shared.edit_block((3, -60, 3), blocks.state_of("wheat").unwrap()).unwrap();
        let on_it = (3.5, -60.0625, 3.5);
        shared.players.teleport(&shared.players.names()[0], on_it).unwrap();
        shared.mobs.summon(&shared, "pig", on_it);
        let mut told = shared.players.subscribe();
        trample(&shared, (3, -61, 3));
        assert_eq!(shared.world.block_at(3, -61, 3).map(|s| blocks.name_of(s)), Some("dirt"));
        assert_eq!(shared.world.block_at(3, -60, 3), Some(0), "the crop came loose");
        // Lifted, and told so before they hear of the higher block.
        let name = shared.players.names()[0].clone();
        assert_eq!(shared.players.position_of(&name).unwrap().1.1, -60.0);
        let up = frame(&titan_protocol::packets::play::NudgePlayer { teleport_id: 901, up: 0.0625 });
        let dirt = frame(&titan_protocol::packets::play::BlockUpdate { pos: field, state: i32::from(blocks.state_of("dirt").unwrap()) });
        let mut heard = Vec::new();
        while let Ok(m) = told.try_recv() {
            heard.push(m.frame);
        }
        let place = |f: &crate::players::Frame| heard.iter().position(|h| h == f);
        assert!(place(&up).unwrap() < place(&dirt).unwrap());
        // Creatures come up on the next tick, and stay up.
        for t in 1..=20 {
            shared.mobs.tick(&shared, t);
        }
        assert!(shared.mobs.positions().iter().all(|p| p.1 >= -60.0), "{:?}", shared.mobs.positions());
    }

    #[test]
    fn a_cauldron_puts_out_what_burns_and_lava_in_one_burns() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let blocks = shared.world.blocks();
        let put = |pos: Pos, what: &str| shared.edit_block(pos, blocks.parse_state(what).unwrap()).unwrap();
        let is = |pos: Pos| blocks.describe(shared.world.block_at(pos.0, pos.1, pos.2).unwrap());
        put((3, -60, 3), "powder_snow_cauldron[level=3]");
        douse(&shared, (3, -60, 3));
        assert!(is((3, -60, 3)).contains("water_cauldron") && is((3, -60, 3)).contains("level=2"));
        douse(&shared, (3, -60, 3));
        douse(&shared, (3, -60, 3));
        assert_eq!(blocks.name_of(shared.world.block_at(3, -60, 3).unwrap()), "cauldron");
        put((6, -60, 6), "lava_cauldron");
        let bird = shared.mobs.summon_with(&shared, "chicken", (6.5, -59.74, 6.5), None).unwrap();
        for t in 1..=60 {
            shared.mobs.tick(&shared, t);
        }
        assert!(!shared.mobs.alive(bird));
    }
}
