//! Farming: tilling soil, planting, crops that grow, bone meal, and beds.

use titan_protocol::packets::play::{LevelEvent, SystemChat, UseItemOn};

use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

type Pos = (i32, i32, i32);

/// The crop a seed item plants.
fn crop_of(item: &str) -> Option<&'static str> {
    match item {
        "wheat_seeds" => Some("wheat"),
        "carrot" => Some("carrots"),
        "potato" => Some("potatoes"),
        "beetroot_seeds" => Some("beetroots"),
        _ => None,
    }
}

/// The last growth stage of a crop block, if it is one.
pub fn full_age(block: &str) -> Option<u32> {
    match block {
        "wheat" | "carrots" | "potatoes" => Some(7),
        "beetroots" => Some(3),
        _ => None,
    }
}

fn play(shared: &Shared, name: &str, pos: Pos) {
    if let Some(sound) = crate::sounds::id(name) {
        let at = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5);
        shared.players.broadcast(frame(&titan_protocol::packets::play::Sound { sound, source: titan_protocol::packets::play::sound_source::BLOCKS, pos: at, volume: 1.0, pitch: 1.0 }));
    }
}

/// A small number that differs every time, for chances.
fn roll(shared: &Shared, pos: Pos, salt: u64) -> u64 {
    let mut x = (shared.world_ticks() as u64) ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((pos.0 as u64) << 40) ^ ((pos.1 as u64) << 20) ^ (pos.2 as u64);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x
}

/// Whether there is water within four blocks of farmland at `pos` (level with it or one above).
pub fn water_near(shared: &Shared, pos: Pos) -> bool {
    let blocks = shared.world.blocks();
    (-4..=4).any(|dx| (-4..=4).any(|dz| (0..=1).any(|dy| shared.world.block_at(pos.0 + dx, pos.1 + dy, pos.2 + dz).is_some_and(|s| blocks.fluid_of(s).is_some_and(|f| f.0 == crate::fluid::Fluid::Water)))))
}

/// Moves a crop on by `stages` (not past fully grown). True if it grew.
fn grow(shared: &Shared, pos: Pos, stages: u32) -> bool {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let Some(full) = full_age(blocks.name_of(state)) else { return false };
    let age: u32 = blocks.property(state, "age").and_then(|a| a.parse().ok()).unwrap_or(0);
    if age >= full {
        return false;
    }
    let next = (age + stages).min(full).to_string();
    shared.edit_block(pos, blocks.changed(state, &[("age", &next)])).is_ok()
}

