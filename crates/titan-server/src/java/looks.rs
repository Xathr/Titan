//! What plugins ask of entities, blocks that hold things, and the game's commands: all of it goes by
//! what `/data`, `/item` and the rest already know, so what a plugin sees is what those do.

use std::sync::Arc;

use uuid::Uuid;

use crate::nbt::Tag;
use crate::players::frame;
use crate::script::data::{being_nbt, block_nbt};
use crate::script::select::{self, Being, Who};
use crate::script::{Source, deeds, snbt};
use crate::state::Shared;

/// What the server's own plugins may ask, out of all there is: the rest is between Java and us.
pub const OPEN: &[&str] = &[
    "run", "being", "beings", "select", "look", "look_block", "slots", "put", "give", "shove", "vital", "hold", "open", "pace", "show_block", "drops", "powered", "cooldown", "recipe", "no_recipe",
    "recipes", "recipe_of", "statistic", "keep_chunk", "slot", "carried", "item_is", "item_text", "enchantment", "enchants", "properties", "skin", "gone", "explode", "ray", "height", "border", "hide",
    "unhide", "skies", "holders", "loaded", "list_name", "own_border", "craft", "own_time", "own_weather", "douse", "book", "entity_id", "address", "more", "fell", "block_is", "stop_sound", "effect",
    "events", "push", "alive", "tps", "ticks", "mspt", "seed", "spawn", "difficulty", "rule", "weather", "day_time", "full_time", "light", "biome", "chunks", "tab", "payload",
];

