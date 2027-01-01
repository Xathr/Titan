use super::*;

fn flat() -> Arc<Shared> {
    let config = crate::config::Config { world_dir: std::path::PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
    Arc::new(Shared::new(config, Default::default()).unwrap())
}

fn put(shared: &Shared, pos: Pos, spec: &str) {
    shared.edit_block(pos, shared.world.blocks().parse_state(spec).unwrap()).unwrap();
}

fn run(shared: &Arc<Shared>, ticks: usize) {
    for _ in 0..ticks {
        let now = shared.advance_world();
        shared.run_scheduled(now);
        crate::redstone::tick(shared, now);
        shared.vehicles.tick(shared);
    }
}

fn first<R>(shared: &Shared, f: impl FnOnce(&mut Vehicle) -> R) -> R {
    f(&mut shared.vehicles.list()[0])
}

const ME: (Uuid, i32) = (Uuid::from_u128(5), 77);

fn hit(shared: &Shared, id: i32) {
    assert!(shared.vehicles.attack(shared, first(shared, |v| v.pos), false, ME, 1.0, id));
}

#[test]
fn a_chest_minecart_keeps_things_and_a_hopper_under_it_empties_it() {
    let shared = flat();
    put(&shared, (0, -61, 0), "hopper[enabled=true,facing=down]");
    shared.world.entities().create_box((0, -61, 0), 5);
    put(&shared, (0, -60, 0), "rail[shape=north_south,waterlogged=false]");
    assert!(shared.vehicles.place(&shared, "chest_minecart", None, (0, -60, 0)));
    let id = first(&shared, |v| v.id);
    let (store, kind, title) = shared.vehicles.opens(id, false).expect("it holds things");
    assert_eq!((kind, title.as_str()), ("barrel", "Minecart with Chest"));
    let mut items = shared.world.entities().chest(store).unwrap();
    assert_eq!(items.len(), 27);
    items[0] = crate::drops::stack_of(crate::drops::item_named("diamond").unwrap(), 3);
    shared.world.entities().set_chest(store, items);
    assert_eq!(shared.vehicles.mount(&shared, ME, (0.0, -60.0, 0.0), None, id), None, "opened, not ridden");
    for t in 1..=24 {
        crate::hopper::tick(&shared, t);
    }
    let hopper = shared.world.entities().chest((0, -61, 0)).unwrap();
    assert!(hopper.iter().any(|s| crate::container::item_of(s) == crate::drops::item_named("diamond")), "the hopper took from it");
    // Broken, it drops itself and what is left in it.
    (0..5).for_each(|_| hit(&shared, id));
    assert!(shared.vehicles.list().is_empty());
    assert!(shared.world.entities().chest(store).is_none());
    assert_eq!(shared.drops.positions().len(), 1);
}

#[test]
fn a_cart_runs_along_a_track_round_a_bend_and_up_a_powered_rail() {
    let shared = flat();
    const Y: i32 = -60;
    for x in 0..10 {
        put(&shared, (x, Y, 0), "rail[shape=east_west,waterlogged=false]");
    }
    put(&shared, (10, Y, 0), "rail[shape=south_west,waterlogged=false]");
    for z in 1..6 {
        put(&shared, (10, Y, z), "rail[shape=north_south,waterlogged=false]");
    }
    put(&shared, (10, Y, 6), "stone");
    put(&shared, (0, Y, 1), "redstone_block");
    put(&shared, (0, Y, 0), "powered_rail[powered=true,shape=east_west,waterlogged=false]");
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, Y, 0)));
    // A rider, and a push east.
    first(&shared, |v| {
        v.riders.push((99, Some(Uuid::from_u128(1))));
        v.vel = (0.2, 0.0, 0.0);
    });
    run(&shared, 200);
    let at = first(&shared, |v| v.pos);
    assert!((at.0 - 10.5).abs() < 0.2, "round the bend: {at:?}");
    assert!(at.2 > 4.5 && at.2 < 6.0, "down the side and stopped at the stone: {at:?}");
    assert!((at.1 - (f64::from(Y) + 0.0625)).abs() < 1e-6, "{at:?}");
}