/// The chance something put in a composter raises its level (`ComposterBlock.COMPOSTABLES`).
fn compost_chance(item: &str) -> Option<f64> {
    Some(match item {
        n if n.ends_with("_seeds") || n.ends_with("_leaves") || n.ends_with("_sapling") || n.ends_with("propagule") => 0.3,
        "short_grass" | "kelp" | "dried_kelp" | "sweet_berries" | "glow_berries" | "hanging_roots" | "mangrove_roots" | "moss_carpet" | "pink_petals" | "small_dripleaf" | "seagrass" | "leaf_litter" | "short_dry_grass" => 0.3,
        "cactus" | "dried_kelp_block" | "melon_slice" | "sugar_cane" | "tall_grass" | "vine" | "nether_sprouts" | "twisting_vines" | "weeping_vines" | "glow_lichen" | "tall_dry_grass" => 0.5,
        "apple" | "beetroot" | "carrot" | "cocoa_beans" | "potato" | "wheat" | "fern" | "large_fern" | "lily_pad" | "melon" | "pumpkin" | "carved_pumpkin" | "sea_pickle" | "spore_blossom" | "moss_block" | "big_dripleaf" | "brown_mushroom" | "red_mushroom" | "nether_wart" | "crimson_fungus" | "warped_fungus" | "crimson_roots" | "warped_roots" | "shroomlight" | "mushroom_stem" | "azalea" | "torchflower" | "pitcher_plant" => 0.65,
        n if crate::farming::flower(n) => 0.65,
        "baked_potato" | "bread" | "cookie" | "hay_block" | "brown_mushroom_block" | "red_mushroom_block" | "nether_wart_block" | "warped_wart_block" | "flowering_azalea" => 0.85,
        "cake" | "pumpkin_pie" => 1.0,
        _ => return None,
    })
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
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack: left }));
        }
    };
    // Swaps the held item for another (a bucket for a full one, a bottle for a potion).
    let swap = |into: Vec<u8>| {
        if creative {
            return;
        }
        let left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
        if crate::container::item_of(&left).is_none() {
            slot.record_stack(36 + i16::from(slot.selected_hotbar()), &into);
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack: into }));
        } else {
            shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack: left }));
            if !slot.give(&into) {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), slot.position(), into);
            }
        }
    };
    let stack = |name: &str| crate::drops::item_named(name).map(|i| crate::drops::stack_of(i, 1));
    match name {
        "composter" => {
            let level = int("level");
            if level == 8 {
                // Ready: out comes bone meal.
                if let Some(meal) = stack("bone_meal") {
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 1.1, f64::from(click.pos.2) + 0.5), meal);
                }
                set(blocks.changed(state, &[("level", "0")]));
                play(shared, "block.composter.empty", click.pos);
                return Some(true);
            }
            let chance = compost_chance(held)?;
            if level >= 7 {
                return Some(true);
            }
            use_up();
            let rose = roll(shared, click.pos, shared.world_ticks() as u64) % 1000 < (chance * 1000.0) as u64;
            if rose {
                // A seventh level fills to ready at once.
                let next = if level + 1 >= 7 { 8 } else { level + 1 };
                set(blocks.changed(state, &[("level", &next.to_string())]));
            }
            play(shared, if rose { "block.composter.fill_success" } else { "block.composter.fill" }, click.pos);
            shared.players.broadcast(frame(&LevelEvent { event: 1500, pos: click.pos, data: i32::from(rose) }));
            Some(true)
        }
        "cauldron" | "water_cauldron" | "lava_cauldron" | "powder_snow_cauldron" => {
            let level = if name == "water_cauldron" { int("level") } else { 0 };
            match (name, held) {
                ("cauldron", "water_bucket") => {
                    set(blocks.parse_state("water_cauldron[level=3]").ok()?);
                    swap(stack("bucket")?);
                    play(shared, "item.bucket.empty", click.pos);
                }
                ("cauldron", "lava_bucket") => {
                    set(blocks.state_of("lava_cauldron")?);
                    swap(stack("bucket")?);
                    play(shared, "item.bucket.empty_lava", click.pos);
                }
                ("cauldron", "powder_snow_bucket") => {
                    set(blocks.parse_state("powder_snow_cauldron[level=3]").ok()?);
                    swap(stack("bucket")?);
                }
                ("water_cauldron", "bucket") if level == 3 => {
                    set(blocks.state_of("cauldron")?);
                    swap(stack("water_bucket")?);
                    play(shared, "item.bucket.fill", click.pos);
                }
                ("lava_cauldron", "bucket") => {
                    set(blocks.state_of("cauldron")?);
                    swap(stack("lava_bucket")?);
                    play(shared, "item.bucket.fill_lava", click.pos);
                }
                ("water_cauldron", "glass_bottle") => {
                    set(if level <= 1 { blocks.state_of("cauldron")? } else { blocks.changed(state, &[("level", &(level - 1).to_string())]) });
                    swap(crate::effects::potion_stack("potion", "water", 1)?);
                    play(shared, "item.bottle.fill", click.pos);
                }
                ("cauldron" | "water_cauldron", "potion") if level < 3 && crate::effects::potion_of(&slot.held_stack().to_raw()).is_some_and(|(_, p)| crate::effects::POTIONS.get(p as usize).is_some_and(|p| p.0 == "water")) => {
                    set(blocks.parse_state(&format!("water_cauldron[level={}]", level + 1)).ok()?);
                    swap(stack("glass_bottle")?);
                    play(shared, "item.bottle.empty", click.pos);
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
            if charges > 0 && shared.like() != 1 {
                set(0);
                let at = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1) + 0.5, f64::from(click.pos.2) + 0.5);
                crate::explosion::explode(shared, at, 5.0, crate::explosion::By::Block);
                return Some(true);
            }
            // In the nether it is where they come back to.
            if charges > 0 {
                let at = (f64::from(click.pos.0) + 0.5, f64::from(click.pos.1), f64::from(click.pos.2) + 0.5);
                let already = slot.bed_dim() == shared.dim && !slot.spawn_forced() && slot.bed().is_some_and(|b| (b.0.floor(), b.1.floor(), b.2.floor()) == (at.0.floor(), at.1, at.2.floor()));
                if !already {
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

/// Using the held item on a block: a hoe tills, seeds are planted, bone meal
/// feeds a crop, a bed is slept in. True if the click was used up.
pub fn use_on(shared: &Shared, slot: &PlayerSlot<'_>, click: &UseItemOn) -> bool {
    let blocks = shared.world.blocks();
    let (x, y, z) = click.pos;
    let Some(state) = shared.world.block_at(x, y, z) else { return false };
    let name = blocks.name_of(state);
    if name.ends_with("_bed") {
        sleep(shared, slot, click.pos);
        return true;
    }
    let Some(held) = slot.held_item().and_then(crate::drops::item_name) else { return false };
    if crate::explosion::ignite(shared, held, click.pos) {
        if slot.spends() {
            crate::building::wear_held_tool(shared, slot, |_| 1);
        }
        return true;
    }
    if crate::portal::insert_eye(shared, held, click.pos) {
        if slot.spends() {
            let stack = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
            shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack }));
        }
        return true;
    }
    if crate::fire::ignite(shared, held, click.pos, click.face) {
        if slot.spends() {
            crate::building::wear_held_tool(shared, slot, |_| 1);
        }
        return true;
    }
    let above = (x, y + 1, z);
    let air_above = shared.world.block_at(above.0, above.1, above.2).is_some_and(|s| blocks.is_air(s));
    // An axe strips a log or wood, scrapes a step of rust off copper, or takes its wax off.
    if held.ends_with("_axe") {
        let stripped = if name.starts_with("waxed_") {
            Some((name.trim_start_matches("waxed_").to_owned(), "item.axe.wax_off", 3004))
        } else if let Some(rest) = name.strip_prefix("exposed_") {
            Some((rest.to_owned(), "item.axe.scrape", 3005))
        } else if let Some(rest) = name.strip_prefix("weathered_") {
            Some((format!("exposed_{rest}"), "item.axe.scrape", 3005))
        } else if let Some(rest) = name.strip_prefix("oxidized_") {
            Some((format!("weathered_{rest}"), "item.axe.scrape", 3005))
        } else if !name.starts_with("stripped_") && (name.ends_with("_log") || name.ends_with("_wood") || name.ends_with("_stem") || name.ends_with("_hyphae") || name == "bamboo_block") {
            Some((format!("stripped_{name}"), "item.axe.strip", 0))
        } else {
            None
        };
        if let Some((into, sound, event)) = stripped {
            if let Some(new) = blocks.state_of(&into) {
                // Its other properties (which way a log lies, the shape of a copper stair) stay.
                let mut state_new = new;
                if let Some(def) = blocks.def_of(state) {
                    for property in def.properties() {
                        if let Some(value) = def.get(state, property) {
                            state_new = blocks.changed(state_new, &[(property, value)]);
                        }
                    }
                }
                if shared.edit_block(click.pos, state_new).is_ok() {
                    play(shared, sound, click.pos);
                    if event != 0 {
                        shared.players.broadcast(frame(&LevelEvent { event, pos: click.pos, data: 0 }));
                    }
                    if slot.spends() {
                        crate::building::wear_held_tool(shared, slot, |_| 1);
                    }
                }
                return true;
            }
        }
    }
    // A shovel flattens grass and dirt into a path.
    if held.ends_with("_shovel") && click.face != 0 && air_above && matches!(name, "grass_block" | "dirt" | "podzol" | "coarse_dirt" | "mycelium" | "rooted_dirt") {
        if let Some(path) = blocks.state_of("dirt_path") {
            if shared.edit_block(click.pos, path).is_ok() {
                play(shared, "item.shovel.flatten", click.pos);
                if slot.spends() {
                    crate::building::wear_held_tool(shared, slot, |_| 1);
                }
            }
            return true;
        }
    }
    if let Some(done) = use_on_vessel(shared, slot, click, state, name, held) {
        return done;
    }
    // A full nest or hive gives three honeycomb to shears and a honey bottle to a glass bottle;
    // its bees go for whoever took it, unless a campfire smokes them out below.
    if matches!(name, "bee_nest" | "beehive") && blocks.property(state, "honey_level") == Some("5") && matches!(held, "shears" | "glass_bottle") {
        let _ = shared.edit_block(click.pos, blocks.changed(state, &[("honey_level", "0")]));
        if held == "shears" {
            if let Some(comb) = crate::drops::item_named("honeycomb") {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), (f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5), crate::drops::stack_of(comb, 3));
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
                    shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack: honey }));
                } else {
                    shared.players.send_to(slot.entity_id(), crate::players::frame(&titan_protocol::packets::play::SetPlayerInventory { slot: i32::from(slot.selected_hotbar()), stack: left }));
                    if !slot.give(&honey) {
                        shared.drops.spawn(&shared.players, shared.next_entity_id(), slot.position(), honey);
                    }
                }
            }
        }
        let smoked = (1..=5).any(|d| shared.world.block_at(x, y - d, z).is_some_and(|s| blocks.name_of(s).ends_with("campfire") && blocks.property(s, "lit") == Some("true")));
        if !smoked && slot.game_mode() != 1 {
            shared.mobs.anger_hive(shared, click.pos, slot.position());
        }
        return true;
    }
    // Shears carve a face into a pumpkin, and four seeds fall out.
    if held == "shears" && name == "pumpkin" && click.face >= 2 {
        let facing = ["down", "up", "north", "south", "west", "east"][usize::from(click.face)];
        if let Ok(carved) = blocks.parse_state(&format!("carved_pumpkin[facing={facing}]")) {
            if shared.edit_block(click.pos, carved).is_ok() {
                play(shared, "block.pumpkin.carve", click.pos);
                if let Some(seeds) = crate::drops::item_named("pumpkin_seeds") {
                    let face = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][usize::from(click.face)];
                    let at = (f64::from(x) + 0.5 + f64::from(face.0) * 0.65, f64::from(y) + 0.1, f64::from(z) + 0.5 + f64::from(face.2) * 0.65);
                    shared.drops.spawn(&shared.players, shared.next_entity_id(), at, crate::drops::stack_of(seeds, 4));
                }
                if slot.spends() {
                    crate::building::wear_held_tool(shared, slot, |_| 1);
                }
            }
            return true;
        }
    }
    if held.ends_with("_hoe") && click.face != 0 && air_above {
        let tilled = match name {
            "dirt" | "grass_block" | "dirt_path" => blocks.state_of("farmland").map(|farmland| {
                // Soil near water is wet from the start.
                blocks.changed(farmland, &[("moisture", if water_near(shared, click.pos) { "7" } else { "0" })])
            }),
            "coarse_dirt" | "rooted_dirt" => blocks.state_of("dirt"),
            _ => None,
        };
        if let Some(tilled) = tilled {
            if shared.edit_block(click.pos, tilled).is_ok() {
                play(shared, "item.hoe.till", click.pos);
                if slot.spends() {
                    crate::building::wear_held_tool(shared, slot, |_| 1);
                }
            }
            return true;
        }
    }
    if let Some(crop) = crop_of(held) {
        if name == "farmland" && click.face == 1 && air_above {
            if let Some(planted) = blocks.state_of(crop) {
                if shared.edit_block(above, planted).is_ok() {
                    shared.world.entities().add_crop(above);
                    play(shared, "item.crop.plant", above);
                    if slot.spends() {
                        let _ = slot.use_one(slot.selected_hotbar());
                    }
                }
            }
            return true;
        }
    }
    if held == "bone_meal" && name.ends_with("_sapling") {
        // Bone meal moves a sapling on a little under half the time.
        if roll(shared, click.pos, 11) % 100 < 45 {
            crate::nature::advance_sapling(shared, click.pos);
        }
        shared.players.broadcast(frame(&LevelEvent { event: 1505, pos: click.pos, data: 15 }));
        if slot.spends() {
            let _ = slot.use_one(slot.selected_hotbar());
        }
        return true;
    }
    if held == "bone_meal" && full_age(name).is_some() {
        if grow(shared, click.pos, 2 + (roll(shared, click.pos, 7) % 4) as u32) {
            shared.players.broadcast(frame(&LevelEvent { event: 1505, pos: click.pos, data: 15 }));
            if slot.spends() {
                let _ = slot.use_one(slot.selected_hotbar());
            }
        }
        return true;
    }
    false
}