/// The answer, or `None` for something that is not asked here.
pub(super) fn asked(s: &Arc<Shared>, what: &str, a: &str, b: &str) -> Option<String> {
    Some(match what {
        // A command, run by the server in a dimension: whether it worked, its number, and what it said.
        "run" => {
            let shared = s.dimension(a.parse::<u8>().unwrap_or(0).min(2));
            let src = Source::server(&shared, "Server");
            let out = crate::script::run(&src, b);
            let value = out.runs.iter().map(|r| r.1).fold(0, i32::saturating_add);
            format!("{} {value}\n{}", u8::from(out.successes() > 0), out.lines.join("\n"))
        }
        "being" => being(s, a).map(|b| told(&b)).unwrap_or_default(),
        // Everything in a dimension but its players; or only what touches a box, "x y z" and how far each way.
        "beings" => {
            let n: Vec<f64> = b.split(' ').filter_map(|w| w.parse().ok()).collect();
            let near = |b: &Being| {
                let &[x, y, z, dx, dy, dz] = n.as_slice() else { return true };
                let (wide, tall) = (b.size.0 / 2.0, b.size.1);
                (b.pos.0 - x).abs() <= dx + wide && b.pos.1 <= y + dy && b.pos.1 + tall >= y - dy && (b.pos.2 - z).abs() <= dz + wide
            };
            select::others(&s.dimension(a.parse::<u8>().unwrap_or(0).min(2)), None).iter().filter(|b| near(b)).map(|b| told(b) + "\n").collect()
        }
        // Who a selector (`@e[type=cow]`) finds, as the server or as somebody.
        "select" => {
            let mut src = Source::server(s, "Server");
            if let Some(b) = being(s, b) {
                src.shared = s.dimension(b.dim);
                (src.pos, src.rot, src.being) = (b.pos, b.rot, Some(b));
            }
            match crate::script::beings(&src, &mut snbt::Reader::new(a)) {
                Ok(found) => found.iter().map(|b| told(b) + "\n").collect(),
                Err(why) => why,
            }
        }
        "look" => seen(&being_nbt(&Source::server(s, "Server"), &being(s, a)?)?, b),
        "look_block" => {
            let (world, at) = place(s, a)?;
            seen(&block_nbt(&world, at)?, b)
        }
        // What is in the slots of an entity, or of a block: "slot stack" a line.
        "slots" => {
            let line = |(slot, stack): (usize, Vec<u8>)| Some(format!("{slot} {}\n", stack_text(&stack)?));
            match being(s, a) {
                Some(b) => {
                    let mut all: Vec<_> = deeds::stacks_of(&Source::server(s, "Server"), &b).into_iter().collect();
                    all.sort_by_key(|one| one.0);
                    all.into_iter().filter_map(line).collect()
                }
                None => {
                    let (world, at) = place(s, a)?;
                    deeds::block_stacks(&Source::server(&world, "Server"), at).ok()?.into_iter().enumerate().filter_map(line).collect()
                }
            }
        }
        // Something put in one slot, or taken out of it ("5 " alone).
        "put" => {
            let (slot, stack) = b.split_once(' ')?;
            let (slot, stack) = (slot.parse().ok()?, stack_of(stack));
            let done = match being(s, a) {
                Some(b) => deeds::put_stack(&Source::server(s, "Server"), &b, slot, &stack),
                None => {
                    let (world, at) = place(s, a)?;
                    deeds::put_block_stack(&Source::server(&world, "Server"), at, slot, &stack)
                }
            };
            u8::from(done).to_string()
        }
        // The window a player has open, what lies in its grid and on the cursor (first), and
        // something put there.
        "window" => crate::windows::asked(uuid::Uuid::parse_str(a).ok()?)?,
        "window_in" => crate::windows::inside(uuid::Uuid::parse_str(a).ok()?)?.iter().map(|s| stack_text(s).unwrap_or_default() + "\n").collect(),
        "window_put" => {
            let (slot, stack) = b.split_once(' ')?;
            crate::windows::put(uuid::Uuid::parse_str(a).ok()?, slot.parse().ok()?, stack_of(stack));
            String::new()
        }
        // The same for one a plugin opens, by its number: "token slot item".
        "window_early" => {
            let mut w = b.splitn(3, ' ');
            crate::windows::put_early(uuid::Uuid::parse_str(a).ok()?, w.next()?.parse().ok()?, w.next()?.parse().ok()?, stack_of(w.next()?));
            String::new()
        }
        "window_data" => {
            let n: Vec<i64> = b.split(' ').filter_map(|w| w.parse().ok()).collect();
            let &[token, property, value] = n.as_slice() else { return None };
            crate::windows::set_data(uuid::Uuid::parse_str(a).ok()?, token, property as i16, value as i16);
            String::new()
        }
        "window_title" => {
            s.players.order(s.players.uuid_of(a)?.0, crate::players::Order::Title(super::words_from(b)));
            String::new()
        }
        // What an enchantment goes by in packets.
        "enchantment_id" => crate::enchant::named(a)?.id.to_string(),
        "window_offers" => {
            s.players.order(s.players.uuid_of(a)?.0, crate::players::Order::Offers);
            String::new()
        }
        // "x y z token title kind" in tabs, the title as JSON ("" for the usual).
        "work" => {
            let w: Vec<&str> = b.split('\t').collect();
            let n = |i: usize| w.get(i).and_then(|v| v.parse::<i32>().ok());
            let title = Some(*w.get(4)?).filter(|t| !t.is_empty()).map(super::words_from);
            s.players.order(s.players.uuid_of(a)?.0, crate::players::Order::Work { token: w.get(3)?.parse().ok()?, kind: (*w.get(5)?).to_owned(), at: (n(0)?, n(1)?, n(2)?), title });
            String::new()
        }
        // What a plugin's trader offers ("" to let go of it), and how often each was taken.
        "shop" => {
            crate::windows::set_shop(a.parse().ok().filter(|id| *id < -1)?, crate::script::snbt::parse(b).ok().as_ref());
            String::new()
        }
        "shop_uses" => crate::windows::shop_uses(a.parse().ok()?).iter().map(ToString::to_string).collect::<Vec<_>>().join(" "),
        // How many of a stack there was no room for with a player.
        "give" => {
            let (uuid, _) = s.players.uuid_of(a)?;
            let stack = stack_of(b);
            s.players.take_in(uuid, &stack).unwrap_or(0).to_string()
        }
        "shove" => {
            let to: Vec<f64> = b.split(' ').filter_map(|w| w.parse().ok()).filter(|v: &f64| v.is_finite()).collect();
            s.players.launch(being(s, a).filter(|b| b.who == Who::Player)?.uuid, (*to.first()?, *to.get(1)?, *to.get(2)?));
            String::new()
        }
        // A player's health, food and the rest set: "health 12.5".
        "vital" => {
            use crate::players::{Order, Vital};
            let (which, to) = b.split_once(' ')?;
            let which = match which {
                "health" => Vital::Health,
                "food" => Vital::Food,
                "saturation" => Vital::Saturation,
                "exhaustion" => Vital::Exhaustion,
                "absorption" => Vital::Absorption,
                "air" => Vital::Air,
                _ => return None,
            };
            s.players.order(s.players.uuid_of(a)?.0, Order::Vital(which, to.parse().ok().filter(|v: &f32| v.is_finite())?));
            String::new()
        }
        "hold" => {
            s.players.order(s.players.uuid_of(a)?.0, crate::players::Order::Hold(b.parse().ok().filter(|n: &u8| *n < 9)?));
            String::new()
        }
        // A player shown the window of a kind of block: "x y z kind title", the title only for a
        // workstation, which opens wherever they are.
        "open" => {
            let w: Vec<&str> = b.splitn(5, ' ').collect();
            let n = |i: usize| w.get(i).and_then(|v| v.parse::<i32>().ok());
            let (kind, at) = ((*w.get(3)?).to_owned(), (n(0)?, n(1)?, n(2)?));
            let order = if kind == "crafting_table" || crate::container::bench_of(&kind).is_some() {
                let title = w.get(4).filter(|t| !t.is_empty()).map(|t| {
                    let mut out = Vec::new();
                    titan_protocol::text::write_styled_nbt(&mut out, t);
                    out
                });
                crate::players::Order::Work { token: crate::windows::ANYWHERE, kind, at, title }
            } else {
                crate::players::Order::Open(kind, at)
            };
            s.players.order(s.players.uuid_of(a)?.0, order);
            String::new()
        }
        // The usual is 1, of walking ("walk 0.5") and of flying.
        "pace" => {
            let (which, to) = b.split_once(' ')?;
            let to: f32 = to.parse().ok().filter(|v: &f32| v.is_finite())?;
            s.players.set_speed(a, (which == "walk").then_some(to), (which == "fly").then_some(to), None);
            String::new()
        }
        // What one player's game is shown to be at a block, whatever is there: "x y z", and the block ("" for what is there).
        "show_block" => {
            let (id, _) = s.players.entity_of(a)?;
            let (at, block) = b.split_once('|')?;
            let n: Vec<i32> = at.split(' ').filter_map(|w| w.parse().ok()).collect();
            let &[x, y, z] = n.as_slice() else { return None };
            let state = if block.is_empty() { s.dimension(s.players.dim_of(s.players.uuid_of(a)?.0)).world.block_at(x, y, z)? } else { s.world.blocks().parse_state(block.trim_start_matches("minecraft:")).ok()? };
            s.players.send_to(id, frame(&titan_protocol::packets::play::BlockUpdate { pos: (x, y, z), state: i32::from(state) }));
            String::new()
        }
        // What a block drops: "dim x y z", broken with a stack ("" for a bare hand). A stack a line.
        "drops" => {
            let (world, at) = place(s, a)?;
            let state = world.world.block_at(at.0, at.1, at.2)?;
            let tool = crate::menu::Stack::from_raw(&stack_of(b));
            if !crate::mining::can_harvest(world.world.blocks().name_of(state), &tool) {
                return None;
            }
            crate::script::loot::block(&world, at, state, Some(&tool), block_nbt(&world, at), None).iter().filter_map(|s| Some(stack_text(s)? + "\n")).collect()
        }
        // Whether a block gets power.
        "powered" => {
            let (world, at) = place(s, a)?;
            u8::from(crate::redstone::fed(&world, at)).to_string()
        }
        // An item left alone for so many ticks, as an ender pearl is once thrown.
        "cooldown" => {
            let (item, ticks) = b.split_once(' ')?;
            let (id, _) = s.players.entity_of(a)?;
            s.players.send_to(id, frame(&titan_protocol::packets::play::Cooldown { group: item.to_owned(), ticks: ticks.parse().ok()? }));
            String::new()
        }
        // A recipe of a plugin's: its name, and how it goes and what it makes, a line each. True if it can be read.
        "recipe" => {
            let (json, made) = b.split_once('\n')?;
            u8::from(crate::crafting::plugin_recipe(a, &serde_json::from_str(json).ok()?, &crate::menu::Stack::from_raw(&stack_of(made)))).to_string()
        }
        "no_recipe" => u8::from(crate::crafting::drop_recipe(a)).to_string(),
        // The names of all recipes, or how one goes (see `recipe_text`).
        "recipes" => crate::crafting::table().list.iter().map(|r| format!("{}\n", r.id)).collect(),
        "recipe_of" => {
            let table = crate::crafting::table();
            recipe_text(&table.list[table.named(a)?])?
        }
        // A number of a player's statistics by its criterion's name ("minecraft.mined:minecraft.stone"), or set.
        "statistic" => {
            let uuid = Uuid::parse_str(a).ok().or_else(|| Some(s.players.uuid_of(a)?.0))?;
            match b.split_once(' ') {
                Some((name, to)) => {
                    let (kind, what) = crate::statistics::stat_named(name)?;
                    s.statistics.set(uuid, kind, what, to.parse().ok()?);
                    String::new()
                }
                None => s.statistics.named(uuid, b).unwrap_or(0).to_string(),
            }
        }
        // A chunk kept going for a plugin, or no longer: "dim x z", 1 or 0; whether it is, for "".
        "keep_chunk" => {
            let n: Vec<i32> = a.split(' ').filter_map(|w| w.parse().ok()).collect();
            let &[dim, x, z] = n.as_slice() else { return None };
            if !b.is_empty() {
                let src = Source::server(&s.dimension(dim.clamp(0, 2) as u8), "Server");
                crate::script::run(&src, &format!("forceload {} {} {}", if b == "1" { "add" } else { "remove" }, x * 16, z * 16));
            }
            u8::from(s.script.forced(dim.clamp(0, 2) as u8).contains(&(x, z))).to_string()
        }
        // One slot alone.
        "slot" => {
            let slot: usize = b.parse().ok()?;
            let stack = match being(s, a) {
                Some(b) => deeds::stacks_of(&Source::server(s, "Server"), &b).remove(&slot)?,
                None => {
                    let (world, at) = place(s, a)?;
                    deeds::block_stacks(&Source::server(&world, "Server"), at).ok()?.into_iter().nth(slot)?
                }
            };
            stack_text(&stack)?
        }
        // The same of a player, by the numbers plugins have for their slots (0 to 40).
        "carried" => stack_text(&s.players.slot_of(s.players.uuid_of(a)?.0, crate::players::window_key(b.parse().ok()?)?)?)?,
        // How many of an item go in a slot, the wear it takes, what it feeds, how long it burns.
        "item_is" => {
            let id = crate::drops::item_named(a.trim_start_matches("minecraft:"))?;
            let info = crate::iteminfo::food_of(id).map_or(0, |f| f.nutrition);
            format!("{} {} {info} {}", crate::iteminfo::max_stack(id), crate::iteminfo::durability(id).unwrap_or(0), crate::smelting::burn_time(id).unwrap_or(0))
        }
        // An item as `/give` has it, in full.
        "item_text" => stack_text(&deeds::item_stack(&mut snbt::Reader::new(a), 1).ok()?)?,
        // An enchantment's highest level, what it costs an anvil, how often it comes, and what it does not go with.
        "enchantment" => {
            let e = crate::enchant::named(a)?;
            let apart = crate::enchant::all().into_iter().filter_map(crate::enchant::get).filter(|o| o.id != e.id && !e.compatible(o)).map(|o| o.name.clone() + ",").collect::<String>();
            format!("{} {} {} {apart}", e.max_level, e.anvil_cost, e.weight)
        }
        // Whether an enchantment can go on an item.
        "enchants" => u8::from(crate::enchant::named(a)?.supports(crate::drops::item_named(b.trim_start_matches("minecraft:"))?)).to_string(),
        // What each property of a kind of block can be: "facing=north,south" a line.
        "properties" => {
            let states = crate::anvil::States::get();
            let state = states.default_of(a.trim_start_matches("minecraft:"))?;
            states.keys(state).map(|key| format!("{key}={}\n", states.values(state, key).unwrap_or_default().join(","))).collect()
        }
        // The skin a player came with: what it is, and who signed it.
        "skin" => {
            let skin = s.players.properties_of(s.players.uuid_of(a)?.0).iter().find(|p| p.name == "textures").map(|p| format!("{}\n{}", p.value, p.signature.as_deref().unwrap_or("")));
            skin.unwrap_or_default()
        }
        // What plugins keep for good, by a name of their own.
        "kept" => {
            let path = snbt::Path::read(&mut snbt::Reader::new(a)).ok()?;
            s.script.look_at_storage("titan:plugins", |all| path.get(all).first().map(snbt::print).unwrap_or_default())
        }
        // Something made in the world: "dim x y z kind", and its data. Who it is comes back.
        "make" => {
            let w: Vec<&str> = a.split(' ').collect();
            let shared = s.dimension(w.first()?.parse::<u8>().ok()?.min(2));
            let at = |i: usize| w.get(i).and_then(|w| w.parse::<f64>().ok()).filter(|v| v.is_finite());
            let nbt = if b.is_empty() { None } else { snbt::parse(b).ok() };
            let (kind, pos) = (w.get(4)?, (at(1)?, at(2)?, at(3)?));
            super::heard::because("CUSTOM", || deeds::make(&Source::server(&shared, "Server"), kind.trim_start_matches("minecraft:"), pos, nbt.as_ref())).map(|b| told(&b)).unwrap_or_default()
        }
        // Gone at once, leaving nothing.
        "gone" => {
            let b = being(s, a).filter(|b| b.who != Who::Player)?;
            let home = s.dimension(b.dim);
            match b.who {
                Who::Creature => {
                    home.mobs.despawn(&home, b.id);
                }
                Who::Prop => {
                    home.props.remove(&home, b.id);
                }
                Who::Thing => {
                    crate::things::dismiss(&home, b.id);
                }
                _ => {
                    s.script.drop_marker(b.uuid);
                }
            }
            "1".to_owned()
        }
        // An explosion: "dim x y z power", then whether it leaves fire and whether it breaks blocks.
        "explode" => {
            let w: Vec<f64> = a.split(' ').filter_map(|w| w.parse().ok()).filter(|v: &f64| v.is_finite()).collect();
            let &[dim, x, y, z, power] = w.as_slice() else { return None };
            let shared = s.dimension((dim as u8).min(2));
            let by = if b.ends_with('1') { crate::explosion::By::Block } else { crate::explosion::By::Air };
            crate::explosion::explode_lit(&shared, (x, y, z), power.clamp(0.0, 64.0) as f32, b.starts_with('1'), by, crate::explosion::Setter::Nobody, "");
            "1".to_owned()
        }
        // The first block met on a way: "dim x y z dx dy dz" and how far, then whether fluids count and
        // whether what can be walked through does not. The block, the side met and where: "x y z side px py pz".
        "ray" => {
            let n: Vec<f64> = a.split(' ').filter_map(|w| w.parse().ok()).filter(|v: &f64| v.is_finite()).collect();
            let &[dim, x, y, z, dx, dy, dz, far] = n.as_slice() else { return None };
            let (at, side, hit) = met(&s.dimension((dim as u8).min(2)), [x, y, z], [dx, dy, dz], far.clamp(0.0, 512.0), b.starts_with('1'), b.ends_with('1'))?;
            format!("{} {} {} {side} {} {} {}", at[0], at[1], at[2], hit[0], hit[1], hit[2])
        }
        // The height of the land at "dim x z", as one of the game's height maps has it.
        "height" => {
            let n: Vec<i32> = a.split(' ').filter_map(|w| w.parse().ok()).collect();
            crate::script::execute::surface(&s.dimension((*n.first()?).clamp(0, 2) as u8), *n.get(1)?, *n.get(2)?, b).ok()?.to_string()
        }
        // The world's edge: its middle, how wide it is, what it is coming to be and in how many ticks, its harm and its warnings.
        "border" => {
            let (b, now) = (s.border.shape(), s.world_ticks());
            format!("{} {} {} {} {} {} {} {} {}", b.center.0, b.center.1, b.size(now), b.target, (b.ends - now).max(0), b.damage, b.safe, b.warning_blocks, b.warning_time)
        }
        // A player is not to be seen by another any more, or is again. (Anything else is only taken away.)
        "hide" | "unhide" => {
            let (viewer, _) = s.players.entity_of(a)?;
            let b = being(s, b)?;
            s.players.hide(viewer, b.id, what == "hide");
            if b.who == Who::Player {
                s.players.show_to(viewer, b.uuid, what == "unhide");
            } else if what == "hide" {
                s.players.send_to(viewer, frame(&titan_protocol::packets::play::RemoveEntities { entity_ids: vec![b.id] }));
            }
            String::new()
        }
        // The time as one player is shown it: "+6000" on from everybody's, "=6000" standing still there, "" as it is.
        // How long the weather lasts: ticks of clear sky, of rain, of thunder; or one of them set ("1 6000").
        "skies" => match b.split_once(' ') {
            Some((which, to)) => {
                s.skies.put_left(which.parse().ok()?, to.parse().ok()?);
                String::new()
            }
            None => {
                let (clear, rain, thunder) = s.skies.left();
                format!("{clear} {rain} {thunder}")
            }
        },
        // The blocks of a chunk that hold something: "dim x z" to "x y z" a line.
        "holders" => {
            let n: Vec<i32> = a.split(' ').filter_map(|w| w.parse().ok()).collect();
            let &[dim, x, z] = n.as_slice() else { return None };
            let world = s.dimension(dim.clamp(0, 2) as u8);
            let at = |t: &Tag, key: &str| t.get(key).and_then(Tag::as_int).unwrap_or(0);
            world.world.block_entities_of((x, z)).iter().map(|t| format!("{} {} {}\n", at(t, "x"), at(t, "y"), at(t, "z"))).collect()
        }
        // Whether a chunk is one the server keeps going: "dim x z".
        "loaded" => {
            let n: Vec<i32> = a.split(' ').filter_map(|w| w.parse().ok()).collect();
            let &[dim, x, z] = n.as_slice() else { return None };
            let world = s.dimension(dim.clamp(0, 2) as u8);
            let reach = world.live.simulation_distance() as i32;
            let near = world.players.targets().iter().any(|t| ((t.1.0 / 16.0).floor() as i32 - x).abs() <= reach && ((t.1.2 / 16.0).floor() as i32 - z).abs() <= reach);
            u8::from(near || s.script.forced(dim.clamp(0, 2) as u8).contains(&(x, z))).to_string()
        }
        // What the list of players calls one of them; "" for their name.
        "list_name" => {
            let player = s.players.uuid_of(a)?.0;
            s.players.broadcast_everywhere(frame(&titan_protocol::packets::play::PlayerListName { player, name: (!b.is_empty()).then(|| b.to_owned()) }));
            String::new()
        }
        // A border one player is shown: "x z size target ticks blocks time", "" for the world's.
        "own_border" => {
            let (id, _) = s.players.entity_of(a)?;
            let n: Vec<f64> = b.split(' ').filter_map(|w| w.parse().ok()).collect();
            let border = match n.as_slice() {
                &[x, z, size, target, ticks, blocks, time] => titan_protocol::packets::play::InitializeBorder { center: (x, z), size, target, ticks: ticks as i64, most: 29_999_984, warning_blocks: blocks as i32, warning_time: time as i32 },
                _ => s.border.join_packet(s.world_ticks()),
            };
            s.players.send_to(id, frame(&border));
            String::new()
        }
        // What nine slots of a grid (a stack a line, "" for none) make: the recipe's name and the stack.
        "craft" => {
            let mut grid: Vec<crate::menu::Stack> = b.split('\n').map(|l| crate::menu::Stack::from_raw(&stack_of(l))).collect();
            grid.resize(9, crate::menu::Stack::from_raw(&[0]));
            let made = crate::crafting::craft(&grid, 3, &[])?;
            format!("{}\n{}", made.recipe.id, stack_text(&made.stack.to_raw())?)
        }
        "own_time" => {
            let (id, _) = s.players.entity_of(a)?;
            let to: i64 = b.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0);
            s.players.send_to(id, match b.as_bytes().first() {
                Some(b'+') => s.time_frame_of(s.clock_total(crate::clock::OVERWORLD) + to, false),
                Some(_) => s.time_frame_of(to, true),
                None => s.time_frame(),
            });
            String::new()
        }
        // The weather as one player is shown it: 1 rain, 0 none, "" as it is.
        "own_weather" => {
            use titan_protocol::packets::play::GameEvent;
            let (id, _) = s.players.entity_of(a)?;
            let wet = if b.is_empty() { s.raining() } else { b == "1" };
            s.players.send_to(id, frame(&GameEvent { event: if wet { GameEvent::BEGIN_RAINING } else { GameEvent::END_RAINING }, value: 0.0 }));
            s.players.send_to(id, frame(&GameEvent { event: GameEvent::RAIN_LEVEL, value: f32::from(u8::from(wet)) }));
            String::new()
        }
        "douse" => {
            s.players.ignite(s.players.uuid_of(a)?.0, crate::players::DOUSE);
            String::new()
        }
        // A book opened on a player's screen: it is shown in their hand for as long as that takes.
        "book" => {
            use titan_protocol::packets::play::{OpenBook, SetPlayerInventory};
            let (id, _) = s.players.entity_of(a)?;
            let uuid = s.players.uuid_of(a)?.0;
            let hand = s.players.held_key(uuid)?;
            let slot = crate::players::shown_slot(hand - 36);
            s.players.send_to(id, frame(&SetPlayerInventory { slot, stack: stack_of(b) }));
            s.players.send_to(id, frame(&OpenBook { off_hand: false }));
            s.players.send_to(id, frame(&SetPlayerInventory { slot, stack: s.players.slot_of(uuid, hand).unwrap_or_else(|| vec![0]) }));
            String::new()
        }
        _ => return None,
    })
}

