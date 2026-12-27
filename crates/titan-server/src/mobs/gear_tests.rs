use super::*;
use crate::script::tests::{flat, player, say};
use std::sync::Arc;

fn item(name: &str, with: &[(&str, i32)]) -> Stack {
    let list: Vec<(i32, i32)> = with.iter().map(|(n, l)| (crate::enchant::named(n).unwrap().id, *l)).collect();
    crate::enchant::replace(&Stack::new(crate::drops::item_named(name).unwrap(), 1), &list)
}

/// One of a kind standing at a place, with just this on it.
fn one(shared: &Shared, kind: Kind, at: (f64, f64, f64), gear: Vec<Piece>) -> i32 {
    let m = make(shared, kind, at, Some((0, 0)), &mut Rng(5));
    let id = m.id;
    shared.mobs.state().list.push(Mob { baby: 0, gear, marks: Marks::default(), ..m });
    id
}

fn piece(slot: u8, name: &str, with: &[(&str, i32)], chance: f32) -> Piece {
    Piece::of(slot, item(name, with), chance).unwrap()
}

fn lying(shared: &Shared) -> Vec<Stack> {
    shared.drops.swept().iter().map(|raw| Stack::from_raw(raw)).collect()
}

fn gear_of(shared: &Shared, id: i32) -> Vec<Piece> {
    shared.mobs.with(id, |m| m.gear.clone()).unwrap()
}

#[test]
fn the_games_enchantment_providers_give_what_its_files_say() {
    let mut rng = Rng(11);
    let has = |stack: &Stack, name: &str| crate::enchant::on(stack).iter().find(|(id, _)| crate::enchant::named(name).is_some_and(|e| e.id == *id)).map(|(_, level)| *level);
    let crossbow = Stack::new(crate::drops::item_named("crossbow").unwrap(), 1);
    let axe = Stack::new(crate::drops::item_named("iron_axe").unwrap(), 1);
    assert_eq!(has(&provided("pillager_spawn_crossbow", &crossbow, 0.0, &mut rng), "piercing"), Some(1));
    assert_eq!(has(&provided("raid/pillager_post_wave_3", &crossbow, 0.0, &mut rng), "quick_charge"), Some(1));
    assert_eq!(has(&provided("raid/pillager_post_wave_5", &crossbow, 0.0, &mut rng), "quick_charge"), Some(2));
    assert_eq!(has(&provided("raid/vindicator", &axe, 0.0, &mut rng), "sharpness"), Some(1));
    assert_eq!(has(&provided("raid/vindicator_post_wave_5", &axe, 0.0, &mut rng), "sharpness"), Some(2));
    // What a creature comes with: something from the list for that, more often than not.
    let sword = Stack::new(crate::drops::item_named("iron_sword").unwrap(), 1);
    let enchanted = (0..50).filter(|_| !crate::enchant::on(&provided("mob_spawn_equipment", &sword, 1.0, &mut rng)).is_empty()).count();
    assert!(enchanted > 25, "{enchanted} of 50");
    // One there is no file for leaves the thing as it is.
    assert!(crate::enchant::on(&provided("no_such", &sword, 1.0, &mut rng)).is_empty());
    // A number, or one drawn between two.
    assert_eq!(drawn(&serde_json::json!(3), &mut rng), 3);
    assert_eq!(drawn(&serde_json::json!({"type": "constant", "value": 4}), &mut rng), 4);
    assert!((0..40).all(|_| (2..=5).contains(&drawn(&serde_json::json!({"type": "uniform", "min_inclusive": 2, "max_inclusive": 5}), &mut rng))));
}