#[test]
fn a_cart_rolls_down_a_slope_and_off_the_end() {
    let shared = flat();
    put(&shared, (0, -60, 0), "stone");
    put(&shared, (0, -59, 0), "rail[shape=east_west,waterlogged=false]");
    put(&shared, (1, -60, 0), "rail[shape=ascending_west,waterlogged=false]");
    put(&shared, (2, -60, 0), "rail[shape=east_west,waterlogged=false]");
    assert!(shared.vehicles.place(&shared, "minecart", None, (1, -60, 0)));
    assert_eq!(first(&shared, |v| v.pos.1), -59.4375);
    run(&shared, 60);
    let v = first(&shared, |v| (v.pos, v.on_ground));
    assert!(v.0.0 > 2.0 && v.0.0 < 6.0, "{v:?}");
    assert!(v.0.1 <= -59.9, "{v:?}");
}

#[test]
fn both_break_into_items() {
    let shared = flat();
    assert!(!shared.vehicles.place(&shared, "minecart", None, (0, -61, 0)));
    let named = crate::enchant::with_name(&crate::menu::Stack::new(crate::drops::item_named("oak_boat").unwrap(), 1), Some("Ship")).to_raw();
    assert!(shared.vehicles.launch(&shared, "oak_boat", Some(&named), (3.5, -60.0, 0.5), 0.0));
    assert!(!shared.vehicles.launch(&shared, "oak_boat", None, (3.5, -60.5, 4.5), 0.0), "in the ground");
    let id = first(&shared, |v| v.id);
    assert_eq!(shared.vehicles.mount(&shared, ME, (3.5, -60.0, 1.5), None, id), Some(false));
    assert!(shared.vehicles.ridden_by(ME.0).is_some());
    let out = shared.vehicles.dismount(&shared, ME.0).expect("gets out");
    assert!((out.0 - 3.5).hypot(out.2 - 0.5) > 1.0 && (out.1 + 60.0).abs() < 1.0e-6, "beside it: {out:?}");
    (0..4).for_each(|_| hit(&shared, id));
    assert_eq!(shared.vehicles.list().len(), 1, "four hits are not enough");
    hit(&shared, id);
    assert!(shared.vehicles.list().is_empty(), "the fifth breaks it");
    let seen = things::seen(&shared);
    assert_eq!(seen.len(), 1);
    let nbt = things::nbt_of(&shared, seen[0].id).unwrap();
    assert!(format!("{nbt:?}").contains("Ship"), "{nbt:?}");
}

fn pond(shared: &Shared, deep: i32) {
    for x in 0..8 {
        for z in 0..8 {
            for y in 0..deep {
                put(shared, (x, -61 - y, z), "water");
            }
        }
    }
}

#[test]
fn a_boat_lies_on_water_and_sinks_once_under_it() {
    let shared = flat();
    pond(&shared, 2);
    let boat = |at: V3| things::summon(&shared, "oak_boat", at, &Tag::Compound(Vec::new())).unwrap();
    let id = boat((3.0, -59.0, 3.0));
    run(&shared, 200);
    let v = first(&shared, |v| (v.pos.1, v.vel.1));
    // The water stands 8/9 high; a boat lies about a third deep.
    let level = -61.0 + 8.0 / 9.0;
    assert!(v.0 > level - 0.4 && v.0 < level - 0.2 && v.1.abs() < 0.01, "{v:?}");
    assert!(first(&shared, |v| v.still) >= 40, "and is at rest");
    things::remove(&shared, id);
    boat((4.0, -61.9, 4.0));
    run(&shared, 200);
    assert_eq!(first(&shared, |v| v.pos.1), -62.0, "it lies on the ground below");
}

#[test]
fn a_boat_takes_in_two_creatures_and_lets_them_out() {
    let shared = flat();
    let boat = things::summon(&shared, "spruce_boat", (4.5, -60.0, 4.5), &Tag::Compound(Vec::new())).unwrap();
    for x in [4.2, 4.8, 4.5] {
        let id = shared.next_entity_id();
        assert!(shared.mobs.summon_as(&shared, "pig", (x, -60.0, 4.5), id));
    }
    run(&shared, 3);
    let riders = first(&shared, |v| v.riders.clone());
    assert_eq!(riders.len(), 2);
    assert_eq!(shared.mobs.mounted(&[(riders[0].0, boat), (riders[1].0, boat)]).len(), 2);
    // They sit in it, one before the other.
    let seats = shared.vehicles.seats();
    assert!((seats[&riders[0].0].2 - seats[&riders[1].0].2 - 0.8).abs() < 1.0e-6, "{seats:?}");
    assert!(shared.vehicles.unseat(&shared, riders[0].0));
    run(&shared, 5);
    assert!(!first(&shared, |v| v.riders.iter().any(|r| r.0 == riders[0].0)), "let be for a while");
    // The boat gone, the other stands on its own feet.
    assert!(things::remove(&shared, boat));
    assert!(shared.mobs.mounted(&[(riders[1].0, boat)]).is_empty());
}

