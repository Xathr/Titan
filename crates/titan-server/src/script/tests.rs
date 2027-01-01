use std::sync::Arc;

use super::*;
use crate::nbt::Tag;

pub fn flat(dir: Option<&std::path::Path>) -> Arc<Shared> {
    let config = crate::config::Config { world_dir: dir.map(std::path::Path::to_path_buf).unwrap_or_default(), world_type: "flat".to_owned(), online_mode: false, plugins: false, spawn_monsters: false, spawn_animals: false, ..Default::default() };
    let shared = Shared::new(config, Default::default()).unwrap().with_nether().unwrap();
    shared.scoreboard.add_objective(&shared.players, "n", "dummy", "n").unwrap();
    shared
}

pub fn player(shared: &Arc<Shared>, name: &str, at: V3) -> uuid::Uuid {
    let slot = shared.players.reserve(uuid::Uuid::from_u128(name.len() as u128 + 77), name, shared.next_entity_id()).unwrap();
    let _ = slot.announce();
    slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some(at), rotation: Some((90.0, 0.0)), on_ground: true });
    let who = slot.uuid();
    std::mem::forget(slot);
    who
}

/// What a command came to for the server: its number, or what went wrong.
pub fn say(shared: &Arc<Shared>, line: &str) -> Result<i32, String> {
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

/// The audit of the commands: with `TITAN_AUDIT` set to a file of command lines (one of each
/// form the game's own command tree has), each is run as an operator and what came of it is
/// written beside the file, so the forms Titan does not take can be read off. Does nothing otherwise.
#[test]
fn every_form_of_every_command_is_tried() {
    let Some(file) = std::env::var_os("TITAN_AUDIT") else { return };
    let lines = std::fs::read_to_string(&file).unwrap();
    let shared = flat(None);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    for setup in ["scoreboard objectives add obj dummy", "team add red", "bossbar add test:x \"x\"", "summon pig 2 -60 0 {Tags:[\"p\"],NoAI:1b}", "data merge storage test:x {foo:1}", "stopwatch create test:x", "scoreboard players set Amy obj 1", "setblock 0 -60 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",count:3}]}", "gamemode spectator Amy"] {
        let _ = say(&shared, setup);
    }
    let mut out = String::new();
    for line in lines.lines().filter(|l| !l.trim().is_empty()) {
        // (The chest and the pig are put back if a command took them away.)
        if shared.world.block_at(0, -60, 0).is_some_and(|b| shared.world.blocks().name_of(b) != "chest") {
            let _ = say(&shared, "setblock 0 -60 0 chest{Items:[{Slot:0b,id:\"minecraft:stone\",count:3}]}");
        }
        if shared.mobs.seen().iter().all(|m| m.kind != "pig") {
            let _ = say(&shared, "summon pig 2 -60 0 {Tags:[\"p\"],NoAI:1b}");
        }
        let ctx = crate::commands::Context { players: &shared.players, name: "Amy", world: &shared.world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::commands::run(line, &ctx))).unwrap_or_else(|_| vec!["! PANIC".to_owned()]);
        let first = said.first().cloned().unwrap_or_default().replace(['\n', '\t'], " ");
        out.push_str(&format!("{}\t{line}\t{first}\n", if first.starts_with('!') { "ERR" } else { "ok" }));
    }
    std::fs::write(std::path::Path::new(&file).with_extension("out"), out).unwrap();
}

#[test]
fn the_newer_commands_and_forms_are_taken() {
    let shared = flat(None);
    let amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let said = |line: &str| titan_protocol::text::strip_codes(&run(&Source::server(&shared, "Server"), line).lines.join(" "));
    // `/item`: one thing after another (`replace`), round and round (`fill`), or the rest emptied (`override`).
    say(&shared, "setblock 2 -60 2 chest").unwrap();
    assert_eq!(say(&shared, "item replace block 2 -60 2 container.* with stone 3"), Ok(1), "one stack, so one slot");
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.* stone"), Ok(3));
    assert_eq!(say(&shared, "item fill block 2 -60 2 container.* with dirt 2"), Ok(27));
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.* dirt"), Ok(54));
    say(&shared, "setblock 4 -60 2 chest{Items:[{Slot:0b,id:\"minecraft:diamond\",count:5},{Slot:9b,id:\"minecraft:emerald\",count:1}]}").unwrap();
    // (The two things the other chest holds, and nothing in the slots after them.)
    assert!(say(&shared, "item override block 2 -60 2 container.* from block 4 -60 2 container.*").is_ok());
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.* *"), Ok(6));
    assert_eq!((say(&shared, "execute if items block 2 -60 2 container.0 diamond"), say(&shared, "execute if items block 2 -60 2 container.1 emerald")), (Ok(5), Ok(1)));
    // What is taken from somewhere may be changed on the way.
    assert!(say(&shared, "item replace block 2 -60 2 container.5 from block 4 -60 2 container.0 {function:\"set_count\",count:9}").is_ok());
    assert_eq!(say(&shared, "execute if items block 2 -60 2 container.5 diamond"), Ok(9));
    assert!(said("item replace block 2 -60 2 container.6 from block 4 -60 2 container.20").starts_with("! The source does not have"));
    assert!(said("item shuffle block 2 -60 2 container.0 with stone").starts_with("! shuffle? Use replace, fill, override or modify"));
    // `/execute if slots` counts the slots named; a predicate may be written out there and then.
    assert_eq!(say(&shared, "execute if slots block 2 -60 2 container.*"), Ok(27));
    assert_eq!(say(&shared, "execute if slots block 2 -60 2 container.3"), Ok(1));
    assert!(say(&shared, "execute if predicate {condition:\"minecraft:random_chance\",chance:1} run seed").is_ok());
    assert!(say(&shared, "execute if predicate {condition:\"minecraft:random_chance\",chance:0} run seed").is_err());
    assert!(say(&shared, "execute unless predicate {condition:\"minecraft:random_chance\",chance:0} run seed").is_ok());
    // `/compute`: a number as loot tables work theirs out, and into data with `data modify … compute`.
    assert_eq!(say(&shared, "compute default integer 7"), Ok(7));
    assert_eq!(say(&shared, "compute default float 2.5 4"), Ok(10));
    assert_eq!(say(&shared, "compute entity Amy integer {type:\"minecraft:constant\",value:3}"), Ok(3));
    assert!((2..=5).contains(&say(&shared, "compute block 2 -60 2 integer {type:\"minecraft:uniform\",min:2,max:5}").unwrap()));
    assert!(said("compute default float 2.5").contains("taken as"), "{}", said("compute default float 2.5"));
    assert!(said("compute default integer t:none").starts_with("! There is no number provider"));
    say(&shared, "data modify storage t:s n set compute default integer 12").unwrap();
    assert_eq!(say(&shared, "data get storage t:s n"), Ok(12));
    // `/posteffect`: what a player's game draws its screen with.
    assert_eq!(said("posteffect add Amy creeper"), "Added post effect minecraft:creeper to Amy");
    assert!(said("posteffect add Amy minecraft:creeper").starts_with("! Player already has"));
    assert_eq!(say(&shared, "posteffect add Amy t:blur"), Ok(1));
    assert_eq!(said("posteffect list Amy"), "Player Amy has 2 post effect(s): minecraft:creeper, t:blur");
    assert_eq!(said("posteffect remove Amy creeper"), "Removed post effect minecraft:creeper from Amy");
    assert_eq!(said("posteffect clear Amy"), "Removed all post effects from Amy");
    assert!(said("posteffect clear Amy").starts_with("! Player does not have any"));
    assert_eq!(said("posteffect list Amy"), "Player Amy does not have any post effects");
    // A team may keep its deaths to itself, or from itself.
    say(&shared, "team add red").unwrap();
    say(&shared, "team join red Amy").unwrap();
    say(&shared, "team modify red deathMessageVisibility hideForOtherTeams").unwrap();
    let (_, red) = shared.scoreboard.team_of("Amy").unwrap();
    assert!(red.tells_of_death("Amy") && !red.tells_of_death("Bob"));
    say(&shared, "team modify red deathMessageVisibility hideForOwnTeam").unwrap();
    let (_, red) = shared.scoreboard.team_of("Amy").unwrap();
    assert!(!red.tells_of_death("Amy") && red.tells_of_death("Bob"));
    assert!(said("team modify red deathMessageVisibility sometimes").starts_with("! Use one of"));
    let _ = amy;
}

