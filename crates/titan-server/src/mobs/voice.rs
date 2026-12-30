//! What creatures sound like: the voices pigs, cows, chickens, wolves and cats come with
//! (`pig_sound_variant` and the rest), and their footsteps.

use serde_json::Value;

use super::*;
use crate::script::bare;
use crate::steps::{Gait, Trod};

/// The list a creature's voice is one of.
fn voices(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Pig => "pig_sound_variant",
        Kind::Cow => "cow_sound_variant",
        Kind::Chicken => "chicken_sound_variant",
        Kind::Wolf => "wolf_sound_variant",
        Kind::Cat => "cat_sound_variant",
        _ => return None,
    })
}

/// The name of a creature's voice: the one it was given, or else one that goes with who it is.
pub(super) fn voice(kind: Kind, uuid: Uuid, given: Option<u8>) -> Option<&'static str> {
    let all = crate::config_data::registry_names(voices(kind)?);
    let i = given.map(usize::from).filter(|i| *i < all.len()).unwrap_or((uuid.as_u128() % all.len().max(1) as u128) as usize);
    all.get(i).map(String::as_str)
}

/// The voice a saved creature was given.
pub(super) fn from_game(tag: &crate::nbt::Tag) -> Option<u8> {
    let kind = Kind::of_structure(bare(tag.get("id")?.as_str()?))?;
    let id = crate::config_data::registry_entry_id(voices(kind)?, bare(tag.get("sound_variant")?.as_str()?))?;
    u8::try_from(id).ok()
}

/// One of a creature's own sounds ("ambient", "hurt", "death", "step"), if it makes one.
pub(super) fn says(m: &Mob, what: &str) -> Option<i32> {
    if m.kind == Kind::Warden && what == "ambient" {
        return warden::mutters(m).and_then(crate::sounds::id);
    }
    if let Some((list, voice)) = voices(m.kind).zip(voice(m.kind, m.uuid, m.view.voice)) {
        if let Some((_, theirs)) = crate::extras::of(list).find(|(n, _)| *n == voice) {
            let set = [if m.baby > 0 { "baby_sounds" } else { "adult_sounds" }].iter().map(|k| &theirs[*k]).find(|v| v.is_object()).unwrap_or(theirs);
            let sound: &Value = &set[format!("{what}_sound")];
            return sound.as_str().or_else(|| sound["sound_id"].as_str()).and_then(|s| crate::sounds::id(bare(s)));
        }
        let named = format!("entity.{}_{voice}.{what}", m.kind.name());
        if m.baby == 0
            && let Some(sound) = crate::sounds::id(&named)
        {
            return Some(sound);
        }
    }
    let name = m.kind.ambient().split('.').nth(1).unwrap_or_default();
    let young = |name: &str| crate::sounds::id(&format!("entity.baby_{name}.{what}")).or_else(|| crate::sounds::id(&format!("entity.{name}.{what}_baby")));
    if m.kind == Kind::SulfurCube && m.baby > 0 {
        return crate::sounds::id(&format!("entity.small_sulfur_cube.{what}"));
    }
    if m.kind == Kind::Goat && m.marks.has(SCREAMING) && what != "step" {
        return crate::sounds::id(&format!("entity.goat.screaming.{what}"));
    }
    Some(m.baby).filter(|b| *b > 0).and_then(|_| young(name)).or_else(|| crate::sounds::id(&format!("entity.{name}.{what}"))).or_else(|| {
        // (Copper golems and tadpoles have nothing to say; some have another word for it.)
        crate::sounds::id(m.kind.ambient()).filter(|_| what == "ambient" && !matches!(m.kind, Kind::CopperGolem | Kind::Tadpole))
    })
}

/// What it says now and then, by its mood.
pub(super) fn idle(m: &Mob, rng: &mut Rng) -> Option<i32> {
    let what = match m.kind {
        // (A bat at rest is mostly quiet.)
        Kind::Bat if m.view.ways.hangs && rng.next() % 4 != 0 => return None,
        Kind::Sniffer if sniffing::quiet(m) => return None,
        Kind::Wolf if m.angry > 0 => "growl",
        Kind::Wolf if rng.next() % 3 == 0 => if m.tamed && m.health < 20.0 { "whine" } else { "pant" },
        Kind::Cat if !m.tamed => "stray_ambient",
        Kind::Cat if m.love > 0 => "purr",
        Kind::Cat if rng.next() % 4 == 0 => "purreow",
        Kind::Allay if m.held().is_some() => "ambient_with_item",
        Kind::Allay => "ambient_without_item",
        Kind::Panda if panda_is(m, "aggressive") => "aggressive_ambient",
        Kind::Panda if panda_is(m, "worried") => "worried_ambient",
        _ => "ambient",
    };
    says(m, what)
}