#[test]
fn a_detector_rail_feels_a_cart_and_what_is_in_it() {
    let shared = flat();
    put(&shared, (0, -60, 0), "detector_rail[powered=false,shape=north_south,waterlogged=false]");
    let powered = || shared.world.blocks().property(shared.world.block_at(0, -60, 0).unwrap(), "powered") == Some("true");
    run(&shared, 2);
    assert!(!powered());
    let cart = things::summon(&shared, "chest_minecart", (0.5, -59.9375, 0.5), &crate::script::snbt::parse("{Items:[{Slot:0b,id:\"minecraft:stone\",count:64},{Slot:26b,id:\"minecraft:dirt\",count:64}]}").unwrap()).unwrap();
    run(&shared, 2);
    assert!(powered());
    assert_eq!(shared.vehicles.on_detector(&shared, (0, -60, 0)), Some(2));
    things::remove(&shared, cart);
    assert_eq!(shared.drops.positions().len(), 2, "what it held lies there");
    run(&shared, 21);
    assert!(!powered());
}

#[test]
fn an_activator_rail_lights_tnt_and_throws_riders_out() {
    let shared = flat();
    put(&shared, (0, -60, 1), "redstone_block");
    put(&shared, (0, -60, 0), "activator_rail[powered=true,shape=east_west,waterlogged=false]");
    let cart = things::summon(&shared, "minecart", (0.5, -59.9375, 0.5), &Tag::Compound(Vec::new())).unwrap();
    let pig = shared.next_entity_id();
    assert!(shared.mobs.summon_as(&shared, "pig", (8.5, -60.0, 0.5), pig));
    assert!(shared.vehicles.seat(&shared, (pig, None), cart));
    run(&shared, 1);
    assert!(first(&shared, |v| v.riders.is_empty()));
    things::remove(&shared, cart);
    things::summon(&shared, "tnt_minecart", (0.5, -59.9375, 0.5), &Tag::Compound(Vec::new())).unwrap();
    run(&shared, 79);
    assert_eq!(shared.vehicles.list().len(), 1);
    run(&shared, 4);
    assert!(shared.vehicles.list().is_empty(), "it went off");
    let name = |x, y, z| shared.world.blocks().name_of(shared.world.block_at(x, y, z).unwrap());
    assert_eq!(name(0, -60, 0), "activator_rail", "the rail is spared");
    assert_ne!(name(1, -61, 1), "grass_block");
}

#[test]
fn they_are_written_and_read_back() {
    let shared = flat();
    let text = "{Items:[{Slot:3b,id:\"minecraft:stone\",count:5}],CustomName:\"Box\",Tags:[\"a\"],Rotation:[90f,0f]}";
    let id = things::summon(&shared, "oak_chest_boat", (4.5, -60.0, 4.5), &crate::script::snbt::parse(text).unwrap()).unwrap();
    let nbt = things::nbt_of(&shared, id).unwrap();
    let said = format!("{nbt:?}");
    assert!(said.contains("stone") && said.contains("Box") && !said.contains("titan_"), "{said}");
    assert!(shared.vehicles.opens(id, false).is_none(), "one gets in");
    assert_eq!(shared.vehicles.opens(id, true).unwrap().2, "Box");
    things::remove(&shared, id);
    shared.vehicles.read_old(&shared, "minecart 1.500 -60.000 2.500 90.0\noak_boat 5.500 -60.000 2.500 0.0\nchest_minecart 9.500 -60.000 2.500 0.0 7\n");
    let list = shared.vehicles.list();
    assert_eq!(list.iter().map(|v| (v.kind, v.store.is_some())).collect::<Vec<_>>(), [("minecart", false), ("oak_boat", false), ("chest_minecart", true)]);
}