#[test]
fn creatures_come_armed_as_the_game_has_them() {
    let mut rng = Rng(77);
    assert_eq!(equipment(Kind::Skeleton, 1, 0.0, &mut rng), vec![(0, "bow").into()]);
    assert_eq!(equipment(Kind::Vindicator, 2, 0.0, &mut rng), vec![(0, "iron_axe").into()]);
    assert!((0..500).all(|_| equipment(Kind::Zombie, 1, 0.0, &mut rng).iter().all(|p| p.0 == MAIN && !p.enchanted())), "nothing to wear where it is easy");
    // As hard as it can be, a zombie in seven has armour, from the head down, and half of the pieces are enchanted.
    let (mut armoured, mut pieces, mut enchanted, mut armed) = (0, 0, 0, 0);
    for _ in 0..4000 {
        let gear = equipment(Kind::Zombie, 3, 1.0, &mut rng);
        let worn: Vec<&Piece> = gear.iter().filter(|p| p.0 >= 2).collect();
        armoured += usize::from(!worn.is_empty());
        assert!(worn.is_empty() || worn[0].0 == HEAD);
        pieces += worn.len();
        enchanted += worn.iter().filter(|p| p.enchanted()).count();
        armed += usize::from(gear.iter().any(|p| p.0 == MAIN));
    }
    assert!((520..680).contains(&armoured), "{armoured}");
    assert!((0.44..0.56).contains(&(enchanted as f64 / pieces as f64)), "{enchanted} of {pieces}");
    assert!((150..260).contains(&armed), "{armed}");
    assert_eq!(armor_of(&[(2, "iron_boots").into(), (3, "iron_leggings").into(), (4, "iron_chestplate").into(), (5, "iron_helmet").into()]), (15.0, 0.0));
    assert_eq!(armor_of(&[(5, "netherite_helmet").into(), (6, "diamond_horse_armor").into()]), (14.0, 5.0));
}

#[test]
fn the_world_grows_harder() {
    let shared = flat(None);
    shared.rules.set_difficulty("normal").unwrap();
    assert_eq!(hardness(&shared, (0.0, 0.0, 0.0)), 0.0);
    shared.rules.set_difficulty("hard").unwrap();
    assert!((hardness(&shared, (0.0, 0.0, 0.0)) - 0.125).abs() < 1e-9);
    // (An old world under a full moon.)
    shared.age_for_tests(24_000 * 80);
    assert!((hardness(&shared, (0.0, 0.0, 0.0)) - 0.875).abs() < 1e-9);
    shared.rules.set_difficulty("easy").unwrap();
    assert_eq!(hardness(&shared, (0.0, 0.0, 0.0)), 0.0);
}

#[test]
fn gear_is_kept_whole() {
    let gear = vec![piece(0, "iron_sword", &[("sharpness", 3)], USUAL), (5, "golden_helmet").into(), piece(4, "iron_chestplate", &[], KEPT)];
    for p in &gear {
        assert_eq!(Piece::from_text(&p.to_text()).as_ref(), Some(p));
    }
    assert_eq!(gear[1].to_text(), "5:golden_helmet");
    let tag = crate::nbt::Tag::Compound(to_game(&gear, true));
    assert_eq!(from_game(&tag), (gear, true));
    assert_eq!(Piece::from_text("5:white_banner"), Some(Piece::captains()));
    assert_eq!(Piece::from_text("5:white_banner").unwrap().stack().to_raw(), ominous_banner());
    assert_eq!(Piece::from_text("0:nonsense:zz:1"), None);
}

#[test]
fn commands_give_creatures_whole_items() {
    let shared = flat(None);
    let id = one(&shared, Kind::Zombie, (0.5, -60.0, 3.5), Vec::new());
    say(&shared, "item replace entity @e[type=zombie] weapon.mainhand with iron_sword[enchantments={sharpness:5}]").unwrap();
    assert_eq!(gear_of(&shared, id), vec![piece(0, "iron_sword", &[("sharpness", 5)], USUAL)]);
    say(&shared, "data merge entity @e[type=zombie,limit=1] {drop_chances:{mainhand:2.0f},CanPickUpLoot:1b}").unwrap();
    assert_eq!(gear_of(&shared, id)[0].chance(), 2.0);
    assert!(shared.mobs.with(id, |m| m.marks.has(PICKS_UP)).unwrap());
}