/// Whose ears its sounds are for.
pub(super) fn source(kind: Kind) -> i32 {
    if kind.hostile() { sound_source::HOSTILE } else { sound_source::NEUTRAL }
}

/// It has moved (or not): its step is heard, if it has come far enough for one.
pub(super) fn tread(shared: &Shared, m: &mut Mob) {
    // (Some make none: they fly, or the game has them go quietly.)
    if m.mount.is_some() || m.dead > 0 || m.kind.flies() || matches!(m.kind, Kind::Shulker | Kind::Bat | Kind::Breeze | Kind::Silverfish | Kind::Endermite | Kind::Guardian | Kind::ElderGuardian | Kind::Squid | Kind::GlowSquid | Kind::Vex | Kind::Phantom) {
        m.view.stride.rest(m.pos);
        return;
    }
    let half = m.kind.attr().width / 2.0 * if m.baby > 0 { 0.5 } else { 1.0 };
    let Some(trod) = m.view.stride.go(shared, m.pos, Gait { on_ground: m.on_ground, half, ..Default::default() }) else { return };
    if m.marks.has(SILENT) {
        return;
    }
    let play = |sound: Option<i32>, volume: f32, pitch: f32| {
        if let Some(sound) = sound {
            crate::sounds::near(shared, sound, source(m.kind), m.pos, (volume, pitch), None);
        }
    };
    let ridden = m.rider.is_some();
    match trod {
        Trod::Water(speed) => {
            if m.kind == Kind::SkeletonHorse {
                let what = match m.on_ground {
                    false => "swim",
                    true if !ridden => "step_water",
                    true => {
                        m.view.stride.gallop += 1;
                        match m.view.stride.gallop {
                            ..=5 => "step_water",
                            n if n % 3 == 0 => "gallop_water",
                            _ => "swim",
                        }
                    }
                };
                play(crate::sounds::id(&format!("entity.skeleton_horse.{what}")), if m.on_ground { 0.3 } else { (speed * 25.0).min(0.1) }, crate::steps::splash(shared));
                return;
            }
            let own = match m.kind {
                Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish | Kind::Tadpole => crate::sounds::id("entity.fish.swim"),
                Kind::Dolphin | Kind::Axolotl | Kind::Drowned | Kind::Turtle | Kind::Nautilus | Kind::ZombieNautilus => says(m, "swim"),
                Kind::Slime | Kind::MagmaCube | Kind::SulfurCube => None,
                kind if kind.hostile() => crate::sounds::id("entity.hostile.swim"),
                _ => None,
            };
            play(own.or_else(|| crate::sounds::id("entity.generic.swim")), if m.kind == Kind::Turtle { speed * 1.5 } else { speed }, crate::steps::splash(shared));
        }
        Trod::On(cell, state) => {
            let blocks = shared.world.blocks();
            let block = blocks.name_of(state);
            match m.kind {
                Kind::Bee | Kind::Allay | Kind::HappyGhast | Kind::Cod | Kind::Salmon | Kind::TropicalFish | Kind::Pufferfish | Kind::Tadpole | Kind::Nautilus | Kind::ZombieNautilus => {}
                Kind::SulfurCube if cube::full(m) => {}
                Kind::Horse | Kind::Donkey | Kind::Mule | Kind::ZombieHorse | Kind::SkeletonHorse => {
                    if blocks.liquid_of(state).is_some() {
                        return;
                    }
                    let over = shared.world.block_at_resident(cell.0, cell.1 + 1, cell.2).map_or("", |s| blocks.name_of(s));
                    let set = crate::sounds::of(if over == "snow" { over } else { block });
                    let (volume, pitch, wooden) = set.map_or((1.0, 1.0, false), |s| (s.volume, s.pitch, s.wooden));
                    let named = |what: &str| crate::sounds::id(&format!("entity.{}.{what}", if m.baby > 0 { "baby_horse" } else { "horse" }));
                    let wood = crate::sounds::id("entity.horse.step_wood");
                    if ridden {
                        m.view.stride.gallop += 1;
                        let n = m.view.stride.gallop;
                        if n <= 5 {
                            play(wood, volume * 0.15, pitch);
                        } else if n % 3 == 0 {
                            play(crate::sounds::id("entity.horse.gallop"), volume * 0.15, pitch);
                            if m.kind == Kind::Horse && crate::enchant::chance(10) == 0 {
                                play(named("breathe"), volume * 0.6, pitch);
                            }
                        }
                    } else {
                        play(if wooden { wood } else { named("step") }, volume * 0.15, pitch);
                    }
                }
                Kind::Camel => play(crate::sounds::id(if crate::steps::sandy(block) { "entity.camel.step_sand" } else { "entity.camel.step" }), 1.0, 1.0),
                Kind::CamelHusk => play(crate::sounds::id(if crate::steps::sandy(block) { "entity.camel_husk.step_sand" } else { "entity.camel_husk.step" }), 0.4, 1.0),
                Kind::IronGolem => play(says(m, "step"), 1.0, 1.0),
                Kind::CopperGolem => play(crate::sounds::id(["entity.copper_golem.step", "entity.copper_golem.step", "entity.copper_golem_weathered.step", "entity.copper_golem_oxidized.step"][(m.look.max(0) as usize).min(3)]), 1.0, 1.0),
                Kind::Warden => play(says(m, "step"), 10.0, 1.0),
                Kind::Strider => {
                    let lava = blocks.liquid_of(state).is_some();
                    play(crate::sounds::id(if lava { "entity.strider.step_lava" } else { "entity.strider.step" }), 1.0, 1.0);
                }
                Kind::Turtle => play(crate::sounds::id(if m.baby > 0 { "entity.turtle.shamble_baby" } else { "entity.turtle.shamble" }), 0.15, 1.0),
                Kind::CaveSpider => play(crate::sounds::id("entity.spider.step"), 0.15, 1.0),
                Kind::ZombifiedPiglin => play(crate::sounds::id("entity.zombie.step"), 0.15, 1.0),
                Kind::TraderLlama => play(crate::sounds::id("entity.llama.step"), 0.15, 1.0),
                // The rest have a step of their own, or sound of what they walk on.
                _ => match says(m, "step") {
                    Some(own) => play(Some(own), 0.15, 1.0),
                    None => crate::steps::on(shared, block, source(m.kind), m.pos, (0.15, 1.0), None),
                },
            }
            let (kind, at) = (m.kind, m.pos);
            m.view.stride.ring(shared, block, source(kind), at, None);
        }
    }
}