/// Bone meal from a dispenser: grows the crop or sapling at `pos`. Returns
/// whether it did anything.
pub fn bone_meal_at(shared: &Shared, pos: Pos) -> bool {
    let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { return false };
    let name = shared.world.blocks().name_of(state);
    let grew = if name.ends_with("_sapling") {
        if roll(shared, pos, 11) % 100 < 45 {
            crate::nature::advance_sapling(shared, pos);
        }
        true
    } else {
        full_age(name).is_some() && grow(shared, pos, 2 + (roll(shared, pos, 7) % 4) as u32)
    };
    if grew {
        shared.players.broadcast(frame(&LevelEvent { event: 1505, pos, data: 15 }));
    }
    grew
}

/// Farmland landed on hard turns back to dirt; the crop on it breaks off.
pub fn trample(shared: &Shared, feet: Pos) {
    let blocks = shared.world.blocks();
    let Some(pos) = [feet, (feet.0, feet.1 - 1, feet.2)].into_iter().find(|p| shared.world.block_at(p.0, p.1, p.2).is_some_and(|s| blocks.name_of(s) == "farmland")) else { return };
    let above = (pos.0, pos.1 + 1, pos.2);
    if let Some(crop) = shared.world.block_at(above.0, above.1, above.2).filter(|s| full_age(blocks.name_of(*s)).is_some()) {
        if shared.edit_block(above, 0).is_ok() {
            crate::building::let_fall(shared, above, crop);
        }
    }
    if let Some(dirt) = blocks.state_of("dirt") {
        let _ = shared.edit_block(pos, dirt);
    }
}