#[test]
fn what_falls_when_one_dies() {
    let shared = flat(None);
    let killed = |gear: Vec<Piece>, by: Option<(Uuid, i32)>| {
        shared.drops.swept();
        let id = one(&shared, Kind::Skeleton, (0.5, -60.0, 3.5), gear);
        assert!(shared.mobs.harm(&shared, id, 1000.0, "generic_kill", by, None));
        lying(&shared)
    };
    let who = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let by = Some((who, shared.players.entity_id_of(who).unwrap()));
    let named = |list: &[Stack], name: &str| list.iter().find(|s| crate::drops::item_name(s.item) == Some(name)).cloned();
    // What it picked up falls as it is, however it died.
    assert_eq!(named(&killed(vec![piece(0, "diamond_sword", &[("sharpness", 2)], KEPT)], None), "diamond_sword"), Some(item("diamond_sword", &[("sharpness", 2)])));
    // What it came with, only for a player, and worn (certain here).
    let sure = || vec![piece(4, "iron_chestplate", &[("protection", 1)], 1.0)];
    assert_eq!(named(&killed(sure(), None), "iron_chestplate"), None);
    let fell = named(&killed(sure(), by), "iron_chestplate").unwrap();
    assert!(crate::enchant::damage(&fell) > 0 && crate::enchant::level(&fell, "protection") == 1);
    // What vanishes does, and what never falls does not.
    assert_eq!(named(&killed(vec![piece(4, "iron_chestplate", &[("vanishing_curse", 1)], KEPT)], by), "iron_chestplate"), None);
    assert_eq!(named(&killed(vec![piece(4, "iron_chestplate", &[], 0.0)], by), "iron_chestplate"), None);
    // The usual, about one in twelve.
    let many = (0..300).filter(|_| named(&killed(vec![(5, "iron_helmet").into()], by), "iron_helmet").is_some()).count();
    assert!((10..45).contains(&many), "{many}");
}

#[test]
fn they_pick_up_what_is_better() {
    let shared = flat(None);
    let mut rng = Rng(11);
    let mut m = make(&shared, Kind::Zombie, (0.5, -60.0, 0.5), None, &mut rng);
    m.gear = vec![(0, "wooden_sword").into(), (5, "leather_helmet").into()];
    let mut offer = |m: &mut Mob, s: Stack| take_up(m, &s, &mut rng).map(|t| t.0);
    assert_eq!(offer(&mut m, item("iron_sword", &[])), Some(0));
    assert!(m.marks.has(STAYS) && m.gear.iter().any(|p| p.1 == "iron_sword" && p.chance() == KEPT));
    assert_eq!(offer(&mut m, item("wooden_sword", &[("sharpness", 1)])), None);
    assert_eq!(offer(&mut m, item("iron_sword", &[("sharpness", 1)])), Some(0));
    assert_eq!(offer(&mut m, item("golden_helmet", &[])), Some(5));
    assert_eq!(offer(&mut m, item("leather_helmet", &[])), None, "worse, and its hand is full");
    assert_eq!(offer(&mut m, item("iron_horse_armor", &[])), None);
    // Something cursed to stay on does.
    m.gear = vec![piece(5, "leather_helmet", &[("binding_curse", 1)], USUAL)];
    assert_eq!(offer(&mut m, item("diamond_helmet", &[])), Some(0), "held, then");
    // A skeleton keeps its bow.
    let mut m = make(&shared, Kind::Skeleton, (0.5, -60.0, 0.5), None, &mut Rng(1));
    m.gear = vec![(0, "bow").into()];
    assert_eq!(offer(&mut m, item("diamond_sword", &[])), None);
    assert!(!wants(&m, &item("iron_spear", &[])));
}

#[test]
fn one_that_picks_things_up_does_so_in_passing() {
    let shared = flat(None);
    let id = one(&shared, Kind::Husk, (0.5, -60.0, 0.5), Vec::new());
    shared.mobs.with(id, |m| m.marks.set |= PICKS_UP);
    let drop = |name: &str, count: i32| shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), (0.9, -60.0, 0.5), (0.0, 0.0, 0.0), Stack { count, ..item(name, &[]) }.to_raw(), 0);
    drop("iron_chestplate", 1);
    drop("dirt", 12);
    player(&shared, "Amy", (12.5, -60.0, 0.5));
    for t in 1..6 {
        shared.mobs.tick(&shared, t);
    }
    let gear = gear_of(&shared, id);
    assert!(gear.iter().any(|p| (p.0, p.1) == (4, "iron_chestplate")) && gear.iter().any(|p| p.0 == 0 && p.stack().count == 12), "{gear:?}");
    assert!(lying(&shared).is_empty());
}