/// How a recipe goes: its sort, group, breadth and height, time and experience a line each, then what it makes,
/// then what goes in, the names of the items each takes ("" for nothing) a line. None for what a plugin cannot be shown.
fn recipe_text(r: &crate::crafting::Recipe) -> Option<String> {
    use crate::crafting::Kind;
    let (sort, wide, high, ticks, xp) = match &r.kind {
        Kind::Shaped { w, h, .. } => ("shaped", *w, *h, 0, 0.0),
        Kind::Shapeless(_) => ("shapeless", 0, 0, 0, 0.0),
        Kind::Cook { place, ticks, xp, .. } => (["furnace", "blasting", "smoking", "campfire"][usize::from(*place)], 0, 0, *ticks, *xp),
        Kind::Cut(_) => ("cutting", 0, 0, 0, 0.0),
        Kind::Upgrade { .. } => ("smithing", 0, 0, 0, 0.0),
        _ => return None,
    };
    let takes: Vec<Option<&std::sync::Arc<crate::crafting::Takes>>> = match &r.kind {
        Kind::Shaped { cells, .. } => cells.iter().map(Option::as_ref).collect(),
        Kind::Shapeless(all) => all.iter().map(Some).collect(),
        Kind::Cook { from, .. } | Kind::Cut(from) => vec![Some(from)],
        Kind::Upgrade { template, base, addition } => vec![template.as_ref(), Some(base), addition.as_ref()],
        _ => return None,
    };
    let mut out = format!("{sort}\n{}\n{wide}\n{high}\n{ticks}\n{xp}\n{}\n", r.group.as_deref().unwrap_or(""), stack_text(&r.made.stack().to_raw())?);
    for one in takes {
        let names: Vec<&str> = one.map(|t| t.items.iter().filter_map(|i| crate::drops::item_name(*i)).collect()).unwrap_or_default();
        out += &names.join(",");
        out.push('\n');
    }
    Some(out)
}