/// Sleeping: the bed becomes where the player comes back to, and at night
/// the night is skipped.
fn sleep(shared: &Shared, slot: &PlayerSlot<'_>, bed: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(bed.0, bed.1, bed.2) else { return };
    // The head of the bed, whichever half was clicked.
    let facing = blocks.property(state, "facing").unwrap_or("north");
    let step = match facing { "north" => (0, -1), "south" => (0, 1), "east" => (1, 0), _ => (-1, 0) };
    let head = if blocks.property(state, "part") == Some("foot") { (bed.0 + step.0, bed.1, bed.2 + step.1) } else { bed };
    let foot = (head.0 - step.0, head.1, head.2 - step.1);
    // No bed is safe where there is no day (the nether, the end, and worlds like them).
    if shared.like() != 0 {
        for part in [foot, head] {
            let _ = shared.edit_block(part, 0);
        }
        let at = (f64::from(head.0) + 0.5, f64::from(head.1) + 0.5, f64::from(head.2) + 0.5);
        crate::explosion::explode(shared, at, 5.0, crate::explosion::By::Block);
        return;
    }
    slot.set_bed(Some((f64::from(bed.0) + 0.5, f64::from(bed.1) + 0.6, f64::from(bed.2) + 0.5)), shared.dim);
    if slot.sleeping().is_some() {
        return;
    }
    let time = shared.day_time();
    let night = (12_542..23_460).contains(&time) || shared.weather() == 2;
    if !night || shared.dim != 0 {
        shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(crate::lang::tr("bed_not_night"))));
        return;
    }
    if shared.world.block_at(head.0, head.1, head.2).is_some_and(|s| blocks.property(s, "occupied") == Some("true")) {
        shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(crate::lang::tr("bed_occupied"))));
        return;
    }
    set_occupied(shared, &[head, foot], true);
    slot.set_sleeping(Some(head));
    shared.statistics.add(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::SLEEP_IN_BED, 1);
    shared.statistics.set(slot.uuid(), crate::statistics::kind::CUSTOM, crate::statistics::custom::TIME_SINCE_REST, 0);
    crate::advancements::award(shared, slot.uuid(), "slept_in_bed", &crate::advancements::Event::default());
    shared.players.send_to(slot.entity_id(), frame(&SystemChat::styled(crate::lang::tr("bed_spawn_set"))));
}