#[test]
fn enchantments_work_for_them_too() {
    let shared = flat(None);
    let who = player(&shared, "Amy", (0.5, -60.0, 0.5));
    let by = (who, shared.players.entity_id_of(who).unwrap());
    let left = |gear: Vec<Piece>, cause: &'static str| {
        let id = one(&shared, Kind::Skeleton, (0.5, -60.0, 3.5), gear);
        shared.mobs.harm(&shared, id, 10.0, cause, None, None);
        shared.mobs.with(id, |m| m.health).unwrap()
    };
    let chest = |with: &[(&str, i32)]| vec![piece(4, "leather_chestplate", with, USUAL)];
    let (plain, guarded) = (left(chest(&[]), "mob_attack"), left(chest(&[("protection", 4)]), "mob_attack"));
    assert!(((20.0 - guarded) / (20.0 - plain) - 0.84).abs() < 1e-3, "{plain} {guarded}");
    assert_eq!(left(vec![piece(2, "leather_boots", &[("frost_walker", 1)], USUAL)], "hot_floor"), 20.0);
    // Thorns: whoever strikes it is pricked, and the armour wears for it.
    let id = one(&shared, Kind::IronGolem, (0.5, -60.0, 2.5), vec![piece(4, "diamond_chestplate", &[("thorns", 3)], USUAL)]);
    let mut pricked = false;
    for _ in 0..60 {
        shared.mobs.with(id, |m| (m.hurt, m.health) = (0, 100.0));
        shared.mobs.attack_as(&shared, "player_attack", (0.5, -60.0, 0.5), by, id, 1.0, &Stack::EMPTY, 0.0, 0.0, 6.0);
        pricked |= shared.players.last_blow(who) == Some("thorns");
    }
    assert!(pricked);
    assert!(crate::enchant::damage(&gear_of(&shared, id)[0].stack()) > 0);
}

fn duel(shared: &Arc<Shared>, fighter: i32, ticks: i64, mut done: impl FnMut() -> bool) -> bool {
    let _ = fighter;
    (1..ticks).any(|t| {
        shared.mobs.tick(shared, t);
        done()
    })
}

#[test]
fn an_enchanted_weapon_strikes_harder() {
    let shared = flat(None);
    shared.rules.set_difficulty("normal").unwrap();
    // One creature on another: the blow is reckoned once they are let go of, and burns.
    let golem = one(&shared, Kind::IronGolem, (2.0, -60.0, 0.5), Vec::new());
    let zombie = one(&shared, Kind::Zombie, (0.5, -60.0, 0.5), vec![piece(0, "iron_sword", &[("sharpness", 5), ("fire_aspect", 1)], USUAL)]);
    shared.mobs.with(zombie, |m| m.health = 1000.0);
    player(&shared, "Watcher", (30.5, -60.0, 30.5));
    let mut least = 100.0f32;
    assert!(duel(&shared, zombie, 200, || {
        shared.mobs.with(golem, |m| least = least.min(m.health));
        least < 100.0
    }));
    assert!((100.0 - least - 11.0).abs() < 0.01, "3, the sword's 5 and sharpness's 3: {least}");
    assert!(shared.mobs.burning(golem) > 0 || Kind::IronGolem.attr().fireproof);
}