/// The first block a straight way meets: which, by which side (the game's number for it), and where.
fn met(shared: &Shared, from: [f64; 3], way: [f64; 3], far: f64, fluids: bool, solid_only: bool) -> Option<([i32; 3], u8, [f64; 3])> {
    let long = way.iter().map(|v| v * v).sum::<f64>().sqrt();
    if long < 1e-9 {
        return None;
    }
    let way = way.map(|v| v / long);
    let mut at = from.map(|v| v.floor() as i32);
    // How far along the way the next wall between blocks is, each way.
    let mut next = [0, 1, 2].map(|i| match way[i] {
        v if v > 0.0 => (f64::from(at[i]) + 1.0 - from[i]) / v,
        v if v < 0.0 => (f64::from(at[i]) - from[i]) / v,
        _ => f64::INFINITY,
    });
    let blocks = shared.world.blocks();
    let mut gone = 0.0;
    while gone <= far {
        if let Some(state) = shared.world.block_at(at[0], at[1], at[2]).filter(|s| !blocks.is_air(*s)) {
            let mut boxes: Vec<[f64; 6]> = crate::physics::boxes_of(state).iter().map(|b| b.map(|v| f64::from(v) / 64.0)).collect();
            let wet = blocks.liquid_of(state).is_some();
            if (wet && fluids) || (!wet && boxes.is_empty() && !solid_only) {
                boxes = vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
            }
            let first = boxes.iter().filter_map(|b| enters(from, way, at, b)).filter(|(t, _)| *t <= far).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((t, side)) = first {
                return Some((at, side, [0, 1, 2].map(|i| from[i] + way[i] * t)));
            }
        }
        let axis = (0..3).min_by(|a, b| next[*a].total_cmp(&next[*b]))?;
        gone = next[axis];
        at[axis] += if way[axis] > 0.0 { 1 } else { -1 };
        next[axis] += (1.0 / way[axis]).abs();
    }
    None
}