fn set_occupied(shared: &Shared, parts: &[Pos], occupied: bool) {
    let blocks = shared.world.blocks();
    for &p in parts {
        if let Some(s) = shared.world.block_at(p.0, p.1, p.2).filter(|s| blocks.name_of(*s).ends_with("_bed")) {
            let _ = shared.edit_block(p, blocks.changed(s, &[("occupied", if occupied { "true" } else { "false" })]));
        }
    }
}

/// The bed at `head` (its head half) is slept in now (by a villager).
pub fn take_bed(shared: &Shared, head: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(head.0, head.1, head.2) else { return };
    let step = match blocks.property(state, "facing").unwrap_or("north") { "north" => (0, -1), "south" => (0, 1), "east" => (1, 0), _ => (-1, 0) };
    set_occupied(shared, &[head, (head.0 - step.0, head.1, head.2 - step.1)], true);
}

/// The bed at `head` (its head half) is no longer slept in.
pub fn leave_bed(shared: &Shared, head: Pos) {
    let blocks = shared.world.blocks();
    let Some(state) = shared.world.block_at(head.0, head.1, head.2) else { return };
    let step = match blocks.property(state, "facing").unwrap_or("north") { "north" => (0, -1), "south" => (0, 1), "east" => (1, 0), _ => (-1, 0) };
    set_occupied(shared, &[head, (head.0 - step.0, head.1, head.2 - step.1)], false);
}