#[test]
fn an_enchanted_bow_shoots_as_it_should() {
    let shared = flat(None);
    let who = player(&shared, "Amy", (10.5, -60.0, 0.5));
    shared.players.set_game_mode("Amy", 0);
    let _ = who;
    let archer = one(&shared, Kind::Skeleton, (0.5, -60.0, 0.5), vec![piece(0, "bow", &[("flame", 1), ("power", 3)], USUAL), (5, "iron_helmet").into()]);
    assert!(duel(&shared, archer, 300, || shared.arrows.lock().unwrap().iter().any(|a| a.owner == archer && a.burns())));
    shared.mobs.state().list.clear();
    shared.arrows.lock().unwrap().clear();
    // Multishot looses three.
    let pillager = one(&shared, Kind::Pillager, (0.5, -60.0, 0.5), vec![piece(0, "crossbow", &[("multishot", 1), ("quick_charge", 2)], USUAL)]);
    assert_eq!(shared.mobs.with(pillager, |m| loading_time(&shared, m)), Some(15));
    assert!(duel(&shared, pillager, 300, || shared.arrows.lock().unwrap().iter().filter(|a| a.owner == pillager).count() == 3));
    // A drowned throws its trident and has it still.
    shared.mobs.state().list.clear();
    shared.arrows.lock().unwrap().clear();
    shared.set_day_time(18_000);
    let drowned = one(&shared, Kind::Drowned, (0.5, -60.0, 0.5), vec![(0, "trident").into()]);
    assert!(duel(&shared, drowned, 300, || shared.arrows.lock().unwrap().iter().any(|a| a.owner == drowned)));
    assert_eq!(gear_of(&shared, drowned), vec![(0, "trident").into()]);
}

#[test]
fn a_helmet_wears_out_in_the_sun() {
    let shared = flat(None);
    let id = one(&shared, Kind::Zombie, (0.5, -60.0, 0.5), vec![Piece::of(5, crate::enchant::with_damage(&item("leather_helmet", &[]), 50), USUAL).unwrap()]);
    let mut rng = Rng(3);
    let mut state = shared.mobs.state();
    let m = state.list.iter_mut().find(|m| m.id == id).unwrap();
    let lasted = (0..100).take_while(|_| shaded(&shared, m, &mut rng)).count();
    assert!((5..30).contains(&lasted) && m.gear.is_empty(), "{lasted}");
}

#[test]
fn raids_and_ominous_trials_arm_theirs() {
    let shared = flat(None);
    let captain = shared.mobs.summon_toward(&shared, "pillager", (0.5, -60.0, 0.5), (9.0, 9.0), (6, 1.0, true)).unwrap();
    let axe = shared.mobs.summon_toward(&shared, "vindicator", (2.5, -60.0, 0.5), (9.0, 9.0), (2, 1.0, false)).unwrap();
    assert!(captain.1 && !axe.1);
    let gear = gear_of(&shared, captain.0);
    assert!(gear.contains(&Piece::captains()) && gear.iter().any(|p| crate::enchant::level(&p.stack(), "quick_charge") == 2));
    assert_eq!(crate::enchant::level(&gear_of(&shared, axe.0)[0].stack(), "sharpness"), 1);
    let mut rng = Rng(8);
    let (mut worn, mut armed) = (0, 0);
    for _ in 0..40 {
        let mut m = make(&shared, Kind::Zombie, (0.5, -60.0, 0.5), None, &mut rng);
        dress_from(&shared, &mut m, "equipment/trial_chamber_melee", 0.0);
        assert!(m.gear.iter().all(|p| p.chance() == 0.0 || p.0 >= 2));
        worn += m.gear.iter().filter(|p| crate::enchant::level(&p.stack(), "protection") == 4).count();
        armed += usize::from(m.held().is_some_and(|p| p.1.ends_with("_sword")));
    }
    assert!(worn > 5 && armed == 40, "{worn} {armed}");
}