/// It came down hard: the thud, and the sound of what it came down on.
pub(super) fn thud(shared: &Shared, m: &Mob, harm: f32) {
    if m.marks.has(SILENT) {
        return;
    }
    let who = if m.kind.hostile() && !matches!(m.kind, Kind::Slime | Kind::MagmaCube | Kind::Ghast | Kind::Phantom | Kind::Shulker | Kind::Hoglin) { "hostile" } else { "generic" };
    if let Some(sound) = crate::sounds::id(&format!("entity.{who}.{}_fall", if harm > 4.0 { "big" } else { "small" })) {
        crate::sounds::near(shared, sound, source(m.kind), m.pos, (1.0, 1.0), None);
    }
    let under = block_here(shared, cell(m.pos.0), cell(m.pos.1 - 0.2), cell(m.pos.2));
    if let Some((set, fall)) = crate::sounds::of(under).and_then(|s| Some((s, s.fall?))) {
        crate::sounds::near(shared, fall, source(m.kind), m.pos, (set.volume * 0.5, set.pitch * 0.75), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creatures_have_voices_of_their_own_and_keep_them() {
        let shared = crate::mobs::tests::flat_with_a_player();
        let mut rng = Rng(5);
        let mut pig = make(&shared, Kind::Pig, (0.5, -60.0, 0.5), None, &mut rng);
        let said = |m: &Mob, what: &str| says(m, what).and_then(crate::sounds::name);
        let list = crate::config_data::registry_names("pig_sound_variant");
        pig.view.voice = list.iter().position(|n| n == "mini").map(|i| i as u8);
        assert_eq!((said(&pig, "ambient"), said(&pig, "step")), (Some("entity.pig_mini.ambient"), Some("entity.pig.step")));
        let kept = Kept::of(&pig).to_game();
        assert_eq!(kept.get("sound_variant").and_then(crate::nbt::Tag::as_str), Some("minecraft:mini"));
        assert_eq!(from_game(&kept), pig.view.voice);
        pig.baby = 100;
        assert_eq!(said(&pig, "hurt"), Some("entity.baby_pig.hurt"));
        // The rest say what they always did.
        let zombie = make(&shared, Kind::Zombie, (0.5, -60.0, 0.5), None, &mut rng);
        let creeper = make(&shared, Kind::Creeper, (0.5, -60.0, 0.5), None, &mut rng);
        assert_eq!((said(&zombie, "death"), said(&zombie, "step"), said(&creeper, "step")), (Some("entity.zombie.death"), Some("entity.zombie.step"), None));
    }
}