#[test]
fn a_shulker_keeps_its_colour() {
    let shared = flat(None);
    say(&shared, "summon shulker 5 -60 5 {Color:5b,Tags:[\"dyed\"]}").unwrap();
    say(&shared, "summon shulker 9 -60 5 {Tags:[\"plain\"]}").unwrap();
    let said = |line: &str| run(&Source::server(&shared, "Server"), line).lines.join(" ");
    assert!(said("data get entity @e[tag=dyed,limit=1] Color").ends_with("5b"), "{}", said("data get entity @e[tag=dyed,limit=1] Color"));
    assert!(said("data get entity @e[tag=plain,limit=1] Color").ends_with("16b"));
    say(&shared, "data merge entity @e[tag=plain,limit=1] {Color:0b}").unwrap();
    assert!(said("data get entity @e[tag=plain,limit=1] Color").ends_with("0b"));
}

#[test]
fn scoreboard_lines_are_styled_by_command() {
    let shared = flat(None);
    player(&shared, "Amy", (2.5, -60.0, 2.5));
    say(&shared, "scoreboard objectives add shown dummy").unwrap();
    say(&shared, "scoreboard players set Amy shown 4").unwrap();
    let run = |line: &str| run(&Source::server(&shared, "Server"), line).lines.join(" ");
    assert_eq!(run("scoreboard objectives modify shown numberformat styled {color:\"gold\"}"), "Changed the default number format of objective shown");
    assert_eq!(run("scoreboard objectives modify shown numberformat"), "Cleared the default number format of objective shown");
    assert_eq!(run("scoreboard objectives modify shown displayautoupdate true"), "Enabled display auto-update for objective shown");
    assert!(run("scoreboard objectives modify shown numberformat wavy").starts_with("! A number format is"));
    assert_eq!(run("scoreboard players display name Amy shown The Bold"), "Changed the display name for Amy in [shown]");
    assert_eq!(run("scoreboard players display numberformat @a shown fixed top"), "Changed the number format for Amy in [shown]");
    assert_eq!(run("scoreboard players display numberformat Amy shown"), "Cleared the number format for Amy in [shown]");
    assert_eq!(run("scoreboard players display name Amy shown"), "Cleared the display name for Amy in [shown]");
    assert!(run("scoreboard players display name Amy nothing x").starts_with("! There is no objective"));
    assert_eq!(say(&shared, "scoreboard players get Amy shown"), Ok(4));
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
    // (An id that begins with a digit is no place.)
    assert_eq!(say(&shared, "tp 1c2e8a90-0000-4000-8000-000000000001 20 -60 20"), Err("! No entity was found".to_owned()));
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
    assert_eq!(say(&shared, "attribute Amy luck get"), Ok(0));
    // A creature's own armour and blow are what its kind is born with, until they are set to something else.
    say(&shared, "summon zombie 4 -60 4 {Tags:[z],NoAI:1b,attributes:[{id:\"minecraft:armor\",base:2.0},{id:\"minecraft:attack_damage\",base:3.0}]}").unwrap();
    assert_eq!(say(&shared, "attribute @e[tag=z,limit=1] armor get"), Ok(2));
    assert_eq!(say(&shared, "attribute @e[tag=z,limit=1] attack_damage get"), Ok(3));
    say(&shared, "attribute @e[tag=z,limit=1] armor base set 0").unwrap();
    assert_eq!(say(&shared, "attribute @e[tag=z,limit=1] armor get"), Ok(0));
    assert!(say(&shared, "attribute @e[tag=c,limit=1] luck get").unwrap_err().contains("has no attribute"));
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

/// What packs say about loot, in the game's words of now and of before: tables that stand in for the
/// game's, modifiers, conditions and numbers.
#[test]
fn packs_loot_modifiers_and_predicates_work_in_both_spellings() {
    let dir = std::env::temp_dir().join(format!("titan-loot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let at = dir.join("datapacks/one").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write("pack.mcmeta", "{}");
    write("data/minecraft/loot_table/blocks/stone.json", r#"{"type":"minecraft:block","pools":[{"entries":[{"type":"minecraft:alternatives","children":[{"type":"minecraft:item","name":"minecraft:stone","condition":{"type":"minecraft:reference","name":"minecraft:tool/can_silk_touch"}},{"type":"minecraft:item","name":"minecraft:diamond","modifier":{"type":"minecraft:set_count","count":70}}]}],"rolls":1}]}"#);
    write("data/minecraft/loot_table/entities/pig.json", r##"{"pools":[{"rolls":1,"entries":[{"type":"item","name":"emerald"}],"conditions":[{"condition":"killed_by_player"}]},{"rolls":1,"entries":[{"type":"item","name":"stick"}],"condition":{"type":"entity_properties","entity":"this","predicate":{"entity_type":"#t:farm","entity_tags":{"any_of":["mine"]}}}}]}"##);
    write("data/minecraft/loot_table/chests/simple_dungeon.json", r##"{"pools":[{"rolls":{"type":"uniform","min":3,"max":3},"entries":[{"type":"tag","items":"#minecraft:planks","expand":true}]}]}"##);
    write("data/t/tags/entity_type/farm.json", r#"{"values":["pig","cow"]}"#);
    write("data/t/item_modifier/fine.json", r#"[{"type":"set_enchantments","enchantments":{"sharpness":3}},{"type":"set_name","name":{"text":"Fine","color":"gold"}},{"type":"set_lore","lore":["one","two"],"mode":"append"},{"function":"set_damage","damage":0.5}]"#);
    write("data/t/predicate/fine.json", r##"{"type":"entity_properties","entity":"this","predicate":{"slots":{"weapon.mainhand":{"items":"#swords","predicates":{"enchantments":[{"enchantments":"sharpness","levels":{"min":3}}],"damage":{"damage":{"min":700}}}}}}}"##);
    write("data/t/predicate/sum.json", r#"{"type":"int_value_check","value":{"type":"add","inputs":[1,{"type":"mul","inputs":[2,3]},{"type":"storage","storage":"t:s","path":"n","fallback":0}]},"test":{"min":17,"max":17}}"#);
    write("data/t/predicate/here.json", r#"{"type":"location_check","offsetY":-1,"predicate":{"block":{"blocks":"grass_block"},"dimension":"overworld","position":{"y":{"max":0}}}}"#);
    let shared = flat(Some(&dir));
    let lying = || {
        let mut all: Vec<(String, u32)> = shared.drops.seen().iter().filter_map(|d| shared.drops.stack(d.0)).map(|s| (crate::container::item_of(&s).and_then(crate::drops::item_name).unwrap_or("").to_owned(), crate::drops::count_of(&s))).collect();
        all.sort();
        say(&shared, "kill @e[type=item]").unwrap();
        all
    };
    let of = |n: &str, c: u32| (n.to_owned(), c);
    // A block a command breaks, and one with silk touch.
    say(&shared, "setblock 0 -50 0 stone").unwrap();
    say(&shared, "setblock 0 -50 0 air destroy").unwrap();
    assert_eq!(lying(), [of("diamond", 6), of("diamond", 64)]);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    say(&shared, "item replace entity Amy weapon with diamond_pickaxe[enchantments={silk_touch:1}]").unwrap();
    say(&shared, "setblock 0 -50 0 stone").unwrap();
    say(&shared, "execute as Amy run loot spawn 0 -50 0 mine 0 -50 0").unwrap();
    assert_eq!(lying(), [of("stone", 1)]);
    // Creatures: killed by nobody, and by a player.
    say(&shared, "summon pig 3 -60 3 {Tags:[\"mine\"]}").unwrap();
    say(&shared, "summon pig 5 -60 5").unwrap();
    say(&shared, "execute as Amy run loot spawn 0 -50 0 kill @e[type=pig,tag=!mine,limit=1]").unwrap();
    assert_eq!(lying(), [of("emerald", 1)]);
    say(&shared, "kill @e[type=pig]").unwrap();
    assert_eq!(lying(), [of("stick", 1)]);
    // A chest: three kinds of planks, scattered.
    let chest = loot::chest(&shared, "chests/simple_dungeon", 1, (0, 0, 0), 27);
    assert_eq!((chest.len(), chest.iter().filter(|s| crate::drops::count_of(s) == 1).count()), (27, 3));
    // Modifiers and what predicates make of the outcome.
    say(&shared, "item replace entity Amy weapon with diamond_sword").unwrap();
    assert!(say(&shared, "execute as Amy if predicate t:fine").is_err());
    assert_eq!(say(&shared, "item modify entity Amy weapon.mainhand t:fine"), Ok(1));
    assert_eq!(say(&shared, "execute as Amy if predicate t:fine"), Ok(1));
    let held = |path: &str| say(&shared, &format!("data get entity Amy SelectedItem.{path}"));
    assert_eq!((held("components.\"minecraft:damage\""), held("components.\"minecraft:enchantments\".\"minecraft:sharpness\"")), (Ok(780), Ok(3)));
    assert_eq!(say(&shared, "item modify entity Amy weapon.mainhand {type:\"set_lore\",lore:[\"zero\"],mode:\"insert\",offset:0}"), Ok(1));
    assert_eq!(held("components.\"minecraft:lore\""), Ok(3));
    assert_eq!(say(&shared, "item modify entity Amy weapon.mainhand {function:\"set_count\",count:{type:\"uniform\",min:0,max:0}}"), Ok(1));
    assert!(say(&shared, "item modify entity Amy weapon.mainhand t:fine").is_err(), "nothing there now");
    assert!(say(&shared, "item modify entity Amy weapon.mainhand t:none").unwrap_err().contains("Unknown item modifier"));
    say(&shared, "setblock 4 -60 4 chest").unwrap();
    say(&shared, "item replace block 4 -60 4 container.2 with stone 5").unwrap();
    assert_eq!(say(&shared, "item modify block 4 -60 4 container.2 {type:\"set_count\",count:-2,add:true}"), Ok(1));
    assert_eq!(say(&shared, "data get block 4 -60 4 Items[0].count"), Ok(3));
    // Numbers, and places.
    assert!(say(&shared, "execute if predicate t:sum").is_err());
    say(&shared, "data merge storage t:s {n:10}").unwrap();
    assert_eq!(say(&shared, "execute if predicate t:sum"), Ok(1));
    assert_eq!(say(&shared, "execute positioned 8 -60 8 if predicate t:here"), Ok(1));
    assert!(say(&shared, "execute positioned 8 -50 8 if predicate t:here").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every table of the game's can be read: nothing it names is missing, and no word of it is unknown.
#[test]
fn every_table_of_the_games_is_understood() {
    let shared = flat(None);
    let names: std::collections::HashSet<&str> = loot::game_names().collect();
    assert!(names.len() > 1400 && names.iter().all(|n| loot::named(n, &loot::Case::at(&shared, (0.0, 0.0, 0.0))).is_some()));
    fn go(v: &serde_json::Value, see: &mut dyn FnMut(&serde_json::Map<String, serde_json::Value>)) {
        match v {
            serde_json::Value::Object(o) => {
                see(o);
                o.values().for_each(|v| go(v, see));
            }
            serde_json::Value::Array(l) => l.iter().for_each(|v| go(v, see)),
            _ => {}
        }
    }
    for line in include_str!("../../data/loot_tables.txt").lines() {
        let (name, table) = line.split_once(' ').unwrap();
        go(&serde_json::from_str(table).unwrap(), &mut |o| {
            let text = |k: &str| o.get(k).and_then(serde_json::Value::as_str);
            match text("type") {
                Some("item") => assert!(crate::drops::item_named(text("name").unwrap()).is_some(), "{name}: {o:?}"),
                Some("loot_table") => assert!(text("value").is_none_or(|t| names.contains(t)), "{name}: {o:?}"),
                _ => {}
            }
        });
    }
    // Every block that is there to be broken has one, or takes another's.
    let blocks = shared.world.blocks();
    let missing: Vec<&str> = include_str!("../../data/block_states.txt").lines().filter_map(|l| l.split(' ').nth(1)).filter(|n| {
        !names.contains(format!("blocks/{n}").as_str()) && !names.contains(format!("blocks/{}", n.replacen("wall_", "", 1)).as_str()) && crate::mining::breakable(n) && blocks.state_of(n).is_some_and(|s| blocks.liquid_of(s).is_none())
    }).collect();
    println!("{missing:?}");
    assert!(missing.len() < 20, "{missing:?}");
}

/// Blocks, creatures and chests give what their tables say.
#[test]
fn blocks_creatures_and_chests_give_what_their_tables_say() {
    let shared = flat(None);
    let stack = |n: &str| crate::menu::Stack::new(crate::drops::item_named(n).unwrap(), 1);
    let with = |n: &str, e: &str, l: i32| crate::enchant::replace(&stack(n), &[(crate::enchant::named(e).unwrap().id, l)]);
    let sum = |spec: &str, tool: Option<&crate::menu::Stack>, times: u32| {
        let state = shared.world.blocks().parse_state(spec).unwrap();
        let mut all: std::collections::BTreeMap<&str, u32> = std::collections::BTreeMap::new();
        for _ in 0..times {
            for s in loot::block(&shared, (0, 0, 0), state, tool, None, None) {
                *all.entry(crate::container::item_of(&s).and_then(crate::drops::item_name).unwrap()).or_default() += crate::drops::count_of(&s);
            }
        }
        all.into_iter().collect::<Vec<_>>()
    };
    let pick = stack("diamond_pickaxe");
    assert_eq!(sum("stone", None, 1), [("cobblestone", 1)]);
    assert_eq!((sum("bookshelf", None, 1), sum("glass", None, 1), sum("bedrock", None, 1)), (vec![("book", 3)], vec![], vec![]));
    assert_eq!(sum("glass", Some(&with("diamond_pickaxe", "silk_touch", 1)), 1), [("glass", 1)]);
    assert_eq!((sum("oak_leaves", Some(&stack("shears")), 1), sum("cobweb", None, 1)), (vec![("oak_leaves", 1)], vec![("string", 1)]));
    assert_eq!((sum("wall_torch", None, 1), sum("oak_wall_sign", None, 1)), (vec![("torch", 1)], vec![("oak_sign", 1)]));
    assert_eq!((sum("snow[layers=3]", Some(&stack("iron_shovel")), 1), sum("snow[layers=3]", None, 1)), (vec![("snowball", 3)], vec![]));
    assert_eq!(sum("oak_slab[type=double]", None, 1), [("oak_slab", 2)]);
    let near = |got: Vec<(&str, u32)>, what: &str, want: std::ops::Range<u32>| {
        let n = got.iter().find(|g| g.0 == what).map_or(0, |g| g.1);
        assert!(want.contains(&n), "{what}: {n} not in {want:?}");
    };
    // Fortune: a coal ore gives 2.2 at the third level; and huge mushrooms are mostly empty.
    near(sum("coal_ore", Some(&pick), 1000), "coal", 1000..1001);
    near(sum("coal_ore", Some(&with("diamond_pickaxe", "fortune", 3)), 2000), "coal", 4050..4750);
    near(sum("brown_mushroom_block", None, 3000), "brown_mushroom", 800..1200);
    near(sum("wheat[age=7]", None, 1000), "wheat_seeds", 2450..2690);
    near(sum("oak_leaves", None, 4000), "oak_sapling", 140..265);
    // A creature's go by what it was like: a black sheep's wool, a small slime's ball, a cow on fire.
    let dead = |line: &str, change: &str| {
        say(&shared, line).unwrap();
        if !change.is_empty() {
            say(&shared, change).unwrap();
        }
        say(&shared, "kill @e[type=!player,type=!item]").unwrap();
        let mut all: Vec<&str> = shared.drops.seen().iter().filter_map(|d| shared.drops.stack(d.0)).filter_map(|s| crate::container::item_of(&s)).filter_map(crate::drops::item_name).collect();
        all.sort_unstable();
        let _ = say(&shared, "kill @e[type=item]");
        all
    };
    assert_eq!(dead("summon sheep 0 -60 0 {Color:15b}", ""), ["black_wool", "mutton"]);
    assert_eq!(dead("summon sheep 0 -60 0 {Color:15b,Sheared:1b}", ""), ["mutton"]);
    assert!(dead("summon cow 0 -60 0", "data merge entity @e[type=cow,limit=1] {Fire:200s}").contains(&"cooked_beef"));
    assert!(dead("summon slime 0 -60 0 {Size:3}", "").is_empty());
    // A chest: the same each time it is looked into, and another elsewhere.
    let first = loot::chest(&shared, "chests/desert_pyramid", 42, (10, 50, -3), 27);
    assert!(first.len() == 27 && first == loot::chest(&shared, "chests/desert_pyramid", 42, (10, 50, -3), 27) && first != loot::chest(&shared, "chests/desert_pyramid", 42, (11, 50, -3), 27));
    let chests: Vec<crate::menu::Stack> = (0..200).flat_map(|i| loot::chest(&shared, "chests/simple_dungeon", 7, (i, 30, 0), 27)).map(|s| crate::menu::Stack::from_raw(&s)).collect();
    let books: Vec<_> = chests.iter().filter(|s| s.item == stack("enchanted_book").item).collect();
    assert!(!books.is_empty() && books.iter().all(|b| crate::enchant::of(b).len() == 1));
    say(&shared, "setblock 3 -58 3 chest{LootTable:\"minecraft:chests/simple_dungeon\"}").unwrap();
    assert!(shared.world.entities().chest((3, -58, 3)).unwrap().iter().any(|s| crate::drops::count_of(s) > 0));
    let disc = (0..300).filter(|i| loot::chest(&shared, "chests/igloo_chest", 7, (*i, 30, 0), 27).iter().any(|s| crate::container::item_of(s) == crate::drops::item_named("music_disc_flurry"))).count();
    assert!((60..125).contains(&disc), "{disc}");
}

/// Objectives that follow statistics and what a player has, teams' kills, and who struck whom.
#[test]
fn objectives_follow_statistics_and_attackers_are_remembered() {
    let shared = flat(None);
    let add = |name: &str, what: &str| say(&shared, &format!("scoreboard objectives add {name} {what}"));
    for (name, what) in [("dug", "minecraft.mined:minecraft.stone"), ("made", "crafted:stick"), ("jumps", "minecraft.custom:minecraft.jump"), ("pigs", "minecraft.killed:minecraft.pig"), ("red", "teamkill.red"), ("food", "food")] {
        add(name, what).unwrap();
    }
    assert!(add("x", "minecraft.mined:minecraft.nothing").is_err() && add("x", "teamkill.pinkish").is_err() && add("x", "rubbish").is_err());
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    player(&shared, "Bertha", (2.5, -60.0, 0.5));
    let (amy, id) = (shared.players.uuid_of("Amy").unwrap().0, shared.players.everyone().iter().find(|p| p.2 == "Amy").unwrap().1);
    let stats = &shared.statistics;
    let scored = |o: &str| shared.scoreboard.get("Amy", o);
    let tell = || stats.tell(&shared.scoreboard, &shared.players);
    tell();
    let stone = crate::statistics::stat_named("minecraft.mined:minecraft.stone").unwrap();
    stats.add(amy, stone.0, stone.1, 2);
    stats.item(amy, crate::statistics::kind::CRAFTED, crate::drops::item_named("stick"), 4);
    stats.one(amy, "jump");
    stats.one(amy, "bell_ring");
    say(&shared, "team add red").unwrap();
    say(&shared, "team modify red color red").unwrap();
    say(&shared, "summon pig 1 -60 1").unwrap();
    say(&shared, "team join red @e[type=pig]").unwrap();
    let pig = shared.mobs.seen()[0].id;
    assert!(shared.mobs.attack_with(&shared, (0.5, -60.0, 0.5), (amy, id), pig, 2.0, &crate::menu::Stack::EMPTY, 0.0, 0.0));
    assert_eq!(say(&shared, "execute as @e[type=pig] on attacker if entity @s[name=Amy]"), Ok(1));
    for _ in 0..30 {
        shared.advance_world();
    }
    assert!(shared.mobs.hurt_for_test(&shared, pig, (amy, id), 50.0));
    tell();
    assert_eq!((scored("dug"), scored("made"), scored("jumps"), scored("pigs"), scored("red")), (Some(2), Some(4), Some(1), Some(1), Some(1)));
    assert!(say(&shared, "scoreboard players set Amy food 3").unwrap_err().contains("read-only"));
    assert_eq!(stats.named(amy, "minecraft.custom:minecraft.mob_kills"), Some(1));
    // Forgotten after five seconds.
    say(&shared, "summon cow 1 -60 1").unwrap();
    let cow = shared.mobs.seen()[0].id;
    shared.script.struck(cow, id, true, shared.world_ticks());
    assert_eq!(say(&shared, "execute as @e[type=cow] on attacker if entity @s"), Ok(1));
    for _ in 0..101 {
        shared.advance_world();
    }
    assert!(say(&shared, "execute as @e[type=cow] on attacker if entity @s").is_err());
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
    write("data/t/tags/point_of_interest_type/books.json", r#"{"values":["minecraft:librarian","minecraft:cartographer"]}"#);
    write("data/t/tags/worldgen/feature/mine.json", r#"{"values":["minecraft:oak"]}"#);
    write("data/t/predicate/amy.json", r#"{"condition":"minecraft:entity_scores","entity":"this","scores":{"n":{"min":3}}}"#);
    write("data/t/loot_table/x.json", r#"{"pools":[{"rolls":2,"entries":[{"type":"item","name":"stick","functions":[{"function":"set_count","count":3}]}]}]}"#);
    write("data/t/recipe/gem.json", r##"{"type":"minecraft:crafting_shaped","pattern":["GG","G "],"key":{"G":"#t:gems"},"result":{"id":"dragon_egg"}}"##);
    write("data/t/advancement/seen.json", r#"{"criteria":{"x":{"trigger":"minecraft:impossible"}},"rewards":{"function":"t:reward"}}"#);
    write("data/t/function/reward.mcfunction", "scoreboard players set @s n 42\n");
    let shared = flat(Some(&dir));
    let packs = shared.script.packs();
    assert_eq!((packs.list.len(), packs.functions.len()), (1, 7));
    // `/datapack create`: a new, empty pack in the world's folder, in use at once.
    assert_eq!(say(&shared, "datapack create \"mine\" \"My own pack\""), Ok(1));
    assert!(dir.join("datapacks/mine/pack.mcmeta").exists() && dir.join("datapacks/mine/data").is_dir());
    assert!(shared.script.packs().list.iter().any(|p| p.0 == "mine" && p.1));
    assert!(say(&shared, "datapack create mine again").unwrap_err().contains("already exists"));
    assert!(say(&shared, "datapack create \"Bad Name\" x").unwrap_err().contains("Invalid characters"));
    let packs = shared.script.packs();
    // The rarer lists are kept too: kinds of point of interest, and the generator's features.
    assert_eq!(packs.tag("point_of_interest_type", "t:books"), Some(vec!["librarian".to_owned(), "cartographer".to_owned()]));
    assert_eq!(packs.tag("worldgen/feature", "t:mine"), Some(vec!["oak".to_owned()]));
    // `/locate poi #t:books` goes by it: a lectern is found, a bell is not.
    shared.edit_block((20, -60, 5), shared.world.blocks().state_of("bell").unwrap()).unwrap();
    {
        let ctx = crate::commands::Context { players: &shared.players, name: crate::commands::CONSOLE, world: &shared.world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: Some(&shared), op: true, source: None };
        let locate = |line: &str| crate::commands::run(line, &ctx).join(" ");
        assert!(locate("locate poi #t:books").contains("Could not find"), "{}", locate("locate poi #t:books"));
        shared.edit_block((6, -60, 0), shared.world.blocks().state_of("lectern").unwrap()).unwrap();
        assert!(locate("locate poi #t:books").contains("6 -60 0"), "{}", locate("locate poi #t:books"));
    }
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
    // The two the server places itself.
    assert_eq!(say(&shared, "place feature end_podium_active 18 202 -14"), Ok(1));
    assert_eq!(say(&shared, "execute if block 18 205 -14 bedrock if block 19 202 -14 end_portal if block 18 204 -15 wall_torch"), Ok(1));
    assert_eq!(say(&shared, "place feature end_podium_inactive 18 202 -14"), Ok(1));
    assert_eq!(say(&shared, "execute if block 19 202 -14 air"), Ok(1));
    assert_eq!(say(&shared, "place feature bonus_chest 0 201 0"), Ok(1));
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
        hex(&p::Commands { commands: crate::commands::tree_for(&shared, 4, "") }),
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
        shared.tick_furnaces();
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
        let next = shared.maps.finished(&made.stack);
        assert!(!crate::crafting::unfinished_map(&next));
        assert_ne!(crate::maps::id_of(&next.to_raw()), crate::maps::id_of(&map.to_raw()));
        map = next;
    }
    // Four times is as far as it goes.
    grid[4] = map.clone();
    let id = crate::maps::id_of(&map.to_raw()).unwrap();
    assert!(crate::crafting::craft(&grid, 3, &shared.maps.full([id].into_iter())).is_none());
}

#[test]
fn dialogs_are_shown_by_name_or_written_out_and_cleared() {
    let shared = flat(None);
    assert!(say(&shared, "dialog show @a server_links").is_err(), "nobody is here");
    player(&shared, "Anna", (0.5, -60.0, 0.5));
    assert_eq!(say(&shared, "dialog show @a minecraft:server_links"), Ok(1));
    assert_eq!(say(&shared, "dialog show Anna {type:\"minecraft:notice\",title:\"Hello\"}"), Ok(1));
    assert!(say(&shared, "dialog show @a no_such_dialog").unwrap_err().contains("no dialog"));
    assert!(say(&shared, "dialog show @a {type:").is_err());
    assert_eq!(say(&shared, "dialog clear @a"), Ok(1));
    assert!(say(&shared, "dialog dance @a").is_err());
}

#[test]
fn effects_are_given_to_creatures_as_to_players() {
    let shared = flat(None);
    player(&shared, "Anna", (0.5, -60.0, 0.5));
    shared.mobs.summon(&shared, "cow", (3.5, -60.0, 3.5));
    let cow = shared.mobs.state_ids_for_tests()[0];
    let health = |shared: &crate::state::Shared| shared.mobs.seen_health(cow).unwrap();
    let before = health(&shared);
    // Instant damage takes six points from a cow at once; the player is counted too.
    assert_eq!(say(&shared, "effect give @e[type=cow] instant_damage"), Ok(1));
    assert!((before - health(&shared) - 6.0).abs() < 0.01, "{} then {}", before, health(&shared));
    assert_eq!(say(&shared, "effect give @e speed 10 2"), Ok(2));
    assert!(say(&shared, "effect give @e[type=cow] no_such_effect").is_err());
    // The last number is the game's amplifier: 0 is level I, 1 level II.
    let run = |line: &str| crate::commands::run(line, &crate::commands::Context { players: &shared.players, name: crate::commands::CONSOLE, world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None });
    assert!(run("effect give Anna speed 10")[0].contains("speed 1 "));
    assert!(run("effect give Anna speed 10 1")[0].contains("speed 2 "));
    assert!(run("effect give Anna speed infinite 255 true")[0].contains("speed 256 "));
    assert!(run("effect give Anna speed 0")[0].starts_with("! "));
    assert!(run("effect give Anna speed 10 1 perhaps")[0].starts_with("! "));
}

#[test]
fn whispers_and_transfers_take_selectors() {
    let shared = flat(None);
    player(&shared, "Anna", (0.5, -60.0, 0.5));
    player(&shared, "Bob", (3.5, -60.0, 0.5));
    let ctx = crate::commands::Context { players: &shared.players, name: crate::commands::CONSOLE, world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None };
    let run = |line: &str| crate::commands::run(line, &ctx);
    // Each one a selector picks is whispered to, or sent on; a selector that picks nobody says so.
    assert_eq!(run("msg @a hello there").len(), 2, "{:?}", run("msg @a hello there"));
    let one = run("tell @a[name=!Anna] psst");
    assert!(one.len() == 1 && one[0].contains("Bob"), "{one:?}");
    assert!(run("msg @a[name=Nobody] hello")[0].contains("@a[name=Nobody]"));
    let sent = run("transfer example.org 25565 @a[name=Bob]");
    assert!(sent.len() == 1 && sent[0].contains("Bob") && sent[0].contains("example.org:25565"), "{sent:?}");
    assert_eq!(run("transfer example.org 25565 @a").len(), 2);
}

#[test]
fn kick_takes_a_selector() {
    let shared = flat(None);
    player(&shared, "Anna", (0.5, -60.0, 0.5));
    player(&shared, "Bob", (3.5, -60.0, 0.5));
    let ctx = crate::commands::Context { players: &shared.players, name: crate::commands::CONSOLE, world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None };
    let lines = crate::commands::run("kick @a[name=!Anna] off you go", &ctx);
    assert!(lines.len() == 1 && lines[0].contains("Bob") && lines[0].contains("off you go"), "{lines:?}");
    assert!(crate::commands::run("kick @a[name=Nobody]", &ctx)[0].contains("@a[name=Nobody]"));
    assert_eq!(crate::commands::run("kick @a", &ctx).len(), 2);
}

#[test]
fn locate_finds_points_of_interest() {
    let shared = flat(None);
    player(&shared, "Anna", (0.5, -60.0, 0.5));
    let ctx = crate::commands::Context { players: &shared.players, name: "Anna", world: &shared.world, position: (0.5, -60.0, 0.5), stats: None, latency: None, server: Some(&shared), op: true, source: None };
    let run = |line: &str| crate::commands::run(line, &ctx).join(" ");
    assert!(run("locate poi meeting").contains("Could not find"));
    let blocks = shared.world.blocks();
    shared.edit_block((20, -60, 5), blocks.state_of("bell").unwrap()).unwrap();
    shared.edit_block((6, -60, 0), blocks.state_of("composter").unwrap()).unwrap();
    assert!(run("locate poi meeting").contains("20 -60 5"), "{}", run("locate poi meeting"));
    assert!(run("locate poi minecraft:farmer").contains("6 -60 0"));
    // A tag takes whichever of its kinds is nearest.
    assert!(run("locate poi #village").contains("6 -60 0"));
    assert!(run("locate poi #acquirable_job_site").contains("6 -60 0"));
    assert!(run("locate poi nonsense").contains("no point of interest"));
}

#[test]
fn a_function_is_traced_and_the_servers_own_commands_answer_as_the_games() {
    let dir = std::env::temp_dir().join(format!("titan-trace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let at = dir.join("datapacks/one").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write("pack.mcmeta", "{\"pack\":{\"description\":\"x\",\"min_format\":100,\"max_format\":200}}");
    write("data/t/function/outer.mcfunction", "scoreboard objectives add traced dummy\nexecute unless block 0 -60 0 stone run function t:inner\nscoreboard players set a traced 4\nscoreboard players get nobody traced\n");
    write("data/t/function/inner.mcfunction", "scoreboard players add a traced 3\n");
    let shared = flat(Some(&dir));
    super::function::reload(&shared);
    let said = |line: &str| run(&Source::server(&shared, "Server"), line).lines;
    let done = said("debug function t:outer");
    let file = done[0].strip_prefix("Traced 4 command(s) from function 't:outer' to output file ").unwrap_or_else(|| panic!("{done:?}"));
    let path = std::path::Path::new("debug").join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir("debug");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..3], ["t:outer", "    [F] t:outer size=4", "        [C] scoreboard objectives add traced dummy"], "{text}");
    assert!(lines[3].starts_with("            [M] ") && lines[4] == "        [R = 1] scoreboard objectives add traced dummy", "{text}");
    let at = lines.iter().position(|l| l.starts_with("        [C] execute unless block")).unwrap();
    assert_eq!(lines[at + 1..at + 3], ["        [F] t:inner size=1", "            [C] scoreboard players add a traced 3"], "{text}");
    assert!(lines.iter().any(|l| l.contains("[E] ")), "{text}");
    assert_eq!(said("debug function t:nothing"), ["! There is no function t:nothing"]);
    assert_eq!(said("jfr start"), ["! Failed to start JFR profiling"]);
    *shared.published.lock().unwrap() = Some("127.0.0.1:25570".parse().unwrap());
    assert_eq!(said("publish"), ["! Local game is already hosted on port 25570"]);
    // They are for those with the leave the game asks: a command block has not.
    let block = Source { level: 2, ..Source::server(&shared, "@") };
    for line in ["perf start", "debug start", "publish", "jfr start"] {
        assert!(run(&block, line).lines[0].ends_with("cannot be run from here"), "{line}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn light_leaves_barriers_and_fire_behave_as_the_games() {
    let shared = flat(None);
    let blocks = shared.world.blocks();
    let put = |p, s: &str| shared.edit_block(p, blocks.parse_state(s).unwrap()).unwrap();
    let at = |p: (i32, i32, i32)| shared.world.block_at(p.0, p.1, p.2).unwrap();
    // Bone meal has a propagule hang from mangrove leaves, where there is room.
    put((0, -50, 0), "mangrove_leaves");
    assert_eq!(crate::nature::feed(&shared, (0, -50, 0)), Some(true));
    let hung = at((0, -51, 0));
    assert_eq!((blocks.name_of(hung), blocks.property(hung, "hanging"), blocks.property(hung, "age")), ("mangrove_propagule", Some("true"), Some("0")));
    assert_ne!(crate::nature::feed(&shared, (0, -50, 0)), Some(true));
    // Only somebody in creative gets at the water in a barrier.
    let wet = blocks.parse_state("barrier[waterlogged=true]").unwrap();
    assert!(crate::building::scoop(blocks, wet, false).is_none());
    assert_eq!(crate::building::scoop(blocks, wet, true).map(|s| s.1), Some("water_bucket"));
    put((2, -50, 0), "barrier");
    assert!(crate::building::pour(&shared, (2, -50, 0), at((2, -50, 0)), crate::fluid::Fluid::Water) && at((2, -50, 0)) == wet);
    // What burns sets light to candles, campfires and TNT it strikes.
    put((4, -60, 0), "candle[lit=false]");
    put((6, -60, 0), "campfire[lit=false,waterlogged=true]");
    put((8, -60, 0), "tnt");
    for x in [4, 6, 8] {
        crate::building::hit_by_fire(&shared, (x, -60, 0), (9, "small_fireball", (0.0, 0.0, 0.0)), None, 9);
    }
    assert_eq!((blocks.property(at((4, -60, 0)), "lit"), blocks.property(at((6, -60, 0)), "lit"), at((8, -60, 0))), (Some("true"), Some("false"), 0));
}

/// A command's answer, a test that does not hold being 0.
fn asked(shared: &Arc<Shared>, line: &str) -> Result<i32, String> {
    say(shared, line).or_else(|e| if e == "! Test failed" { Ok(0) } else { Err(e) })
}

/// The dragon, crystals, eyes of ender, knots, fangs and bobbers are found, moved, marked and
/// taken away like anything else, and `/summon` puts them where it is told.
#[test]
fn the_dragon_and_other_odd_ones_answer_to_commands() {
    let shared = flat(None);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    for kind in ["ender_dragon", "end_crystal", "eye_of_ender", "evoker_fangs"] {
        say(&format!("summon {kind} 8.5 -50 8.5 {{Tags:[a]}}")).unwrap_or_else(|e| panic!("{kind}: {e}"));
        assert_eq!(say(&format!("execute if entity @e[type={kind},tag=a,x=8.5,y=-50,z=8.5,distance=..0.1]")), Ok(1), "{kind}");
        assert_eq!(say(&format!("tag @e[type={kind}] add b")), Ok(1), "{kind}");
        say(&format!("tp @e[type={kind}] 20.5 -40 8.5")).unwrap();
        assert_eq!(say("execute if entity @e[tag=b,x=20.5,y=-40,z=8.5,distance=..0.1]"), Ok(1), "{kind}");
        say(&format!("data merge entity @e[type={kind},limit=1] {{CustomName:\"Odd\"}}")).unwrap();
        assert_eq!(say("execute if entity @e[name=Odd]"), Ok(1), "{kind}");
        assert_eq!(say(&format!("kill @e[type={kind}]")), Ok(1), "{kind}");
        assert_eq!(say(&format!("execute if entity @e[type={kind}]")), Ok(0), "{kind}");
    }
    say("summon ender_dragon 8.5 -40 8.5 {Health:50f,DragonPhase:10,Tags:[d]}").unwrap();
    assert_eq!(say("data get entity @e[tag=d,limit=1] Health"), Ok(50));
    assert_eq!(say("data get entity @e[tag=d,limit=1] DragonPhase"), Ok(10));
    // It hangs where it is.
    for t in 0..40 {
        shared.fight.tick(&shared, t);
    }
    assert_eq!(say("execute if entity @e[tag=d,x=8.5,y=-40,z=8.5,distance=..2]"), Ok(1));
    say("summon ender_dragon 40 -40 8.5").unwrap();
    assert_eq!(say("execute if entity @e[type=ender_dragon]"), Ok(2), "as many as are asked for");
    say("summon end_crystal 8.5 -50 8.5 {ShowBottom:0b,beam_target:[I;1,2,3]}").unwrap();
    assert_eq!(say("data get entity @e[type=end_crystal,limit=1] beam_target[2]"), Ok(3));
    // A knot hangs on its fence, whatever is tied there.
    say("setblock 3 -60 3 oak_fence").unwrap();
    say("summon leash_knot 3 -60 3 {Tags:[k]}").unwrap();
    for t in 0..210 {
        shared.mobs.tick(&shared, t);
    }
    assert_eq!(say("execute if entity @e[type=leash_knot,tag=k]"), Ok(1));
    assert_eq!(say("kill @e[tag=k]"), Ok(1));
    assert_eq!(say("execute if entity @e[type=leash_knot]"), Ok(0));
}

/// `/attribute` reaches all a creature has, and they do something.
#[test]
fn creatures_have_all_their_attributes() {
    let shared = flat(None);
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    say("summon zombie 4 -60 4 {Tags:[z]}").unwrap();
    let had = crate::attributes::ALL.iter().filter(|k| say(&format!("attribute @e[tag=z,limit=1] {} get", k.name)).is_ok()).count();
    assert_eq!(had, 29);
    assert_eq!(say("attribute @e[tag=z,limit=1] below_name_distance base get"), Ok(10));
    // One modifier after another goes on the same base, and a reset brings back what it was born with.
    say("attribute @e[tag=z,limit=1] follow_range modifier add a:a 5 add_value").unwrap();
    say("attribute @e[tag=z,limit=1] follow_range modifier add a:b 5 add_value").unwrap();
    assert_eq!(say("attribute @e[tag=z,limit=1] follow_range get"), Ok(45));
    say("attribute @e[tag=z,limit=1] follow_range base set 3").unwrap();
    assert_eq!(say("attribute @e[tag=z,limit=1] follow_range get"), Ok(13));
    say("attribute @e[tag=z,limit=1] follow_range base reset").unwrap();
    assert_eq!(say("attribute @e[tag=z,limit=1] follow_range base get"), Ok(35));
    // They are in its NBT, and read from it.
    say("attribute @e[tag=z,limit=1] gravity base set 0.02").unwrap();
    assert_eq!(say("data get entity @e[tag=z,limit=1] attributes[{id:\"minecraft:gravity\"}].base 100"), Ok(2));
    say("summon pig 8 -60 4 {Tags:[p],attributes:[{id:\"minecraft:safe_fall_distance\",base:100d}]}").unwrap();
    assert_eq!(say("attribute @e[tag=p,limit=1] safe_fall_distance get"), Ok(100));
    // Falling from high up hurts one pig and not the other.
    say("summon pig 12 -40 4 {Tags:[q]}").unwrap();
    say("tp @e[tag=p] 8 -40 4").unwrap();
    for t in 0..80 {
        shared.mobs.tick(&shared, t);
    }
    assert_eq!(say("data get entity @e[tag=p,limit=1] Health"), Ok(10));
    assert_eq!(say("execute if entity @e[tag=q]"), Ok(0));
}

/// What an item must have is asked with `[...]`: that a component is there at all (what all of
/// its kind have counts), is just so, or passes a test, or is not; and `!` takes one off.
#[test]
fn items_are_asked_for_and_made_by_their_components() {
    let shared = flat(None);
    let amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    say("item replace entity Amy weapon with diamond_sword[damage=5,enchantments={sharpness:3}]").unwrap();
    let held = |ask: &str| say(&format!("execute if items entity Amy weapon {ask}"));
    for yes in ["*[damage]", "*", "#swords", "*[max_damage=1561]", "*[damage=5]", "*[!food]", "*[food|damage=5]", "*[count=1]", "*[count~{min:1}]", "*[damage~{damage:{max:9}}]", "*[enchantments~[{enchantments:sharpness,levels:{min:2}}]]", "diamond_sword[max_stack_size=1, !damage=4]", "*[enchantments={sharpness:3}]", "*[attribute_modifiers~{modifiers:{contains:[{attribute:attack_damage,amount:{min:6}}]}}]"] {
        assert_eq!(held(yes), Ok(1), "{yes}");
    }
    for no in ["*[food]", "*[!damage]", "*[damage=4]", "*[food|damage=4]", "*[enchantments={sharpness:3,looting:1}]", "*[enchantments={}]", "*[count~{min:2}]", "stick[damage]"] {
        assert_eq!(held(no), Ok(0), "{no}");
    }
    assert!(held("*[nonsense]").is_err());
    // Without its food a loaf cannot be eaten, and without its size it is one alone.
    say("item replace entity Amy weapon with bread[!food,!consumable]").unwrap();
    assert_eq!((held("*[food]"), held("bread[!food]")), (Ok(0), Ok(1)));
    assert!(say("give Amy bread[!food,food={nutrition:1,saturation:1f}]").is_err(), "said twice");
    // `/clear` asks in the same way.
    shared.players.clear_items(amy, &|_| true, None);
    say("item replace entity Amy container.3 with stick[custom_name=a] 5").unwrap();
    say("item replace entity Amy inventory.3 with stick 7").unwrap();
    assert_eq!(say("execute if items entity Amy container.* stick"), Ok(12), "a container's slots are what they carry");
    let ctx = crate::commands::Context { players: &shared.players, name: "Server", world: &shared.world, position: (0.0, 0.0, 0.0), stats: None, latency: None, server: Some(&shared), op: true, source: None };
    assert!(crate::admin::clear(&["clear", "Amy", "*[custom_name]"], &ctx).unwrap().contains('5'));
    assert_eq!(say("execute if items entity Amy container.* stick"), Ok(7));
}

/// Slots written out: several together, only some of them, so many, and what is in the items there.
#[test]
fn slots_can_be_written_out() {
    let dir = std::env::temp_dir().join(format!("titan-slots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("datapacks/t/data/t/slot_source")).unwrap();
    std::fs::write(dir.join("datapacks/t/pack.mcmeta"), r#"{"pack":{"description":"","min_format":1,"max_format":999}}"#).unwrap();
    std::fs::write(dir.join("datapacks/t/data/t/slot_source/sticks.json"), r#"{"type":"filtered","slot_source":{"type":"slot_range","slots":"container.*"},"item_filter":{"items":"stick"}}"#).unwrap();
    let shared = flat(Some(&dir));
    player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    say("setblock 2 -60 2 chest").unwrap();
    say("item replace block 2 -60 2 container.0 with stick 3").unwrap();
    say("item replace block 2 -60 2 container.5 with stick 4").unwrap();
    say("item replace block 2 -60 2 container.6 with stone 9").unwrap();
    let count = |slots: &str, item: &str| say(&format!("execute if items block 2 -60 2 {slots} {item}"));
    assert_eq!(say("execute if slots block 2 -60 2 container.*"), Ok(27));
    assert_eq!(count("[{type:slot_range,slots:\"container.0\"},{type:slot_range,slots:\"container.6\"}]", "*"), Ok(12));
    assert_eq!(count("{type:limit_slots,limit:6,slot_source:{type:slot_range,slots:\"container.*\"}}", "*"), Ok(7));
    assert_eq!(count("t:sticks", "*"), Ok(7));
    assert_eq!(count("hotbar.6", "stone"), Ok(9), "it is the same slot by another name");
    // Only those that pass are changed.
    assert_eq!(say("item fill block 2 -60 2 t:sticks with diamond 2"), Ok(2));
    assert_eq!((count("container.*", "diamond"), count("container.*", "stone")), (Ok(4), Ok(9)));
    // What is in a box in the chest.
    say("item replace block 2 -60 2 container.9 with shulker_box[container=[{slot:2,item:{id:apple,count:5}}]]").unwrap();
    let inside = "{type:contents,component:container,slot_source:{type:slot_range,slots:\"container.9\"}}";
    assert_eq!(count(inside, "apple"), Ok(5));
    assert_eq!(say(&format!("item replace block 2 -60 2 {{type:filtered,item_filter:{{items:apple}},slot_source:{inside}}} with bread 6")), Ok(1));
    assert_eq!((count(inside, "apple"), count(inside, "bread")), (Ok(0), Ok(6)));
    assert!(count("{type:nonsense}", "*").is_err() && count("t:none", "*").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Things made to do what others do, by what they say of themselves: fuel, compost, patterns,
/// gliders, disguises, saddles and weapons.
#[test]
fn items_do_what_their_components_say() {
    use crate::menu::Stack;
    let shared = flat(None);
    let amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    let made = |what: &str| {
        say(&format!("item replace entity Amy weapon with {what}")).unwrap_or_else(|e| panic!("{what}: {e}"));
        Stack::from_raw(&shared.players.slot_of(amy, 36).unwrap())
    };
    let kept = shared.world.entities();
    let at = (3, -60, 3);
    // Fuel for a furnace: this long, and four times as fast.
    say("setblock 3 -60 3 furnace").unwrap();
    say("item replace block 3 -60 3 container.0 with raw_iron 3").unwrap();
    say("item replace block 3 -60 3 container.1 with stone[cooking_fuel={burn_time:120,speed_multiplier:4.0f}] 2").unwrap();
    for _ in 0..101 {
        shared.tick_furnaces();
    }
    let f = kept.furnace(at).unwrap();
    assert_eq!((f.burn_total, f.cook_total, crate::drops::count_of(&f.items[2]), crate::drops::count_of(&f.items[1])), (120, 50, 2, 1));
    // The game's own, which burn half as long and cook twice as fast in a blast furnace.
    say("setblock 3 -60 3 blast_furnace").unwrap();
    say("item replace block 3 -60 3 container.0 with raw_iron 3").unwrap();
    say("item replace block 3 -60 3 container.1 with coal 1").unwrap();
    for _ in 0..101 {
        shared.tick_furnaces();
    }
    let f = kept.furnace(at).unwrap();
    assert_eq!((f.burn_total, f.cook_total, crate::drops::count_of(&f.items[2])), (800, 100, 1));
    assert!(!crate::smelting::is_fuel(&made("coal[!cooking_fuel]")));
    // For a brewing stand.
    say("setblock 3 -60 3 brewing_stand").unwrap();
    say("item replace block 3 -60 3 container.0 with potion[potion_contents={potion:water}]").unwrap();
    say("item replace block 3 -60 3 container.3 with nether_wart").unwrap();
    say("item replace block 3 -60 3 container.4 with stone[brewing_fuel={uses:3,speed_multiplier:8.0f}]").unwrap();
    crate::brewing::tick(&shared);
    let stand = shared.brewing.of(at);
    assert_eq!((stand.fuel, stand.whole_fuel, stand.brew, stand.whole_brew), (2, 3, 50, 50));
    for _ in 0..50 {
        crate::brewing::tick(&shared);
    }
    assert_eq!(say("execute if items block 3 -60 3 container.0 *[potion_contents~{potions:awkward}]"), Ok(1));
    assert_eq!(say("execute if items block 3 -60 3 container.0 *[potion_contents~{potions:water}]"), Ok(0));
    let strong = made("potion[potion_contents={potion:strong_swiftness}]");
    assert!(!strong.is_empty());
    assert_eq!(say("execute if items entity Amy weapon *[potion_contents~{effects:{contains:[{speed:{amplifier:1}}],size:1}}]"), Ok(1));
    assert_eq!(say("execute if items entity Amy weapon *[potion_contents~{effects:{contains:[{speed:{amplifier:0}}]}}]"), Ok(0));
    // For a composter: three layers at once.
    say("setblock 3 -60 3 composter").unwrap();
    crate::farming::fill_composter(&shared, at, &made("stone[compostable={layers:3}]"));
    assert_eq!(say("execute if block 3 -60 3 composter[level=3]"), Ok(1));
    say("setblock 3 -60 3 composter[level=0]").unwrap();
    crate::farming::fill_composter(&shared, at, &made("beetroot_seeds"));
    assert_eq!(say("execute if block 3 -60 3 composter[level=1]"), Ok(1), "the first always takes");
    let mut rose = 0;
    for _ in 0..400 {
        let _ = say("setblock 3 -60 3 composter[level=2]");
        crate::farming::fill_composter(&shared, at, &made("beetroot_seeds"));
        rose += say("execute if block 3 -60 3 composter[level=3]").unwrap();
    }
    assert!((80..=165).contains(&rose), "three in ten: {rose}");
    // Patterns for a loom.
    let creeper = crate::config_data::registry_entry_id("banner_pattern", "creeper").unwrap();
    assert_eq!(crate::station::patterns_for(&made("creeper_banner_pattern")), [creeper]);
    assert_eq!(crate::station::patterns_for(&made("skull_banner_pattern[provides_banner_patterns=creeper]")), [creeper]);
    // Something to glide with, where it is worn.
    let wings = made("stone[glider={},equippable={slot:head}]");
    assert_eq!((crate::uses::glides(&wings, 5), crate::uses::glides(&wings, 6)), (true, false));
    assert!(crate::uses::glides(&made("elytra"), 6) && !crate::uses::glides(&made("elytra[!glider]"), 6) && !crate::uses::glides(&made("elytra[damage=431]"), 6));
    // What some take for one of their own.
    say("item replace entity Amy armor.head with stone[equippable={slot:head},mob_visibility={targeting_entity_types:[zombie],visibility:0.25f}]").unwrap();
    let seen = |name: &str| crate::mobs::Mobs::seen_by(&shared, amy, name);
    assert_eq!((seen("zombie"), seen("skeleton")), (0.25, 1.0));
    say("item replace entity Amy armor.head with skeleton_skull").unwrap();
    assert_eq!((seen("zombie"), seen("skeleton")), (1.0, 0.5));
    // Weapons.
    let lance = made("stick[attack_range={min_reach:1f,max_reach:9f,hitbox_margin:0f},minimum_attack_charge=0.5f,damage_type=magic]");
    let reach = crate::weapons::reach_of(&lance, false, 3.0);
    assert_eq!((reach.least, reach.most, reach.margin), (1.0, 9.0, 0.0));
    assert!(!crate::weapons::ready(&lance, 0.0, 1.0) && crate::weapons::ready(&lance, 0.3, 1.0) && crate::weapons::ready(&made("stick"), 0.0, 1.0));
    say("summon pig 0.5 -60 6.5 {Tags:[pig],NoAI:1b}").unwrap();
    let pig = crate::script::select::others(&shared, Some("pig")).first().map(|b| b.id).unwrap();
    let me = crate::script::select::player_of(&shared, amy).unwrap();
    assert!(crate::melee::swing(&shared, &me, pig, &crate::melee::Swing { reach: 12.0, ..crate::melee::Swing::with(&lance) }).hurt);
    assert_eq!((crate::melee::cause_of(&lance, &me), crate::melee::cause_of(&made("iron_spear"), &me), crate::melee::cause_of(&made("stick"), &me)), ("magic", "spear", "player_attack"));
    // A saddle, and boots shears take off.
    let by = |held: &Stack| {
        let reach = crate::mobs::touch::Reach { who: amy, held, sneaking: false, creative: false };
        shared.mobs.touch(&shared, &reach, pig).is_some()
    };
    assert!(by(&made("bone[equippable={slot:saddle,equip_on_interact:true},custom_name=seat]")));
    assert_eq!(say("execute if items entity @e[tag=pig] saddle bone[custom_name=seat]"), Ok(1));
    assert!(!by(&made("bone[equippable={slot:feet,allowed_entities:cow,equip_on_interact:true}]")), "not for pigs");
    assert!(by(&made("bone[equippable={slot:feet,equip_on_interact:true,can_be_sheared:true}]")));
    assert!(by(&made("shears")));
    assert_eq!((say("execute if items entity @e[tag=pig] armor.feet *"), say("execute if items entity @e[tag=pig] saddle *")), (Ok(0), Ok(1)));
}

/// Every recipe's hidden advancement answers to `/advancement`: it is done once the recipe is known.
#[test]
fn recipes_have_their_hidden_advancements() {
    let shared = flat(None);
    let amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let say = |line: &str| asked(&shared, line);
    let has = |id: &str| say(&format!("execute if entity @a[advancements={{{id}=true}}]")).unwrap() == 1;
    let known = |id: &str| shared.players.with_book(amy, |b| b.known.contains(id)).unwrap();
    assert_eq!(shared.advancements.branch("recipes/root", false, true).len(), 1792);
    assert!(say("advancement grant Amy only recipes/redstone/diamond").is_err(), "no such one");
    assert!(!has("recipes/redstone/piston"));
    say("advancement grant Amy only minecraft:recipes/redstone/piston").unwrap();
    assert!(has("recipes/redstone/piston") && known("piston"));
    assert!(say("advancement grant Amy only recipes/redstone/piston").is_err(), "once only");
    // Taken back, the recipe stays known; and the other way about.
    say("advancement revoke Amy only recipes/redstone/piston has_redstone").unwrap();
    assert!(!has("recipes/redstone/piston") && known("piston"));
    say("advancement grant Amy only recipes/redstone/piston").unwrap();
    say("recipe take Amy piston").unwrap();
    assert!(has("recipes/redstone/piston") && !known("piston"));
    assert_eq!(say("execute if entity @a[advancements={recipes/redstone/piston={has_the_recipe=true}}]"), Ok(1));
    say("advancement grant Amy everything").unwrap();
    assert!(has("recipes/root") && has("recipes/misc/map") && known("map") && has("story/mine_stone"));
    say("advancement revoke Amy from recipes/root").unwrap();
    assert!(!has("recipes/root") && !has("recipes/misc/map") && has("story/mine_stone"));
}

/// A change that sets off too much is cut short, as `max_chained_neighbor_updates` says.
#[test]
fn a_change_sets_off_only_so_many() {
    for (most, reached) in [(-1, true), (10, false)] {
        let config = crate::config::Config { world_type: "flat".to_owned(), max_chained_neighbor_updates: most, ..Default::default() };
        let shared = std::sync::Arc::new(crate::state::Shared::new(config, Default::default()).unwrap());
        player(&shared, "Amy", (8.5, -60.0, 8.5));
        shared.world.block_at(-1, 0, 0);
        shared.world.block_at(0, 0, 0);
        let say = |line: &str| asked(&shared, line);
        say("fill 0 -60 0 14 -60 0 redstone_wire").unwrap();
        for t in 0..20 {
            crate::redstone::tick(&shared, t);
        }
        say("setblock -1 -60 0 redstone_block").unwrap();
        for t in 20..40 {
            crate::redstone::tick(&shared, t);
        }
        assert_eq!(say("execute if block 14 -60 0 redstone_wire[power=1]") == Ok(1), reached, "{most}");
    }
}

#[test]
fn whom_the_wither_kills_leaves_a_wither_rose() {
    let shared = flat(None);
    say(&shared, "summon wither 0 -40 0 {NoAI:1b,Tags:[\"w\"]}").unwrap();
    say(&shared, "summon cow 5 -60 5 {NoAI:1b,Tags:[\"c\"]}").unwrap();
    let id = |kind: &str| shared.mobs.names_now().into_iter().map(|n| n.0).find(|id| shared.mobs.seen_one(*id).is_some_and(|m| m.kind == kind)).unwrap();
    let (wither, cow) = (id("wither"), id("cow"));
    let name = |p: (i32, i32, i32)| shared.world.blocks().name_of(shared.world.block_at(p.0, p.1, p.2).unwrap()).to_owned();
    crate::mobs::script::rose(&shared, cow, (8.5, -60.0, 8.5));
    assert_eq!(name((8, -60, 8)), "air");
    crate::mobs::script::rose(&shared, wither, (8.5, -60.0, 8.5));
    assert_eq!(name((8, -60, 8)), "wither_rose");
    // On stone it cannot grow: it lies there.
    say(&shared, "setblock 9 -61 9 stone").unwrap();
    crate::mobs::script::rose(&shared, wither, (9.5, -60.0, 9.5));
    assert_eq!(name((9, -60, 9)), "air");
    assert_eq!(say(&shared, "execute if entity @e[type=item,x=9.5,y=-60,z=9.5,distance=..2]"), Ok(1));
}

/// A command is the same command by its long name, and within `/execute`: who may not use it may not that way either.
#[test]
fn a_command_is_not_let_through_by_another_name() {
    let shared = flat(None);
    let _amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let run = |line: &str| crate::commands::run(line, &crate::commands::Context { players: &shared.players, name: "Amy", world: &shared.world, position: (0.0, 80.0, 0.0), stats: None, latency: None, server: Some(&shared), op: false, source: None }).join(" ");
    for line in ["time set 1000", "minecraft:time set 1000", "MINECRAFT:time set 1000", "minecraft:execute run time set 1000"] {
        let said = run(line);
        assert!(said.contains("may not use"), "{line}: {said}");
    }
}

#[test]
fn arms_are_swung_by_the_packet_for_it() {
    use titan_protocol::{Packet, packets::play::SwingAnimation};
    let shared = flat(None);
    let _amy = player(&shared, "Amy", (0.5, -60.0, 0.5));
    say(&shared, "summon pig 2 -60 0 {Tags:[\"p\"],NoAI:1b}").unwrap();
    let mut heard = shared.players.subscribe();
    for (line, hand) in [("swing @e[tag=p]", 0), ("swing @e[tag=p] mainhand", 0), ("swing @e[tag=p] offhand", 1), ("swing Amy offhand", 1)] {
        assert_eq!(say(&shared, line), Ok(1), "{line}");
        let sent: Vec<_> = std::iter::from_fn(|| heard.try_recv().ok()).map(|m| m.frame.to_vec()).filter(|f| [3, SwingAnimation::ID as u8].contains(&f[1])).collect();
        assert_eq!(sent.len(), 1, "{line}");
        assert_eq!((i32::from(sent[0][1]), &sent[0][sent[0].len() - 3..]), (SwingAnimation::ID, &[hand, 1, 6][..]), "{line}");
    }
}