#[test]
fn a_furnace_minecart_goes_away_from_whoever_stokes_it() {
    let shared = flat();
    for x in 0..12 {
        put(&shared, (x, -60, 0), "rail[shape=east_west,waterlogged=false]");
    }
    assert!(shared.vehicles.place(&shared, "furnace_minecart", None, (1, -60, 0)));
    let id = first(&shared, |v| v.id);
    assert_eq!(shared.vehicles.mount(&shared, ME, (0.5, -60.0, 0.5), Some("coal"), id), Some(true));
    assert_eq!(shared.vehicles.mount(&shared, ME, (0.5, -60.0, 0.5), Some("stick"), id), Some(false));
    run(&shared, 30);
    let x = first(&shared, |v| v.pos.0);
    assert!(x > 4.0, "{x}");
}

/// A flat world with the minecart experiment on, and carts let go as fast as `speed`.
fn experimental(speed: &str) -> Arc<Shared> {
    let shared = flat();
    shared.rules.heed_packs(&[crate::gamerules::CARTS.to_owned()]);
    shared.rules.set("max_minecart_speed", speed).unwrap();
    shared
}

#[test]
fn with_the_experiment_a_cart_takes_many_rails_in_a_tick() {
    let shared = experimental("100");
    for x in 0..60 {
        put(&shared, (x, -60, 0), "rail[shape=east_west,waterlogged=false]");
    }
    put(&shared, (30, -60, 0), "detector_rail[powered=false,shape=east_west,waterlogged=false]");
    put(&shared, (60, -60, 0), "rail[shape=south_west,waterlogged=false]");
    for z in 1..30 {
        put(&shared, (60, -60, z), "rail[shape=north_south,waterlogged=false]");
    }
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)));
    assert!(!shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)), "there is one there");
    first(&shared, |v| v.vel = (20.0, 0.0, 0.0));
    run(&shared, 1);
    // Five blocks a tick is the most, less nothing: it slows before it is held to that.
    let at = first(&shared, |v| v.pos);
    assert!((at.0 - 5.5).abs() < 0.01 && (at.1 + 59.9).abs() < 1e-6, "{at:?}");
    let mut seen = false;
    for _ in 0..40 {
        run(&shared, 1);
        seen |= shared.world.blocks().property(shared.world.block_at(30, -60, 0).unwrap(), "powered") == Some("true");
    }
    assert!(seen, "the detector rail felt it go over");
    let at = first(&shared, |v| v.pos);
    assert!((at.0 - 60.5).abs() < 0.01 && at.2 > 10.0, "round the bend: {at:?}");
}

#[test]
fn with_the_experiment_a_cart_climbs_and_comes_down_a_hill() {
    let shared = experimental("40");
    put(&shared, (0, -60, 0), "rail[shape=east_west,waterlogged=false]");
    put(&shared, (1, -60, 0), "rail[shape=ascending_east,waterlogged=false]");
    put(&shared, (2, -60, 0), "stone");
    put(&shared, (2, -59, 0), "rail[shape=east_west,waterlogged=false]");
    put(&shared, (3, -60, 0), "stone");
    put(&shared, (3, -59, 0), "rail[shape=east_west,waterlogged=false]");
    put(&shared, (4, -60, 0), "rail[shape=ascending_west,waterlogged=false]");
    for x in 5..20 {
        put(&shared, (x, -60, 0), "rail[shape=east_west,waterlogged=false]");
    }
    put(&shared, (20, -60, 0), "stone");
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)));
    first(&shared, |v| v.vel = (0.7, 0.0, 0.0));
    let mut highest = f64::MIN;
    for _ in 0..200 {
        run(&shared, 1);
        highest = highest.max(first(&shared, |v| v.pos.1));
    }
    assert!((highest + 58.9).abs() < 1e-6, "over the top: {highest}");
    let at = first(&shared, |v| v.pos);
    assert!(at.0 > 5.0 && at.0 < 19.6 && (at.1 + 59.9).abs() < 1e-6, "and down again: {at:?}");
}