#[test]
fn a_fox_is_whisked_off_by_what_it_eats_and_a_totem_saves() {
    let shared = crate::mobs::tests::flat_with_a_player();
    let mut rng = Rng(5);
    let mut fox = make(&shared, Kind::Fox, (0.5, -60.0, 0.5), None, &mut rng);
    fox.on_ground = true;
    let eat = |fox: &mut Mob, what: &'static str| {
        fox.gear = vec![(MAIN, what).into()];
        fox.view.eaten = 601;
        fox_mouth(&shared, fox, true, &mut Rng(9));
    };
    eat(&mut fox, "rabbit_stew");
    assert!(fox.holds("bowl") && fox.pos == (0.5, -60.0, 0.5));
    eat(&mut fox, "golden_apple");
    assert!(fox.held().is_none() && fox.view.under.iter().any(|e| e.id == crate::effects::id::REGENERATION));
    eat(&mut fox, "chorus_fruit");
    assert!(fox.held().is_none() && fox.pos != (0.5, -60.0, 0.5) && (-60.0..-59.0).contains(&fox.pos.1), "{:?}", fox.pos);

    // A totem in its mouth saves it, but not from the void.
    fox.gear = vec![(MAIN, "totem_of_undying").into()];
    fox.health = -3.0;
    assert!(!saved(&shared, &mut fox, "out_of_world"));
    assert!(saved(&shared, &mut fox, "magic"));
    assert!(fox.health == 1.0 && fox.held().is_none() && fox.view.under.iter().any(|e| e.id == crate::effects::id::ABSORPTION));
    fox.health = 0.0;
    assert!(!saved(&shared, &mut fox, "magic"));
}

#[test]
fn new_creatures_pick_up_as_the_game_has_them() {
    let mut rng = Rng(7);
    assert!(picks_up(Kind::Piglin, true, 0.0, &mut rng));
    assert!(picks_up(Kind::PiglinBrute, true, 0.0, &mut rng));
    assert!(picks_up(Kind::Villager, true, 0.0, &mut rng));
    assert!(picks_up(Kind::Dolphin, true, 0.0, &mut rng));
    assert!(picks_up(Kind::Fox, true, 0.0, &mut rng));
    assert!(picks_up(Kind::Panda, true, 0.0, &mut rng));
    assert!(!picks_up(Kind::Panda, false, 1.0, &mut rng));
    assert!(!picks_up(Kind::Pillager, true, 1.0, &mut rng));
    assert!(!picks_up(Kind::Allay, true, 1.0, &mut rng));
    assert!(!picks_up(Kind::Zombie, true, 0.0, &mut rng));
    assert!((0..500).any(|_| picks_up(Kind::Zombie, true, 1.0, &mut rng)));
    assert!((0..500).any(|_| picks_up(Kind::Skeleton, true, 1.0, &mut rng)));
    // Loading from a save has its own defaults: pillagers always pick up; piglins and brutes unless told not to.
    let none = crate::nbt::Tag::Compound(Vec::new());
    assert!(Marks::from_game(&none, Kind::Pillager).has(PICKS_UP));
    assert!(Marks::from_game(&none, Kind::Piglin).has(PICKS_UP));
    assert!(Marks::from_game(&none, Kind::PiglinBrute).has(PICKS_UP));
    assert!(!Marks::from_game(&none, Kind::Zombie).has(PICKS_UP));
    let off = crate::nbt::compound([("CanPickUpLoot", crate::nbt::Tag::Int(0))]);
    assert!(!Marks::from_game(&off, Kind::Piglin).has(PICKS_UP));
    assert!(Marks::from_game(&off, Kind::Pillager).has(PICKS_UP));
}

