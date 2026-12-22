use std::sync::Arc;

use super::*;
use crate::nbt::Tag;

pub fn flat(dir: Option<&std::path::Path>) -> Arc<Shared> {
    let config = crate::config::Config { world_dir: dir.map(std::path::Path::to_path_buf).unwrap_or_default(), world_type: "flat".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
    let shared = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
    shared.scoreboard.add_objective(&shared.players, "n", "dummy", "n").unwrap();
    shared
}

fn player(shared: &Arc<Shared>, name: &str, at: V3) {
    let slot = shared.players.reserve(uuid::Uuid::from_u128(name.len() as u128 + 77), name, shared.next_entity_id()).unwrap();
    let _ = slot.announce();
    slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some(at), rotation: Some((90.0, 0.0)), on_ground: true });
    std::mem::forget(slot);
}

/// What a command came to for the server: its number, or what went wrong.
fn say(shared: &Arc<Shared>, line: &str) -> Result<i32, String> {
    let mut src = Source::server(shared, "Server");
    src.pos = (0.5, -60.0, 0.5);
    let out = run(&src, line);
    match out.runs.iter().find(|r| r.0) {
        Some(r) => Ok(r.1),
        None => Err(out.lines.join(" ")),
    }
}

fn score(shared: &Shared, who: &str) -> Option<i32> {
    shared.scoreboard.get(who, "n")
}

#[test]
fn selectors_find_who_they_ask_for() {
    let shared = flat(None);
    player(&shared, "Amy", (2.5, -60.0, 0.5));
    player(&shared, "Boris", (40.5, -60.0, 0.5));
    for (kind, x, tag) in [("cow", 3, "a"), ("cow", 9, "b"), ("pig", 5, "a")] {
        say(&shared, &format!("summon {kind} {x} -60 0 {{Tags:[\"{tag}\"],NoAI:1b,Health:4f}}")).unwrap();
    }
    say(&shared, "summon marker 1 -60 0 {Tags:[\"a\"],data:{k:5}}").unwrap();
    say(&shared, "scoreboard players set @e[type=cow] n 3").unwrap();
    say(&shared, "scoreboard players set Amy n 7").unwrap();
    let count = |s: &str| say(&shared, &format!("execute if entity {s}")).unwrap_or(0);
    for (s, n) in [
        ("@a", 2), ("@p", 1), ("@e", 6), ("@e[type=cow]", 2), ("@e[type=!cow]", 4), ("@e[tag=a]", 3), ("@e[tag=a,type=!marker]", 2), ("@e[tag=!a,type=cow]", 1), ("@e[tag=]", 2),
        ("@e[type=cow,distance=..5]", 1), ("@e[distance=5..]", 3), ("@e[type=cow,limit=1,sort=furthest,distance=8..]", 1), ("@e[x=2,y=-61,z=-1,dx=2,dy=3,dz=3]", 2),
        ("@e[scores={n=3}]", 2), ("@e[scores={n=5..}]", 1), ("@a[name=Boris]", 1), ("@a[name=!Boris]", 1), ("@e[nbt={Tags:[\"b\"]}]", 1), ("@e[nbt={Health:4.0f},type=pig]", 1),
        ("@e[type=#minecraft:undead]", 0), ("@a[gamemode=survival]", 2), ("@a[y_rotation=80..100]", 2), ("@e[type=marker,nbt={data:{k:5}}]", 1), ("@a[level=1..]", 0),
    ] {
        assert_eq!(count(s), n, "{s}");
    }
    for bad in ["@x", "@e[type]", "@e[limit=0]", "@e[nope=1]", "@e[distance=5..1]", "@a[", "Nobody"] {
        assert!(say(&shared, &format!("execute if entity {bad}")).is_err(), "{bad}");
    }
    assert_eq!(say(&shared, "kill @e[type=!player]"), Ok(4));
    assert_eq!(count("@e[type=!player,type=!item]"), 0);
}