/// How far along a way it goes into a box of a block, and by which side.
fn enters(from: [f64; 3], way: [f64; 3], at: [i32; 3], b: &[f64; 6]) -> Option<(f64, u8)> {
    let (mut near, mut out, mut side) = (f64::NEG_INFINITY, f64::INFINITY, 1);
    for i in 0..3 {
        let (lo, hi) = (f64::from(at[i]) + b[i] - from[i], f64::from(at[i]) + b[i + 3] - from[i]);
        if way[i].abs() < 1e-12 {
            if lo > 0.0 || hi < 0.0 {
                return None;
            }
            continue;
        }
        let (a, z) = if way[i] > 0.0 { (lo / way[i], hi / way[i]) } else { (hi / way[i], lo / way[i]) };
        if a > near {
            near = a;
            // (Down, up, north, south, west, east.)
            side = [[4, 5], [0, 1], [2, 3]][i][usize::from(way[i] < 0.0)];
        }
        out = out.min(z);
    }
    (near <= out && out >= 0.0).then_some((near.max(0.0), side))
}

/// Whoever this is: a uuid, an entity's number, or a player's name.
fn being(s: &Arc<Shared>, who: &str) -> Option<Being> {
    if let Ok(id) = who.parse::<i32>() {
        return s.dimensions().iter().find_map(|d| select::one_with(d, id));
    }
    let uuid = match Uuid::parse_str(who) {
        Ok(uuid) => uuid,
        Err(_) if who.is_empty() || who.contains(' ') => return None,
        Err(_) => s.players.uuid_of(who)?.0,
    };
    select::player_of(s, uuid).or_else(|| select::again(&Source::server(s, "Server"), uuid))
}

