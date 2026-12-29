//! `/random`'s sequences (`RandomSequences`): numbers by name that come out the same for the
//! same world, each where it was left. Kept as the game keeps them.

use std::collections::BTreeMap;

use titan_worldgen::random::Random;

use crate::nbt::{Tag, compound};

pub struct Sequences {
    salt: i32,
    with_world: bool,
    with_name: bool,
    all: BTreeMap<String, Random>,
}

impl Default for Sequences {
    fn default() -> Self {
        Self { salt: 0, with_world: true, with_name: true, all: BTreeMap::new() }
    }
}

/// What a sequence starts from: a number, and whether the world's seed and its own name count too.
pub type Start = (i32, bool, bool);

impl Sequences {
    fn made(name: &str, world: i64, (salt, with_world, with_name): Start) -> Random {
        Random::sequence(if with_world { world } else { 0 } ^ i64::from(salt), with_name.then_some(name))
    }

    pub fn between(&mut self, name: &str, world: i64, low: i32, high: i32) -> i32 {
        let start = (self.salt, self.with_world, self.with_name);
        let wide = i64::from(high) - i64::from(low) + 1;
        low.wrapping_add(self.all.entry(name.to_owned()).or_insert_with(|| Self::made(name, world, start)).next_int_bounded(wide as i32))
    }

    pub fn reset(&mut self, name: &str, world: i64, start: Option<Start>) {
        let start = start.unwrap_or((self.salt, self.with_world, self.with_name));
        self.all.insert(name.to_owned(), Self::made(name, world, start));
    }

    /// Forgets them all, and says how many there were; `start` is what they begin from after.
    pub fn clear(&mut self, start: Option<Start>) -> usize {
        if let Some(start) = start {
            (self.salt, self.with_world, self.with_name) = start;
        }
        std::mem::take(&mut self.all).len()
    }

    pub fn names(&self) -> Vec<String> {
        self.all.keys().cloned().collect()
    }

    /// Whether there is nothing to keep.
    pub fn is_plain(&self) -> bool {
        self.all.is_empty() && (self.salt, self.with_world, self.with_name) == (0, true, true)
    }

    pub fn to_tag(&self) -> Tag {
        let all = self.all.iter().map(|(name, r)| {
            let (lo, hi) = r.halves();
            (name.clone(), compound([("source", Tag::LongArray(vec![lo as i64, hi as i64]))]))
        });
        compound([("salt", Tag::Int(self.salt)), ("include_world_seed", Tag::Byte(i8::from(self.with_world))), ("include_sequence_id", Tag::Byte(i8::from(self.with_name))), ("sequences", Tag::Compound(all.collect()))])
    }

    pub fn from_tag(tag: &Tag) -> Self {
        let flag = |k: &str| tag.get(k).and_then(Tag::as_number).is_none_or(|n| n != 0.0);
        let mut all = BTreeMap::new();
        if let Some(Tag::Compound(kept)) = tag.get("sequences") {
            for (name, r) in kept {
                if let Some(Tag::LongArray(v)) = r.get("source") {
                    if let [lo, hi] = v[..] {
                        all.insert(name.clone(), Random::from_halves(lo as u64, hi as u64));
                    }
                }
            }
        }
        Self { salt: tag.get("salt").and_then(Tag::as_int).unwrap_or(0), with_world: flag("include_world_seed"), with_name: flag("include_sequence_id"), all }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sequence_is_the_games_and_goes_on_where_it_was_left() {
        // From the game's `RandomSequences`, for the seed 1234.
        let mut s = Sequences::default();
        let first: Vec<i32> = (0..6).map(|_| s.between("minecraft:a", 1234, 1, 100)).collect();
        assert_eq!(first, FIRST);
        let mut kept = Sequences::from_tag(&s.to_tag());
        assert_eq!(s.between("minecraft:a", 1234, 1, 1000), kept.between("minecraft:a", 1234, 1, 1000));
        kept.reset("minecraft:a", 1234, None);
        assert_eq!((0..6).map(|_| kept.between("minecraft:a", 1234, 1, 100)).collect::<Vec<_>>(), FIRST);
        kept.reset("minecraft:a", 1234, Some((7, false, false)));
        assert_eq!((0..4).map(|_| kept.between("minecraft:a", 1234, -5, 5)).collect::<Vec<_>>(), SALTED);
        assert_eq!((kept.clear(None), kept.is_plain()), (1, true));
    }

    const FIRST: [i32; 6] = [20, 1, 73, 25, 73, 80];
    const SALTED: [i32; 4] = [2, -2, 3, 3];
}
