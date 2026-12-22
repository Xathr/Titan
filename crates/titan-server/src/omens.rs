//! What falls on players in an ominous trial (`OminousItemSpawner`): an item hangs in the air
//! over somebody for a few seconds, then drops, or flies down if it is something that flies.

use std::sync::Mutex;

use titan_protocol::packets::play::{DataEntry, RemoveEntities, Sound, sound_source};

use crate::nbt::Tag;
use crate::players::frame;
use crate::state::Shared;
use crate::things::{self, Core, Fields, Keeper, Names, Thing, V3};

struct Omen {
    core: Core,
    stack: Vec<u8>,
    age: i64,
    /// When it lets go.
    at: i64,
}

things::has_core!(Omen);

impl Thing for Omen {
    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn kind(&self) -> &'static str {
        "ominous_item_spawner"
    }

    fn size(&self) -> (f64, f64) {
        (0.25, 0.25)
    }

    fn owner(&self) -> (i32, Option<uuid::Uuid>) {
        (0, None)
    }

    fn write(&self, _: &Shared, _: &Names, f: &mut Fields) {
        things::item_field(f, "item", &self.stack);
        f.push(("spawn_item_after_ticks".to_owned(), Tag::Long(self.at - self.age)));
    }

    fn read(&mut self, _: &Shared, _: &Names, t: &Tag) {
        if let Some(stack) = things::item(t, "item") {
            self.stack = stack;
        }
        (self.age, self.at) = (0, t.get("spawn_item_after_ticks").and_then(crate::script::snbt::number).map_or(0, |n| n as i64));
    }

    fn looks(&self, out: &mut Vec<DataEntry>) -> u8 {
        out.push(DataEntry::Raw(8, things::serial::STACK, self.stack.clone()));
        0
    }
}

/// Those of a dimension.
#[derive(Default)]
pub struct Omens(Mutex<Vec<Omen>>);

impl Omens {
    fn list(&self) -> std::sync::MutexGuard<'_, Vec<Omen>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn add(&self, shared: &Shared, at: V3, stack: Vec<u8>) {
        let mut omen = Omen { core: Core::new(shared, at, (0.0, 0.0, 0.0)), stack, age: 0, at: 60 + (shared.drops.roll() * 61.0) as i64 };
        things::born(shared, &mut omen);
        self.list().push(omen);
    }

    pub fn tick(&self, shared: &Shared) {
        let mut done = Vec::new();
        let noise = |name: &str, category: i32, pos: V3, volume: f32, pitch: f32| {
            if let Some(sound) = crate::sounds::id(name) {
                shared.players.broadcast_near(frame(&Sound { sound, source: category, pos, volume, pitch }), pos.0.floor() as i32, pos.2.floor() as i32);
            }
        };
        self.list().retain_mut(|o| {
            if !o.awake(shared) {
                return true;
            }
            o.age += 1;
            if o.age == o.at - 36 {
                noise("block.trial_spawner.about_to_spawn_item", sound_source::NEUTRAL, o.pos, 1.0, 1.0);
            }
            if o.age < o.at {
                return true;
            }
            done.push((o.id, o.cell(), o.pos, std::mem::take(&mut o.stack)));
            false
        });
        if done.is_empty() {
            return;
        }
        shared.players.broadcast(frame(&RemoveEntities { entity_ids: done.iter().map(|d| d.0).collect() }));
        for (_, cell, pos, stack) in done.into_iter().filter(|d| crate::drops::count_of(&d.3) > 0) {
            if crate::dispenser::launch(shared, &stack, pos, (0.0, -1.0, 0.0)) {
                let name = crate::container::item_of(&stack).and_then(crate::drops::item_name).unwrap_or("");
                if let Some((name, volume, (low, high))) = crate::dispenser::flight(name).and_then(|f| f.sound) {
                    noise(name, sound_source::NEUTRAL, pos, volume, (low + shared.drops.roll() * (high - low)) as f32);
                }
            } else {
                shared.drops.spawn(&shared.players, shared.next_entity_id(), pos, stack);
            }
            shared.players.broadcast_near(frame(&titan_protocol::packets::play::LevelEvent { event: 3021, pos: cell, data: 1 }), cell.0, cell.2);
        }
    }
}

impl Keeper for Omens {
    fn each(&self, f: &mut dyn FnMut(&mut dyn Thing) -> bool) {
        let _ = self.list().iter_mut().all(|t| f(t));
    }

    fn take(&self, _: &Shared, id: i32) -> bool {
        let mut list = self.list();
        list.iter().position(|t| t.id == id).map(|i| list.remove(i)).is_some()
    }

    fn make(&self, _: &Shared, kind: &'static str, core: Core, set: &mut dyn FnMut(&mut dyn Thing) -> bool) -> bool {
        if kind != "ominous_item_spawner" {
            return false;
        }
        let mut t = Omen { core, stack: vec![0], age: 0, at: 0 };
        if set(&mut t) {
            self.list().push(t);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_item_hangs_there_and_then_falls_or_flies() {
        let shared = crate::script::tests::flat(None);
        let stack = |name: &str| crate::drops::stack_of(crate::drops::item_named(name).unwrap(), 1);
        shared.omens.add(&shared, (0.5, -55.0, 0.5), stack("diamond"));
        shared.omens.add(&shared, (0.5, -55.0, 0.5), stack("wind_charge"));
        for _ in 0..58 {
            shared.omens.tick(&shared);
        }
        assert!(shared.omens.list().len() == 2 && shared.drops.positions().is_empty());
        for _ in 0..70 {
            shared.omens.tick(&shared);
        }
        assert!(shared.omens.list().is_empty());
        assert_eq!(shared.drops.positions().len(), 1);
        assert!(crate::things::seen(&shared).iter().any(|t| t.kind == "wind_charge"));
    }
}