/// Once a second in the overworld: when enough players have slept a while
/// (the players_sleeping_percentage rule), morning comes, the weather clears
/// and everyone gets up.
pub fn pass_night(shared: &Shared) {
    if shared.dim != 0 {
        return;
    }
    let (slept, total) = shared.players.sleepers();
    if slept == 0 {
        return;
    }
    let percent = shared.rules.number(crate::gamerules::rule::SLEEPING_PERCENTAGE).max(0) as usize;
    let needed = (total * percent).div_ceil(100).max(1);
    if slept < needed {
        return;
    }
    shared.set_day_time(0);
    if shared.raining() && shared.rules.on(crate::gamerules::rule::ADVANCE_WEATHER) {
        shared.skies.reset();
    }
    for (_, head) in shared.players.wake_all() {
        leave_bed(shared, head);
    }
}

/// Once a second: each planted crop has a small chance to grow a stage.
pub fn tick(shared: &Shared) {
    let crops = shared.world.entities().crops();
    for (i, pos) in crops.into_iter().enumerate() {
        if !shared.world.is_resident(pos.0 >> 4, pos.2 >> 4) {
            continue;
        }
        let Some(state) = shared.world.block_at(pos.0, pos.1, pos.2) else { continue };
        let name = shared.world.blocks().name_of(state);
        let Some(full) = full_age(name) else {
            shared.world.entities().remove_crop(pos);
            continue;
        };
        // About one stage every minute and a half; beetroots have fewer stages, so they take longer over each.
        // Faster or slower with the random_tick_speed rule (3 is the game's own), and not at all at 0.
        let speed = shared.rules.number(crate::gamerules::rule::RANDOM_TICK_SPEED).max(0) as u64;
        if speed == 0 {
            return;
        }
        let chance = (if full == 3 { 200 } else { 90 } * 3 / speed).max(1);
        if roll(shared, pos, i as u64) % chance == 0 && !grow(shared, pos, 1) {
            // Fully grown: nothing more to do until it is replanted.
            shared.world.entities().remove_crop(pos);
        }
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
        assert_eq!((full_age("wheat"), full_age("beetroots"), full_age("dirt")), (Some(7), Some(3), None));
    }
}