#[test]
fn dispensers_dress_by_the_equippable_component() {
    let shared = flat(None);
    let helmet = item("iron_helmet", &[]);
    assert_eq!(equipped_slot(&helmet), Some(HEAD));
    assert_eq!(equipped_slot(&item("saddle", &[])), Some(7));
    assert_eq!(slot_for(&item("saddle", &[])), None);
    assert_eq!(slot_for(&item("dirt", &[])), Some(MAIN));

    let mut zombie = make(&shared, Kind::Zombie, (0.5, -60.0, 0.5), None, &mut Rng(4));
    zombie.marks = Marks::default();
    assert!(!dressed_by_dispenser(&shared, &mut zombie, &helmet));
    zombie.marks.set |= PICKS_UP;
    assert!(dressed_by_dispenser(&shared, &mut zombie, &helmet));
    assert_eq!(zombie.gear.len(), 1);
    assert_eq!((zombie.gear[0].0, zombie.gear[0].1, zombie.gear[0].chance()), (HEAD, "iron_helmet", KEPT));
    assert!(zombie.marks.has(STAYS));
    assert!(!dressed_by_dispenser(&shared, &mut zombie, &helmet), "already wearing one");
    assert!(!dressed_by_dispenser(&shared, &mut zombie, &item("shears", &[])));

    // Body wear is not put on here, and foxes, dolphins and pandas only take a main-hand item.
    let mut wolf = make(&shared, Kind::Wolf, (0.5, -60.0, 1.5), None, &mut Rng(4));
    wolf.marks.set |= PICKS_UP;
    assert!(!dressed_by_dispenser(&shared, &mut wolf, &item("wolf_armor", &[])));
    let mut fox = make(&shared, Kind::Fox, (0.5, -60.0, 2.5), None, &mut Rng(4));
    fox.marks.set |= PICKS_UP;
    assert!(!dressed_by_dispenser(&shared, &mut fox, &helmet));
    assert!(dispenser_slot(&fox, MAIN) && !dispenser_slot(&fox, HEAD));
    let allay = make(&shared, Kind::Allay, (0.5, -60.0, 3.5), None, &mut Rng(4));
    assert!(!dispenser_slot(&allay, MAIN));

    // Piglins have their own pickiness: brutes only take a golden axe, and babies ignore leather.
    let brute = make(&shared, Kind::PiglinBrute, (0.5, -60.0, 4.5), None, &mut Rng(2));
    assert!(wants(&brute, &item("golden_axe", &[])));
    assert!(!wants(&brute, &item("golden_sword", &[])));
    let mut piglin = make(&shared, Kind::Piglin, (0.5, -60.0, 5.5), None, &mut Rng(2));
    piglin.baby = 0;
    assert!(!wants(&piglin, &item("soul_lantern", &[])));
    assert!(!wants(&piglin, &item("soul_torch", &[])));
    assert!(wants(&piglin, &item("leather", &[])));
    piglin.baby = ALWAYS_A_BABY;
    assert!(!wants(&piglin, &item("leather", &[])));
    assert!(wants(&piglin, &item("gold_ingot", &[])));
}

#[test]
fn armour_does_not_wear_from_blows_and_innate_armour_shields() {
    let shared = flat(None);
    let id = one(&shared, Kind::Zombie, (0.5, -60.0, 0.5), vec![piece(4, "diamond_chestplate", &[], USUAL)]);
    assert_eq!(crate::enchant::damage(&gear_of(&shared, id)[0].stack()), 0);
    shared.mobs.harm(&shared, id, 6.0, "mob_attack", None, None);
    assert_eq!(crate::enchant::damage(&gear_of(&shared, id)[0].stack()), 0);
    assert!(shared.mobs.with(id, |m| m.health < 20.0 && m.health > 10.0).unwrap());

    // A zombie's own armour applies with nothing on, unless the harm goes through armour.
    let z = one(&shared, Kind::Zombie, (0.5, -60.0, 1.5), Vec::new());
    let sk = one(&shared, Kind::Skeleton, (0.5, -60.0, 2.5), Vec::new());
    shared.mobs.harm(&shared, z, 10.0, "mob_attack", None, None);
    shared.mobs.harm(&shared, sk, 10.0, "mob_attack", None, None);
    let (zh, sh) = (shared.mobs.with(z, |m| m.health).unwrap(), shared.mobs.with(sk, |m| m.health).unwrap());
    assert!(zh > sh, "{zh} {sh}");
    let z2 = one(&shared, Kind::Zombie, (0.5, -60.0, 3.5), Vec::new());
    let sk2 = one(&shared, Kind::Skeleton, (0.5, -60.0, 4.5), Vec::new());
    shared.mobs.harm(&shared, z2, 10.0, "magic", None, None);
    shared.mobs.harm(&shared, sk2, 10.0, "magic", None, None);
    let (zh2, sh2) = (shared.mobs.with(z2, |m| m.health).unwrap(), shared.mobs.with(sk2, |m| m.health).unwrap());
    assert!((zh2 - sh2).abs() < 1e-4, "{zh2} {sh2}");
}