#[test]
fn execute_runs_as_at_if_and_stores_what_comes_of_it() {
    let shared = flat(None);
    player(&shared, "Amy", (10.5, -60.0, 4.5));
    say(&shared, "summon pig 6 -60 6 {Tags:[\"p\"],NoAI:1b}").unwrap();
    // As is not at: the place only changes with `at`.
    say(&shared, "execute as @e[tag=p] run setblock ~ ~ ~ stone").unwrap();
    assert_eq!(say(&shared, "execute if block 0 -60 0 stone"), Ok(1));
    say(&shared, "execute as Amy at @s run setblock ~ ~1 ~ gold_block").unwrap();
    assert_eq!(say(&shared, "execute if block 10 -59 4 #minecraft:beacon_base_blocks"), Ok(1));
    // Amy looks west (90 degrees): three ahead is three less in x.
    say(&shared, "execute at Amy run setblock ^ ^ ^3 oak_log[axis=x]").unwrap();
    assert_eq!(say(&shared, "execute if block 7 -60 4 oak_log[axis=x]"), Ok(1));
    assert!(say(&shared, "execute if block 7 -60 4 oak_log[axis=y]").is_err());
    say(&shared, "execute positioned 1.7 2.2 3.9 align xz run summon marker ~ ~ ~ {Tags:[\"m\"]}").unwrap();
    assert_eq!(select::read(&Source::server(&shared, "x"), &mut Reader::new("@e[tag=m]")).unwrap()[0].pos, (1.0, 2.2, 3.0));
    // Several at once, each on its own way through the same words.
    for x in 20..25 {
        say(&shared, &format!("summon cow {x} -60 20 {{NoAI:1b}}")).unwrap();
    }
    assert_eq!(say(&shared, "execute as @e[type=cow] at @s positioned ~ ~-1 ~ if block ~ ~ ~ grass_block run setblock ~ ~4 ~ stone"), Ok(1));
    assert_eq!(say(&shared, "fill 20 -57 20 30 -57 20 dirt replace stone"), Ok(5));
    // What comes of a command, kept in each place.
    say(&shared, "execute store result score $a n run data get entity @e[tag=p,limit=1] Pos[1] 2").unwrap();
    assert_eq!(score(&shared, "$a"), Some(-120));
    let _ = say(&shared, "execute store success score $b n run setblock 0 -60 0 stone");
    assert_eq!(score(&shared, "$b"), Some(0), "it was stone already");
    say(&shared, "execute store result storage t:x deep.v double 0.5 run scoreboard players get $a n").unwrap();
    assert_eq!(snbt::print(&shared.script.storage("t:x")), "{deep: {v: -60.0d}}");
    // Tests, each way.
    for (line, yes) in [
        ("if score $a n matches ..-100", true), ("unless score $a n matches ..-100", false), ("if score $a n < $b n", true), ("if score $c n = $c n", false),
        ("if data storage t:x deep.v", true), ("if data storage t:x nope", false), ("if dimension overworld", true), ("if loaded 0 0 0", true), ("if biome 0 0 0 plains", true),
        ("if entity @e[tag=p] if entity @e[tag=nope]", false), ("in the_nether if dimension the_nether", true), ("if blocks 0 -60 0 0 -60 0 0 -60 0 all", true),
    ] {
        assert_eq!(say(&shared, &format!("execute {line}")).is_ok(), yes, "{line}");
    }
    for bad in ["", "run", "as @a", "if", "if entity", "nope run say hi", "store result score x nope run seed", "align w run seed"] {
        assert!(say(&shared, &format!("execute {bad}")).is_err(), "{bad}");
    }
    // One that finds nobody does nothing, and is no mistake.
    assert_eq!(say(&shared, "execute as @e[tag=nope] run say hi"), Err(String::new()));
}