/// "id kind dimension x y z uuid yaw pitch eye-height width height mount riders,"
fn told(b: &Being) -> String {
    let riders: String = b.riders.iter().map(|r| format!("{r},")).collect();
    format!("{} {} {} {} {} {} {} {} {} {} {} {} {} {riders}", b.id, b.kind, b.dim, b.pos.0, b.pos.1, b.pos.2, b.uuid, b.rot.0, b.rot.1, b.eye, b.size.0, b.size.1, b.mount.unwrap_or(-1))
}

fn place(s: &Arc<Shared>, text: &str) -> Option<(Arc<Shared>, (i32, i32, i32))> {
    let n: Vec<i32> = text.split(' ').filter_map(|w| w.parse().ok()).collect();
    Some((s.dimension((*n.first()?).clamp(0, 2) as u8), (*n.get(1)?, *n.get(2)?, *n.get(3)?)))
}

/// What is at a path of something's data, written as the game writes it; all of it for no path.
fn seen(tag: &Tag, path: &str) -> String {
    if path.is_empty() {
        return snbt::print(tag);
    }
    let Ok(path) = snbt::Path::read(&mut snbt::Reader::new(path)) else { return String::new() };
    path.get(tag).first().map(snbt::print).unwrap_or_default()
}

/// A stack as text (`{id:"minecraft:stone",count:3}`), if there is anything in it.
pub(super) fn stack_text(stack: &[u8]) -> Option<String> {
    let Tag::Compound(mut f) = crate::playerdata::item_tag(0, stack).filter(|_| crate::drops::count_of(stack) > 0)? else { return None };
    f.retain(|(k, _)| k != "Slot" && k != "titan_stack");
    Some(snbt::print(&Tag::Compound(f)))
}

/// A stack as plugins are told of it, "-" for none.
pub fn item(stack: &[u8]) -> String {
    stack_text(stack).unwrap_or_else(|| "-".to_owned())
}

/// The other way: nothing for no text, or none that can be read.
pub fn stack_of(text: &str) -> Vec<u8> {
    snbt::parse(text).ok().and_then(|tag| crate::playerdata::item_from_tag(&tag)).unwrap_or_else(|| vec![0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_goes_to_text_and_back() {
        let text = r#"{id:"minecraft:diamond_sword",count:1,components:{"minecraft:custom_name":"Biter","minecraft:enchantments":{"minecraft:sharpness":5}}}"#;
        let stack = stack_of(text);
        assert_ne!(stack, vec![0]);
        let back = stack_text(&stack).unwrap();
        assert!(back.contains("Biter") && back.contains("sharpness\": 5"), "{back}");
        assert_eq!(stack_of(&back), stack);
        assert_eq!(stack_of(""), vec![0]);
        assert_eq!(stack_text(&[0]), None);
    }
}