#[test]
fn with_the_experiment_a_powered_rail_sets_a_cart_off_and_one_without_power_holds_it() {
    let shared = experimental("8");
    put(&shared, (-1, -60, 0), "stone");
    put(&shared, (0, -61, 0), "redstone_block");
    put(&shared, (0, -60, 0), "powered_rail[powered=true,shape=east_west,waterlogged=false]");
    for x in 1..6 {
        put(&shared, (x, -60, 0), "rail[shape=east_west,waterlogged=false]");
    }
    put(&shared, (6, -60, 0), "powered_rail[powered=false,shape=east_west,waterlogged=false]");
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)));
    run(&shared, 1);
    let v = first(&shared, |v| v.vel);
    assert!((v.0 - 0.2).abs() < 1e-9, "a firm push away from the stone: {v:?}");
    run(&shared, 100);
    let (at, v) = first(&shared, |v| (v.pos, v.vel));
    assert!(at.0 > 6.0 && at.0 < 7.0 && v.0 == 0.0, "{at:?} {v:?}");
}

#[test]
fn with_the_experiment_a_cart_picks_up_a_creature_and_pushes_a_cart_it_runs_into() {
    let shared = experimental("8");
    for x in 0..20 {
        put(&shared, (x, -60, 0), "rail[shape=east_west,waterlogged=false]");
    }
    shared.mobs.summon(&shared, "pig", (4.5, -60.0, 0.5));
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)));
    assert!(shared.vehicles.place(&shared, "chest_minecart", None, (10, -60, 0)));
    first(&shared, |v| v.vel = (0.4, 0.0, 0.0));
    run(&shared, 15);
    assert_eq!(first(&shared, |v| v.riders.len()), 1, "the pig is in it");
    run(&shared, 60);
    let other = shared.vehicles.list()[1].pos;
    assert!(other.0 > 10.6, "pushed along: {other:?}");
}

#[test]
fn damage_hurts_boats_and_minecarts_and_breaks_them_when_they_have_had_enough() {
    let shared = flat();
    put(&shared, (0, -60, 0), "rail[shape=north_south,waterlogged=false]");
    assert!(shared.vehicles.place(&shared, "minecart", None, (0, -60, 0)));
    assert!(shared.vehicles.launch(&shared, "oak_boat", None, (3.5, -60.0, 0.5), 0.0));
    let cart = shared.vehicles.list().iter().find(|v| v.kind == "minecart").unwrap().id;
    let boat = shared.vehicles.list().iter().find(|v| v.kind == "oak_boat").unwrap().id;
    assert!(!shared.vehicles.damage(&shared, i32::MAX, 5.0));
    assert!(shared.vehicles.damage(&shared, cart, 4.0));
    assert!(shared.vehicles.what(cart).is_some(), "one blow does not break it");
    assert!(shared.vehicles.damage(&shared, cart, 1.0));
    assert!(shared.vehicles.what(cart).is_none(), "enough blows break it");
    assert!(shared.vehicles.damage(&shared, boat, 5.0));
    assert!(shared.vehicles.list().is_empty());
    assert_eq!(shared.drops.positions().len(), 2, "both drop themselves");
}

#[test]
fn who_rides_goes_along_every_tick() {
    let shared = flat();
    let slot = shared.players.reserve(ME.0, "Pilot", ME.1).unwrap();
    slot.apply_move(&titan_protocol::packets::play::PlayerMove { position: Some((3.5, -60.0, 1.5)), rotation: Some((45.0, 0.0)), on_ground: true });
    assert!(shared.vehicles.launch(&shared, "oak_boat", None, (3.5, -60.0, 0.5), 0.0));
    let id = first(&shared, |v| v.id);
    assert_eq!(shared.vehicles.mount(&shared, ME, (3.5, -60.0, 1.5), None, id), Some(false));
    // A plugin takes it across the world in one go: its pilot is there the same tick, still looking the same way.
    first(&shared, |v| v.pos = (90_000.5, 80.0, -4_000.5));
    shared.carry_riders();
    assert_eq!((slot.position(), slot.rotation()), ((90_000.5, 80.0, -4_000.5), (45.0, 0.0)));
    // Not once they have got out.
    shared.vehicles.dismount(&shared, ME.0).unwrap();
    first(&shared, |v| v.pos = (0.5, 80.0, 0.5));
    shared.carry_riders();
    assert_eq!(slot.position(), (90_000.5, 80.0, -4_000.5));
}