#[test]
fn data_is_read_and_changed_in_blocks_creatures_and_storage() {
    let shared = flat(None);
    say(&shared, "setblock 2 -60 2 chest{Items:[{Slot:3b,id:\"minecraft:diamond\",count:5}]}").unwrap();
    assert_eq!(say(&shared, "data get block 2 -60 2 Items[0].count"), Ok(5));
    say(&shared, "data modify block 2 -60 2 Items append value {Slot:4b,id:\"minecraft:stone\",count:2}").unwrap();
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.* *"), Ok(7));
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.4 stone"), Ok(2));
    say(&shared, "item replace block 2 -60 2 container.0 with diamond_sword[enchantments={sharpness:3},damage=5]").unwrap();
    assert_eq!(say(&shared, "data get block 2 -60 2 Items[0].components.\"minecraft:enchantments\".\"minecraft:sharpness\""), Ok(3));
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.* diamond_sword[damage=5]"), Ok(1));
    say(&shared, "summon zombie 4 -60 4 {Tags:[\"z\"],NoAI:1b,CustomName:\"Bob\",attributes:[{id:\"minecraft:max_health\",base:60}],Health:55f}").unwrap();
    assert_eq!(say(&shared, "data get entity @e[tag=z,limit=1] Health"), Ok(55));
    say(&shared, "data merge entity @e[tag=z,limit=1] {CustomName:\"Rob\",Health:30f}").unwrap();
    assert_eq!(say(&shared, "execute if entity @e[name=Rob,nbt={Health:30f,NoAI:1b}]"), Ok(1));
    assert!(say(&shared, "data merge entity @e[tag=z,limit=1] {CustomName:\"Rob\"}").is_err(), "nothing changed");
    // Storage, every way of changing it.
    for line in [
        "data merge storage a:b {list:[1,2,3],o:{x:1},text:\"hello\"}",
        "data modify storage a:b list append value 4",
        "data modify storage a:b list prepend value 0",
        "data modify storage a:b list insert 2 value 9",
        "data modify storage a:b o merge value {y:2}",
        "data modify storage a:b copy set from storage a:b o.y",
        "data modify storage a:b part set string storage a:b text 1 3",
        "data remove storage a:b list[-1]",
    ] {
        say(&shared, line).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
    assert_eq!(snbt::print(&shared.script.storage("a:b")), "{list: [0, 1, 9, 2, 3], o: {x: 1, y: 2}, text: \"hello\", copy: 2, part: \"el\"}");
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    assert_eq!(say(&shared, "data get entity Amy Pos[1]"), Ok(-60));
    assert!(say(&shared, "data merge entity Amy {Health:1f}").is_err(), "players are left as they are");
}

#[test]
fn boxes_are_filled_and_cloned_with_what_they_hold() {
    let shared = flat(None);
    assert_eq!(say(&shared, "fill 0 -50 0 4 -46 4 stone hollow"), Ok(98));
    assert_eq!(say(&shared, "fill 0 -50 0 4 -46 4 glass replace stone"), Ok(98));
    assert_eq!(say(&shared, "fill 0 -50 0 4 -50 4 dirt keep"), Err("! No blocks were filled: those blocks already match".to_owned()));
    say(&shared, "setblock 2 -48 2 barrel{Items:[{Slot:0b,id:\"minecraft:emerald\",count:9}]}").unwrap();
    assert_eq!(say(&shared, "clone 0 -50 0 4 -46 4 10 -50 0 masked"), Ok(99));
    assert_eq!(say(&shared, "data get block 12 -48 2 Items[0].count"), Ok(9));
    assert!(say(&shared, "clone 0 -50 0 4 -46 4 2 -50 0").is_err(), "they overlap");
    // Overlapping, moved: what was there goes, and nothing is lost on the way.
    assert!(say(&shared, "clone 0 -50 0 4 -46 4 2 -50 0 replace move").is_ok());
    assert_eq!(say(&shared, "data get block 4 -48 2 Items[0].count"), Ok(9));
    assert_eq!(say(&shared, "execute if block 0 -50 0 air"), Ok(1));
    assert_eq!(say(&shared, "clone 10 -50 0 14 -46 4 to the_nether 0 60 0 filtered glass"), Err("! That position is not loaded".to_owned()));
    assert!(say(&shared, "fill 0 -50 0 200 20 200 stone").unwrap_err().contains("the limit is 32768"));
    assert_eq!(say(&shared, "fillbiome 0 -50 0 7 -47 7 desert"), Ok(256));
    assert_eq!(shared.world.biome_at(2, -49, 2), "desert");
    assert_eq!(shared.world.biome_at(9, -49, 2), "plains");
    assert_eq!(say(&shared, "execute if biome 1 -50 1 desert"), Ok(1));
    assert_eq!(say(&shared, "setblock 0 -40 0 repeating_command_block[facing=up,conditional=true]"), Ok(1));
}

#[test]
fn players_and_creatures_are_moved_marked_and_changed() {
    let shared = flat(None);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    say(&shared, "summon cow 3 -60 3 {NoAI:1b,Tags:[\"c\"]}").unwrap();
    say(&shared, "summon pig 5 -60 5 {NoAI:1b,Tags:[\"p\"]}").unwrap();
    assert_eq!(say(&shared, "tag Amy add vip"), Ok(1));
    assert!(say(&shared, "tag Amy add vip").is_err());
    assert_eq!(say(&shared, "tp @a[tag=vip] 8.0 -60 8.0"), Ok(1));
    assert_eq!(shared.players.position_of("Amy").unwrap().1, (8.0, -60.0, 8.0));
    say(&shared, "tp @e[tag=c] 20 -60 20 facing 20.5 -60 30").unwrap();
    assert_eq!(say(&shared, "execute if entity @e[tag=c,x=20.5,y=-60,z=20.5,distance=..0.1,y_rotation=-1..1]"), Ok(1));
    say(&shared, "execute in the_nether run tp @e[tag=p] 1 70 1").unwrap();
    assert_eq!(say(&shared, "execute in the_nether if entity @e[tag=p,distance=0..]"), Ok(1), "its tag went with it");
    say(&shared, "ride Amy mount @e[tag=c,limit=1]").unwrap();
    assert_eq!(say(&shared, "execute as Amy on vehicle if entity @s[type=cow]"), Ok(1));
    say(&shared, "ride Amy dismount").unwrap();
    assert_eq!(say(&shared, "attribute @e[tag=c,limit=1] max_health get"), Ok(10));
    say(&shared, "attribute @e[tag=c,limit=1] max_health base set 40").unwrap();
    say(&shared, "attribute @e[tag=c,limit=1] max_health modifier add t:x 0.5 add_multiplied_total").unwrap();
    assert_eq!(say(&shared, "attribute @e[tag=c,limit=1] max_health get"), Ok(60));
    assert!(say(&shared, "attribute Amy luck get").unwrap_err().contains("Titan does not change"));
    say(&shared, "xp set Amy 5 levels").unwrap();
    say(&shared, "xp add Amy 3").unwrap();
    assert_eq!((say(&shared, "xp query Amy levels"), say(&shared, "xp query Amy points")), (Ok(5), Ok(3)));
    say(&shared, "give @a[tag=vip] diamond_pickaxe[custom_name=\"Digger\"] 1").unwrap();
    assert_eq!(say(&shared, "execute if items entity Amy hotbar.* diamond_pickaxe"), Ok(1));
    assert_eq!(say(&shared, "damage @e[tag=c,limit=1] 4 magic"), Ok(1));
    assert_eq!(say(&shared, "data get entity @e[tag=c,limit=1] Health"), Ok(6));
    assert_eq!(say(&shared, "loot give Amy loot minecraft:chests/simple_dungeon").map(|n| n > 0), Ok(true));
    assert!((1..=6).contains(&say(&shared, "random value 1..6").unwrap()));
    // An advancement, given and taken.
    say(&shared, "advancement grant Amy until story/mine_diamond").unwrap();
    assert_eq!(say(&shared, "execute if entity @a[advancements={story/mine_diamond=true,story/enter_the_nether=false}]"), Ok(1));
    say(&shared, "advancement revoke Amy only story/mine_diamond").unwrap();
    assert!(say(&shared, "execute if entity @a[advancements={story/mine_diamond=true}]").is_err());
    // Scores worked out, and the one players may change themselves.
    say(&shared, "scoreboard players set a n -7").unwrap();
    say(&shared, "scoreboard players set b n 2").unwrap();
    say(&shared, "scoreboard players operation a n /= b n").unwrap();
    assert_eq!(score(&shared, "a"), Some(-4), "rounded down");
    say(&shared, "scoreboard objectives add t trigger").unwrap();
    assert!(say(&shared, "execute as Amy run trigger t").is_err(), "no leave yet");
    say(&shared, "scoreboard players enable Amy t").unwrap();
    assert_eq!(say(&shared, "execute as Amy run trigger t set 4"), Ok(4));
    assert!(say(&shared, "execute as Amy run trigger t").is_err(), "used up");
    assert_eq!(say(&shared, "spreadplayers 0 0 3 30 false @e[tag=c]"), Ok(1));
}

#[test]
fn data_packs_functions_tags_loot_and_recipes_are_taken_in() {
    let dir = std::env::temp_dir().join(format!("titan-packs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let at = dir.join("datapacks/one").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write("pack.mcmeta", "{}");
    write("data/minecraft/tags/function/load.json", r#"{"values":["t:load"]}"#);
    write("data/minecraft/tags/function/tick.json", r#"{"values":["t:tick"]}"#);
    write("data/t/function/load.mcfunction", "# starts\nscoreboard objectives add n dummy\nscoreboard players set loaded n 1\n");
    write("data/t/function/tick.mcfunction", "scoreboard players add ticks n 1\n");
    write("data/t/function/five.mcfunction", "return 5\nscoreboard players set never n 1\n");
    write("data/t/function/fails.mcfunction", "execute if score nobody n matches 1 run return 1\nreturn fail\n");
    // A loop, as packs make them: it runs itself until it is done.
    write("data/t/function/loop.mcfunction", "scoreboard players add i n 1\nexecute if score i n matches ..999 run function t:loop\n");
    write("data/t/function/macro.mcfunction", "$scoreboard players set $(who) n $(value)\n$say $(who) \\\n  has it\n");
    write("data/t/tags/block/soft.json", r##"{"values":["#minecraft:wool","minecraft:sponge"]}"##);
    write("data/t/tags/item/gems.json", r#"{"values":["diamond",{"id":"emerald","required":false}]}"#);
    write("data/t/predicate/amy.json", r#"{"condition":"minecraft:entity_scores","entity":"this","scores":{"n":{"min":3}}}"#);
    write("data/t/loot_table/x.json", r#"{"pools":[{"rolls":2,"entries":[{"type":"item","name":"stick","functions":[{"function":"set_count","count":3}]}]}]}"#);
    write("data/t/recipe/gem.json", r##"{"type":"minecraft:crafting_shaped","pattern":["GG","G "],"key":{"G":"#t:gems"},"result":{"id":"dragon_egg"}}"##);
    write("data/t/advancement/seen.json", r#"{"criteria":{"x":{"trigger":"minecraft:impossible"}},"rewards":{"function":"t:reward"}}"#);
    write("data/t/function/reward.mcfunction", "scoreboard players set @s n 42\n");
    let shared = flat(Some(&dir));
    let packs = shared.script.packs();
    assert_eq!((packs.list.len(), packs.functions.len()), (1, 7));
    run_functions(&shared, 1);
    run_functions(&shared, 2);
    assert_eq!((score(&shared, "loaded"), score(&shared, "ticks")), (Some(1), Some(2)));
    assert_eq!(say(&shared, "function t:five"), Ok(5));
    assert_eq!(score(&shared, "never"), None);
    assert!(say(&shared, "execute if function t:five run seed").is_ok());
    assert!(say(&shared, "execute if function t:fails run seed").is_err());
    say(&shared, "function t:loop").unwrap_err();
    assert_eq!(score(&shared, "i"), Some(1000), "a thousand deep");
    say(&shared, "function t:macro {who:\"abc\",value:12}").unwrap_err();
    assert_eq!(score(&shared, "abc"), Some(12));
    assert!(say(&shared, "function t:macro {who:\"abc\"}").unwrap_err().contains("Missing argument value"));
    say(&shared, "setblock 0 -60 0 red_wool").unwrap();
    assert_eq!(say(&shared, "execute if block 0 -60 0 #t:soft"), Ok(1));
    assert_eq!(say(&shared, "loot spawn 0 -50 0 loot t:x"), Ok(2));
    let gem = crate::drops::item_named("emerald");
    let gem = crate::menu::Stack::new(gem.unwrap(), 1);
    assert_eq!(crate::crafting::craft(&[gem.clone(), gem.clone(), gem, crate::menu::Stack::EMPTY], 2, &[]).map(|r| r.stack.item), crate::drops::item_named("dragon_egg"));
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    say(&shared, "scoreboard players set Amy n 3").unwrap();
    assert_eq!(say(&shared, "execute as Amy if predicate t:amy"), Ok(1));
    say(&shared, "advancement grant Amy only t:seen").unwrap();
    for (who, f) in shared.script.take_rewards() {
        run_for(&shared, &f, Some(who));
    }
    assert_eq!(score(&shared, "Amy"), Some(42));
    // Later, and once only.
    say(&shared, "schedule function t:load 5t").unwrap();
    say(&shared, "scoreboard players set loaded n 0").unwrap();
    run_functions(&shared, shared.world_ticks() + 4);
    assert_eq!(score(&shared, "loaded"), Some(0));
    run_functions(&shared, shared.world_ticks() + 5);
    assert_eq!(score(&shared, "loaded"), Some(1));
    // Storage, tags and the rest are there after a restart; a pack turned off is not.
    say(&shared, "data merge storage t:kept {a:1b}").unwrap();
    say(&shared, "tag Amy add old").unwrap();
    say(&shared, "datapack disable \"file/one\"").unwrap();
    assert!(say(&shared, "function t:five").is_err());
    shared.script.save();
    let again = Script::load(Some(dir.clone()), &|| 1);
    assert_eq!(again.storage("t:kept").get("a"), Some(&Tag::Byte(1)));
    assert_eq!(again.tags_of(uuid::Uuid::from_u128(80)), ["old"]);
    crate::crafting::set_pack_recipes(Vec::new());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn command_blocks_run_when_powered_every_tick_and_in_chains() {
    let shared = flat(None);
    let ticks = |n: i64| for _ in 0..n {
        let now = shared.advance_world();
        shared.run_scheduled(now);
        crate::redstone::tick(&shared, now);
    };
    let add = |who: &str| format!("scoreboard players add {who} n 1");
    // Pointing east, a chain behind it: always active, then conditional on it, then one that failed.
    say(&shared, &format!("setblock 0 -60 0 command_block[facing=east]{{Command:\"{}\"}}", add("one"))).unwrap();
    say(&shared, "setblock 1 -60 0 chain_command_block[facing=east]{auto:1b,Command:\"setblock 0 -70 0 nothing\"}").unwrap();
    say(&shared, &format!("setblock 2 -60 0 chain_command_block[facing=east,conditional=true]{{auto:1b,Command:\"{}\"}}", add("two"))).unwrap();
    say(&shared, &format!("setblock 3 -60 0 chain_command_block[facing=east]{{auto:1b,Command:\"{}\"}}", add("three"))).unwrap();
    ticks(3);
    assert_eq!(score(&shared, "one"), None, "not powered yet");
    say(&shared, "setblock 0 -60 1 redstone_block").unwrap();
    ticks(4);
    assert_eq!((score(&shared, "one"), score(&shared, "two"), score(&shared, "three")), (Some(1), None, Some(1)), "once, and the conditional one not at all");
    assert_eq!(shared.world.entities().command((0, -60, 0)).unwrap().success, 1);
    // A repeating one runs every tick while it is powered.
    say(&shared, &format!("setblock 0 -60 5 repeating_command_block[facing=up]{{Command:\"{}\"}}", add("again"))).unwrap();
    say(&shared, "setblock 1 -60 5 redstone_block").unwrap();
    ticks(10);
    let so_far = score(&shared, "again").unwrap_or(0);
    assert!((7..=10).contains(&so_far), "{so_far} in ten ticks");
    say(&shared, "setblock 1 -60 5 air").unwrap();
    ticks(3);
    let stopped = score(&shared, "again");
    ticks(3);
    assert_eq!(score(&shared, "again"), stopped);
    // Not everything may be done from one.
    say(&shared, "setblock 0 -60 9 command_block{Command:\"op Amy\"}").unwrap();
    say(&shared, "setblock 1 -60 9 redstone_block").unwrap();
    ticks(4);
    let c = shared.world.entities().command((0, -60, 9)).unwrap();
    assert_eq!(c.success, 0);
    assert!(c.output.unwrap().contains("cannot be run from here"));
}

#[test]
fn the_world_can_be_frozen_stepped_and_sped_up() {
    let shared = flat(None);
    let moved = |n: usize| (0..n).filter(|_| shared.script.rate.moves(&shared)).count();
    assert_eq!(moved(3), 3);
    say(&shared, "tick freeze").unwrap_or(0);
    assert_eq!(moved(3), 0);
    say(&shared, "tick step 2").unwrap();
    assert_eq!(moved(5), 2);
    say(&shared, "tick unfreeze").unwrap();
    assert_eq!(moved(2), 2);
    say(&shared, "tick rate 40").unwrap();
    assert_eq!(shared.script.rate.rate(), 40.0);
    assert!(say(&shared, "tick rate 0").is_err());
}

/// Loads the chunks round the middle of a world of the game's kind; slow without optimising.
#[test]
fn features_structures_and_templates_are_placed_by_name() {
    let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "vanilla".to_owned(), seed: 12345, online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
    let shared = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
    std::thread::scope(|s| for part in 0..4 {
        let shared = &shared;
        s.spawn(move || for i in (part..16).step_by(4) {
            shared.world.block_at((i % 4 - 2) * 16, 64, (i / 4 - 2) * 16);
        });
    });
    // A bare floor high up to put things on.
    say(&shared, "fill -20 200 -20 25 200 25 grass_block").unwrap();
    assert_eq!(say(&shared, "place feature oak 0 201 0"), Ok(1));
    assert_eq!(say(&shared, "execute if block 0 201 0 oak_log"), Ok(1));
    assert_eq!(say(&shared, "place template igloo/top 10 201 10"), Ok(1));
    let blocks = shared.world.blocks();
    let snow = |x: std::ops::Range<i32>, y: std::ops::Range<i32>, z: std::ops::Range<i32>| x.flat_map(|x| y.clone().flat_map({ let z = z.clone(); move |y| z.clone().map(move |z| (x, y, z)) }).collect::<Vec<_>>()).filter(|c| shared.world.block_at(c.0, c.1, c.2).is_some_and(|s| blocks.name_of(s) == "snow_block")).count();
    assert!(snow(8..22, 200..210, 8..22) > 40, "an igloo's worth of snow");
    assert_eq!(say(&shared, "place structure igloo 0 80 0"), Ok(1));
    // Which house is by chance, and not each has that connector.
    assert!((0..40).any(|_| say(&shared, "place jigsaw village/plains/houses minecraft:bottom 1 -8 201 -8").is_ok()));
    assert!(say(&shared, "place jigsaw nothing minecraft:bottom 1 -8 201 -8").is_err());
    assert!(say(&shared, "place feature nothing 0 201 0").unwrap_err().contains("There is no feature"));
    assert!(say(&shared, "place structure igloo 4000 80 0").unwrap_err().contains("not loaded"));
}

/// What commands cost: `cargo test --release bench_commands -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn bench_commands() {
    let shared = flat(None);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    for i in 0..100 {
        say(&shared, &format!("summon cow {} -60 {} {{NoAI:1b,Tags:[\"t{}\"]}}", i % 10, i / 10, i % 4)).unwrap();
    }
    let src = Source::server(&shared, "Server");
    let time = |what: &str, f: &dyn Fn()| {
        let started = std::time::Instant::now();
        for _ in 0..2000 {
            f();
        }
        eprintln!("{what}: {:.1} us", started.elapsed().as_secs_f64() * 1.0e6 / 2000.0);
    };
    time("a thread with room", &|| { deep(|| ()); });
    for line in ["seed", "scoreboard players add x n 1", "execute as @a run scoreboard players add @s n 1", "execute if entity @e[type=cow,tag=t1,distance=..5]", "execute as @e[type=cow] at @s if block ~ ~-1 ~ stone", "execute if entity @e[nbt={Tags:[\"t1\"]}]"] {
        time(line, &|| { src.left.store(1 << 30, Ordering::Relaxed); run(&src, line); });
    }
}

/// Writes the packets commands send, one a line, for the game's own decoder to read:
/// `TITAN_PACKETS_OUT=<file> cargo test commands_packets -- --ignored`.
#[test]
#[ignore = "needs a file to write to"]
fn commands_packets_for_the_game_to_read() {
    use titan_protocol::{Encode, Packet, WriteExt};
    use titan_protocol::packets::play as p;
    fn hex<P: Packet + Encode>(packet: &P) -> String {
        let mut raw = Vec::new();
        raw.write_varint(P::ID);
        packet.encode(&mut raw);
        raw.iter().map(|b| format!("{b:02x}")).collect()
    }
    let shared = flat(None);
    let attributes = crate::effects::attribute_packet(7, &[(1, 2.5, vec![("a:b".to_owned(), 1.5, 2)])]);
    let lines = [
        hex(&p::TickingState { rate: 30.0, frozen: true }),
        hex(&p::TickingStep { steps: 300 }),
        hex(&p::StopSound { source: Some(3), name: Some("minecraft:block.anvil.use".to_owned()) }),
        hex(&p::StopSound { source: None, name: None }),
        hex(&p::NamedSound { name: "a:b".to_owned(), source: 4, pos: (1.5, 2.0, -3.0), volume: 1.0, pitch: 0.5 }),
        hex(&p::SetCamera { entity_id: 300 }),
        hex(&shared.world.biome_packet((3, -4))),
        hex(&p::Commands { commands: crate::commands::tree_for(&shared, true) }),
        // (Its length comes first.)
        attributes[1..].iter().map(|b| format!("{b:02x}")).collect(),
    ];
    std::fs::write(std::env::var("TITAN_PACKETS_OUT").unwrap(), lines.join("\n")).unwrap();
}

#[test]
fn placed_things_answer_to_commands() {
    let shared = flat(None);
    shared.world.block_at(0, 0, 0);
    player(&shared, "Amy", (2.5, -60.0, 0.5));
    let say = |line: &str| say(&shared, line);
    say("scoreboard players set Amy n 7").unwrap();
    say("summon text_display 4 -58 4 {Tags:[t],text:{score:{name:Amy,objective:n}},Passengers:[{id:item_display,Tags:[on],item:{id:clock}}]}").unwrap();
    assert_eq!(say("execute if entity @e[tag=t,nbt={text:{text:'7'}}]"), Ok(1));
    assert_eq!(say("execute as @e[tag=on] on vehicle if entity @s[type=text_display]"), Ok(1));
    assert_eq!(say("execute as @e[tag=t] on passengers if entity @s[tag=on]"), Ok(1));
    say("data merge entity @e[tag=t,limit=1] {text:'new',background:5,transformation:{scale:[3f,3f,3f]}}").unwrap();
    assert_eq!(say("data get entity @e[tag=t,limit=1] background"), Ok(5));
    assert_eq!(say("data get entity @e[tag=t,limit=1] transformation.scale[1]"), Ok(3));
    say("data merge entity @e[tag=t,limit=1] {text:{text:a,color:nope}}").unwrap_err();
    say("tp @e[tag=t] 40 -58 4").unwrap();
    assert_eq!(say("execute if entity @e[tag=t,x=40,y=-58,z=4,distance=..1]"), Ok(1));
    assert_eq!(say("execute if entity @e[tag=on,x=40,y=-58,z=4,distance=..1]"), Ok(1), "what rides it comes along");
    say("ride @e[tag=on,limit=1] dismount").unwrap();
    say("ride Amy mount @e[tag=t,limit=1]").unwrap();
    say("ride Amy dismount").unwrap();
    say("item replace entity @e[tag=on] contents with stick").unwrap();
    assert_eq!(say("execute if items entity @e[tag=on] contents stick"), Ok(1));
    say("summon armor_stand 5 -60 5 {Tags:[s]}").unwrap();
    say("item replace entity @e[tag=s] armor.head with diamond_helmet").unwrap();
    assert_eq!(say("execute if data entity @e[tag=s,limit=1] equipment.head{id:'minecraft:diamond_helmet'}"), Ok(1));
    say("tag @e[tag=s] add more").unwrap();
    // One a creature carries goes where it goes.
    say("summon pig 6 -60 6 {Tags:[p],NoAI:1b}").unwrap();
    say("ride @e[tag=on,limit=1] mount @e[tag=p,limit=1]").unwrap();
    say("tp @e[tag=p] 60 -60 6").unwrap();
    shared.props.tick(&shared, 1);
    assert_eq!(say("execute if entity @e[tag=on,x=60,y=-60,z=6,distance=..2]"), Ok(1));
    say("kill @e[tag=p]").unwrap();
    shared.props.tick(&shared, 2);
    assert_eq!(say("execute if data entity @e[tag=on,limit=1] item"), Ok(1));
    say("execute in the_nether run tp @e[tag=more] 0 80 0").unwrap();
    assert_eq!(say("execute in the_nether if entity @e[tag=more,x=0,distance=..200]"), Ok(1));
    assert_eq!(say("kill @e[type=!player,type=!pig,type=!item]"), Ok(3));
    say("tellraw Amy [{selector:'@a'},{text:' hi',hover_event:{action:show_text,value:x}}]").unwrap();
    say("tellraw Amy {nothing:1}").unwrap_err();
    say("title Amy title {\"text\":\"Hi\"}").unwrap();
    say("title Amy times 1 2 3").unwrap();
    say("title Amy clear").unwrap();
}

#[test]
fn a_broken_furnace_lets_out_its_experience() {
    let shared = flat(None);
    let entities = shared.world.entities();
    let p = (4, -60, 4);
    shared.edit_block(p, crate::anvil::States::get().default_of("furnace").unwrap()).unwrap();
    entities.create_furnace_kind(p, 0);
    let stack = |n: &str, count| crate::drops::stack_of(crate::drops::item_named(n).unwrap(), count);
    entities.set_furnace_items(p, [stack("raw_gold", 3), stack("coal", 1), vec![0]]);
    for _ in 0..600 {
        entities.tick_furnaces(|_| true);
    }
    // Gold is worth one point each.
    shared.edit_block(p, 0).unwrap();
    assert_eq!(shared.orbs.values().iter().sum::<u32>(), 3);
}

#[test]
fn paper_round_a_map_makes_one_that_shows_more() {
    use crate::menu::Stack;
    let shared = flat(None);
    let id = shared.maps.create(&shared, 10.0, 10.0);
    let mut grid = vec![Stack::new(crate::drops::item_named("paper").unwrap(), 1); 9];
    grid[4] = Stack::from_raw(&crate::maps::filled_map(id).unwrap());
    let mut map = grid[4].clone();
    for _ in 0..4 {
        grid[4] = map.clone();
        let made = crate::crafting::craft(&grid, 3, &shared.maps.full([crate::maps::id_of(&map.to_raw()).unwrap()].into_iter())).unwrap();
        assert!(crate::crafting::unfinished_map(&made.stack));
        let next = shared.maps.zoomed_out(&made.stack);
        assert!(!crate::crafting::unfinished_map(&next));
        assert_ne!(crate::maps::id_of(&next.to_raw()), crate::maps::id_of(&map.to_raw()));
        map = next;
    }
    // Four times is as far as it goes.
    grid[4] = map.clone();
    let id = crate::maps::id_of(&map.to_raw()).unwrap();
    assert!(crate::crafting::craft(&grid, 3, &shared.maps.full([id].into_iter())).is_none());
}
