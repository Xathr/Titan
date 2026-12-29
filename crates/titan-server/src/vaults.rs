//! Trial chamber vaults (`VaultBlockEntity`).
//!
//! A vault wakes for a player in reach who has not had its reward, and shows what it may give,
//! something else each second. Its key used on it unlocks it: what its table gives is thrown out
//! one thing a second. Each player is rewarded once by each vault (it remembers the last 128).
//!
//! What a vault keeps is with the other block entities, laid out as the game has it: `config`,
//! `shared_data` (what players' games are told) and `server_data`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use titan_protocol::packets::play::{BlockEntityData, LevelEvent};
use uuid::Uuid;

use crate::blockentity::{Shown, VAULT_TYPE};
use crate::menu::Stack;
use crate::nbt::{Tag, compound};
use crate::players::{PlayerSlot, frame};
use crate::state::Shared;

type Pos = (i32, i32, i32);
type Fields = Vec<(String, Tag)>;

/// How many players a vault remembers it has rewarded.
const REMEMBERED: usize = 128;

#[derive(Default)]
pub struct Vaults {
    /// Those with something to do, and when they next do it.
    awake: Mutex<BTreeMap<Pos, i64>>,
    /// When each last said that a key does not fit.
    refused: Mutex<BTreeMap<Pos, i64>>,
    /// The list of who was rewarded where from before vaults were kept as the game keeps them.
    old: Mutex<Option<PathBuf>>,
    started: std::sync::atomic::AtomicBool,
}

/// What a vault goes by.
struct Config {
    table: String,
    /// The table it shows things from, if not the one it gives from.
    shows: Option<String>,
    key: Stack,
    wakes: f64,
    sleeps: f64,
}

/// A vault's data, read.
struct Vault {
    config: Config,
    /// The config as it was written.
    written: Option<Tag>,
    shown: Vec<u8>,
    near: Vec<Uuid>,
    range: f64,
    rewarded: Vec<Uuid>,
    resumes: i64,
    items: Vec<Vec<u8>>,
    total: i32,
}

/// The settings a trial chamber's vault comes with.
fn config_tag(ominous: bool) -> Tag {
    let (table, key) = if ominous { ("reward_ominous", "ominous_trial_key") } else { ("reward", "trial_key") };
    compound([("loot_table", Tag::String(format!("minecraft:chests/trial_chambers/{table}"))), ("key_item", compound([("id", Tag::String(format!("minecraft:{key}"))), ("count", Tag::Int(1))]))])
}

/// An item with no slot, as the game writes one that lies in no list of slots.
fn lone(stack: &[u8]) -> Option<Tag> {
    match crate::playerdata::item_tag(0, stack)? {
        Tag::Compound(all) => Some(Tag::Compound(all.into_iter().filter(|(k, _)| k != "Slot").collect())),
        _ => None,
    }
}

fn ids(list: Option<&Tag>) -> Vec<Uuid> {
    list.and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(crate::script::uuid_of).collect()
}

fn id_list(list: &[Uuid]) -> Tag {
    Tag::List(list.iter().map(|id| int_uuid(*id)).collect())
}

pub fn int_uuid(id: Uuid) -> Tag {
    let v = id.as_u128();
    Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])
}

impl Config {
    fn read(tag: &Tag) -> Self {
        let number = |k: &str, usual: f64| tag.get(k).and_then(crate::script::snbt::number).filter(|n| n.is_finite()).unwrap_or(usual);
        let name = |k: &str| tag.get(k).and_then(Tag::as_str).map(|t| t.trim_start_matches("minecraft:").to_owned());
        let key = match tag.get("key_item") {
            Some(key) => crate::playerdata::item_from_tag(key).unwrap_or_default(),
            None => Vec::new(),
        };
        Self { table: name("loot_table").unwrap_or_else(|| "chests/trial_chambers/reward".to_owned()), shows: name("override_loot_table_to_display"), key: Stack::from_raw(&key), wakes: number("activation_range", 4.0), sleeps: number("deactivation_range", 4.5) }
    }
}

impl Vault {
    /// A vault's data; where it has none (nobody has come near yet), as it was made.
    fn at(shared: &Shared, pos: Pos) -> Self {
        let data = shared.world.entities().shown(pos).filter(|s| s.kind == VAULT_TYPE).map_or_else(Vec::new, |s| s.data);
        let part = |k: &str| data.iter().find(|(n, _)| n == k).map(|(_, t)| t);
        let written = part("config").cloned().or_else(|| made_ominous(&shared.world, pos).then(|| config_tag(true)));
        let config = Config::read(written.as_ref().unwrap_or(&config_tag(false)));
        let server = part("server_data");
        let told = part("shared_data");
        Self {
            config,
            written,
            shown: told.and_then(|t| t.get("display_item")).and_then(crate::playerdata::item_from_tag).unwrap_or_else(|| vec![0]),
            near: ids(told.and_then(|t| t.get("connected_players"))),
            range: told.and_then(|t| t.get("connected_particles_range")).and_then(crate::script::snbt::number).unwrap_or(4.5),
            rewarded: ids(server.and_then(|t| t.get("rewarded_players"))),
            resumes: server.and_then(|t| t.get("state_updating_resumes_at")).and_then(crate::script::snbt::number).map_or(0, |n| n as i64),
            items: server.and_then(|t| t.get("items_to_eject")).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(crate::playerdata::item_from_tag).collect(),
            total: server.and_then(|t| t.get("total_ejections_needed")).and_then(Tag::as_int).unwrap_or(0),
        }
    }

    fn shared_data(&self) -> Tag {
        let mut out: Fields = lone(&self.shown).map(|i| ("display_item".to_owned(), i)).into_iter().collect();
        if !self.near.is_empty() {
            out.push(("connected_players".to_owned(), id_list(&self.near)));
        }
        if self.range != 4.5 {
            out.push(("connected_particles_range".to_owned(), Tag::Double(self.range)));
        }
        Tag::Compound(out)
    }

    fn keep(&self, shared: &Shared, pos: Pos) {
        let server = compound([("rewarded_players", id_list(&self.rewarded)), ("state_updating_resumes_at", Tag::Long(self.resumes)), ("items_to_eject", Tag::List(self.items.iter().filter_map(|i| lone(i)).collect())), ("total_ejections_needed", Tag::Int(self.total))]);
        let mut data: Fields = self.written.iter().map(|c| ("config".to_owned(), c.clone())).collect();
        data.extend([("shared_data".to_owned(), self.shared_data()), ("server_data".to_owned(), server)]);
        shared.world.entities().set_shown(pos, Shown { kind: VAULT_TYPE, data });
    }

    /// Tells the players about what it shows and whom it reaches out to.
    fn tell(&self, shared: &Shared, pos: Pos) {
        shared.world.forget_encoding((pos.0 >> 4, pos.2 >> 4));
        shared.players.broadcast_near(frame(&BlockEntityData { pos, kind: VAULT_TYPE, nbt: crate::nbt::write_network(&compound([("shared_data", self.shared_data())])) }), pos.0, pos.2);
    }

    /// Something of what it may give (`cycleDisplayItemFromLootTable`).
    fn show_another(&mut self, shared: &Shared, pos: Pos, state: &str) {
        self.shown = vec![0];
        if self.config.key.is_empty() || state == "inactive" {
            return;
        }
        let mut all = crate::script::loot::gift(shared, self.config.shows.as_ref().unwrap_or(&self.config.table), centre(pos));
        if !all.is_empty() {
            let at = (shared.drops.roll() * all.len() as f64) as usize;
            self.shown = all.swap_remove(at.min(all.len() - 1));
        }
    }

    /// Who is in reach and has not had its reward: awake for them, or asleep.
    fn look_round(&mut self, shared: &Shared, pos: Pos, reach: f64, now: i64) -> &'static str {
        self.near = shared.players.lively_ids().into_iter().filter(|(id, p)| within(*p, pos, reach) && !self.rewarded.contains(id)).map(|(id, _)| id).collect();
        self.near.sort_unstable();
        self.resumes = now + 20;
        if self.near.is_empty() { "inactive" } else { "active" }
    }

    /// `VaultState.tickAndGetNext`
    fn step(&mut self, shared: &Shared, pos: Pos, state: &str, now: i64) -> &'static str {
        match state {
            "active" => self.look_round(shared, pos, self.config.sleeps, now),
            "unlocking" => {
                self.resumes = now + 20;
                "ejecting"
            }
            "ejecting" => {
                // (The last of the list goes first, each a little higher in its sound.)
                let left = self.items.len();
                let Some(item) = self.items.pop() else {
                    self.total = 0;
                    return self.look_round(shared, pos, self.config.sleeps, now);
                };
                let along = if self.total == 1 { 1.0 } else { 1.0 - (left as f32 - 1.0) / (self.total as f32 - 1.0) };
                throw(shared, pos, item);
                event(shared, 3017, pos, 0);
                crate::redstone::sound(shared, "block.vault.eject_item", pos, 1.0, 0.8 + 0.4 * along);
                self.shown = self.items.last().cloned().unwrap_or_else(|| vec![0]);
                self.resumes = now + 20;
                "ejecting"
            }
            _ => self.look_round(shared, pos, self.config.wakes, now),
        }
    }

    /// Goes from one state to another, with what is seen and heard of it.
    fn turn(&mut self, shared: &Shared, pos: Pos, from: &str, to: &str) {
        let blocks = shared.world.blocks();
        let Some(block) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return };
        let ominous = i32::from(blocks.property(block, "ominous") == Some("true"));
        let _ = shared.edit_block(pos, blocks.changed(block, &[("vault_state", to)]));
        if from == "ejecting" {
            crate::redstone::sound(shared, "block.vault.close_shutter", pos, 1.0, 1.0);
        }
        match to {
            "inactive" => {
                self.shown = vec![0];
                event(shared, 3016, pos, ominous);
            }
            "active" => {
                if crate::container::item_of(&self.shown).is_none() {
                    self.show_another(shared, pos, to);
                }
                event(shared, 3015, pos, ominous);
            }
            "unlocking" => crate::redstone::sound(shared, "block.vault.insert_item", pos, 1.0, 1.0),
            _ => crate::redstone::sound(shared, "block.vault.open_shutter", pos, 1.0, 1.0),
        }
    }
}

/// Whether the land was made with an ominous vault here. (One placed since goes by the usual
/// settings unless it was told others, as in the game.)
fn made_ominous(world: &crate::world::World, pos: Pos) -> bool {
    let blocks = world.blocks();
    let ominous = |s: u16| blocks.name_of(s) == "vault" && blocks.property(s, "ominous") == Some("true");
    world.block_at_resident(pos.0, pos.1, pos.2).is_some_and(ominous) && world.as_made(pos).is_some_and(ominous)
}

/// The settings of a vault nobody has come near yet, for the game to find in a saved chunk.
pub fn made(world: &crate::world::World, pos: Pos) -> Tag {
    compound([("id", Tag::String("minecraft:vault".to_owned())), ("x", Tag::Int(pos.0)), ("y", Tag::Int(pos.1)), ("z", Tag::Int(pos.2)), ("keepPacked", Tag::Byte(0)), ("config", config_tag(made_ominous(world, pos)))])
}

fn state_of(shared: &Shared, pos: Pos) -> Option<&'static str> {
    let blocks = shared.world.blocks();
    let s = shared.world.block_at_resident(pos.0, pos.1, pos.2).filter(|s| blocks.name_of(*s) == "vault")?;
    blocks.property(s, "vault_state")
}

fn centre(pos: Pos) -> (f64, f64, f64) {
    (f64::from(pos.0) + 0.5, f64::from(pos.1) + 0.5, f64::from(pos.2) + 0.5)
}

/// `BlockPos.closerThan`, from the block somebody stands in.
fn within(p: (f64, f64, f64), pos: Pos, reach: f64) -> bool {
    let d = (p.0.floor() - f64::from(pos.0), p.1.floor() - f64::from(pos.1), p.2.floor() - f64::from(pos.2));
    d.0 * d.0 + d.1 * d.1 + d.2 * d.2 < reach * reach
}

fn event(shared: &Shared, event: i32, pos: Pos, data: i32) {
    shared.players.broadcast_near(frame(&LevelEvent { event, pos, data }), pos.0, pos.2);
}

/// `DropItemDispenseBehavior.spawnItem`, upwards with little spread.
fn throw(shared: &Shared, pos: Pos, item: Vec<u8>) {
    let roll = || shared.drops.roll();
    let _ = roll();
    let about = |mid: f64| mid + 0.017_227_5 * 2.0 * (roll() - roll());
    let vel = (about(0.0), about(0.2), about(0.0));
    let from = (f64::from(pos.0) + 0.5, f64::from(pos.1) + 1.2 - 0.125, f64::from(pos.2) + 0.5);
    shared.drops.spawn_moving(&shared.players, shared.next_entity_id(), from, vel, item, 10);
}

impl Vaults {
    /// Where a world's list from older versions is.
    pub fn set_folder(&self, dir: &Path) {
        *self.old.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("vaults.txt"));
    }

    /// Once: takes in the old list, and finds those left in the midst of something.
    fn start(&self, shared: &Shared) {
        if self.started.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let file = self.old.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((file, text)) = file.and_then(|f| Some((f.clone(), std::fs::read_to_string(f).ok()?))) {
            for line in text.lines() {
                let p: Vec<&str> = line.split_whitespace().collect();
                let n = |i: usize| p.get(i).and_then(|v| v.parse::<i32>().ok());
                let (Some(x), Some(y), Some(z)) = (n(0), n(1), n(2)) else { continue };
                if shared.world.entities().shows((x, y, z)).is_some() {
                    continue;
                }
                let players: Vec<Uuid> = p.get(3).map(|list| list.split(',').filter_map(|u| u.parse().ok()).collect()).unwrap_or_default();
                // (Without settings: which it was made with is known when somebody comes near.)
                shared.world.entities().set_shown((x, y, z), Shown { kind: VAULT_TYPE, data: vec![("server_data".to_owned(), compound([("rewarded_players", id_list(&players))]))] });
            }
            let _ = std::fs::remove_file(file);
        }
        let mut awake = self.awake.lock().unwrap_or_else(|e| e.into_inner());
        for (pos, shown) in shared.world.entities().shown_of(VAULT_TYPE) {
            let part = |k: &str, of: &str| shown.data.iter().find(|(n, _)| n == k).and_then(|(_, t)| t.get(of)).is_some_and(|t| t.as_list().is_none_or(|l| !l.is_empty()));
            if part("shared_data", "display_item") || part("shared_data", "connected_players") || part("server_data", "items_to_eject") {
                awake.insert(pos, 0);
            }
        }
    }

    pub fn tick(&self, shared: &Shared) {
        self.start(shared);
        let now = shared.world_ticks();
        if now % 20 == 0 {
            self.find(shared);
        }
        let mut awake = self.awake.lock().unwrap_or_else(|e| e.into_inner());
        if awake.is_empty() {
            return;
        }
        let blocks = shared.world.blocks();
        awake.retain(|&pos, resumes| {
            let Some(block) = shared.world.block_at_resident(pos.0, pos.1, pos.2) else { return true };
            let Some(state) = Some(block).filter(|b| blocks.name_of(*b) == "vault").and_then(|b| blocks.property(b, "vault_state")) else { return false };
            let cycles = now % 20 == 0 && state == "active";
            if now < *resumes && !cycles {
                return true;
            }
            let mut vault = Vault::at(shared, pos);
            let before = (vault.shown.clone(), vault.near.clone());
            if cycles {
                vault.show_another(shared, pos, state);
            }
            // (The world's clock may have been behind the one it was kept by.)
            vault.resumes = vault.resumes.min(now + 20);
            let mut next = state;
            if now >= vault.resumes {
                next = vault.step(shared, pos, state, now);
                if next != state {
                    vault.turn(shared, pos, state, next);
                }
            }
            *resumes = vault.resumes;
            let asleep = next == "inactive";
            if (&vault.shown, &vault.near) != (&before.0, &before.1) {
                vault.keep(shared, pos);
                vault.tell(shared, pos);
            } else if !asleep && state != "active" {
                vault.keep(shared, pos);
            }
            !asleep
        });
    }

    /// The vaults somebody has come near.
    fn find(&self, shared: &Shared) {
        const REACH: i32 = 5;
        let blocks = shared.world.blocks();
        for p in shared.players.lively() {
            let at = (p.0.floor() as i32, p.1.floor() as i32, p.2.floor() as i32);
            let low = (at.0 - REACH, at.1 - REACH, at.2 - REACH);
            let all = shared.world.box_resident(low, (at.0 + REACH, at.1 + REACH, at.2 + REACH));
            let wide = 2 * REACH + 1;
            for (i, _) in all.iter().enumerate().filter(|(_, s)| s.is_some_and(|s| blocks.name_of(s) == "vault")) {
                let i = i as i32;
                let pos = (low.0 + i % wide, low.1 + i / (wide * wide), low.2 + i / wide % wide);
                self.awake.lock().unwrap_or_else(|e| e.into_inner()).entry(pos).or_insert(0);
            }
        }
    }

    /// A player used what they hold on a vault. False if that does nothing to it.
    pub fn use_on(&self, shared: &Shared, slot: &PlayerSlot<'_>, pos: Pos) -> bool {
        let held = slot.held_stack();
        if held.is_empty() || state_of(shared, pos) != Some("active") {
            return false;
        }
        if let Some(count) = self.insert(shared, pos, slot.uuid(), &held) {
            shared.statistics.item(slot.uuid(), crate::statistics::kind::USED, Some(held.item), 1);
            if slot.spends() {
                let mut left = vec![0];
                for _ in 0..count {
                    left = slot.use_one(slot.selected_hotbar()).unwrap_or_else(|| vec![0]);
                }
                shared.players.send_to(slot.entity_id(), frame(&titan_protocol::packets::play::SetPlayerInventory { slot: crate::players::shown_slot(slot.selected_hotbar()), stack: left }));
            }
        }
        true
    }

    /// `VaultBlockEntity.Server.tryInsertKey`: how many keys it took, if it did.
    fn insert(&self, shared: &Shared, pos: Pos, who: Uuid, held: &Stack) -> Option<i32> {
        let state = state_of(shared, pos)?;
        let now = shared.world_ticks();
        let mut vault = Vault::at(shared, pos);
        if vault.config.key.is_empty() || state == "inactive" {
            return None;
        }
        let refuse = |sound: &str| {
            let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
            refused.retain(|_, t| now < *t + 15 && *t <= now);
            if let std::collections::btree_map::Entry::Vacant(place) = refused.entry(pos) {
                place.insert(now);
                crate::redstone::sound(shared, sound, pos, 1.0, 1.0);
            }
        };
        let key = &vault.config.key;
        if held.item != key.item || held.data != key.data || held.count < key.count {
            refuse("block.vault.insert_item_fail");
            return None;
        }
        if vault.rewarded.contains(&who) {
            refuse("block.vault.reject_rewarded_player");
            return None;
        }
        let count = key.count;
        let items = crate::script::loot::for_player(shared, &vault.config.table, centre(pos), who, held.to_raw());
        if items.is_empty() {
            return None;
        }
        vault.total = items.len() as i32;
        vault.items = items;
        vault.shown = vault.items.last().cloned().unwrap_or_else(|| vec![0]);
        vault.turn(shared, pos, state, "unlocking");
        vault.rewarded.push(who);
        if vault.rewarded.len() > REMEMBERED {
            vault.rewarded.remove(0);
        }
        vault.look_round(shared, pos, vault.config.sleeps, now);
        vault.resumes = now + 14;
        vault.keep(shared, pos);
        vault.tell(shared, pos);
        self.awake.lock().unwrap_or_else(|e| e.into_inner()).insert(pos, vault.resumes);
        Some(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Shared {
        let config = crate::config::Config { world_dir: PathBuf::new(), world_type: "flat".to_owned(), online_mode: false, ..Default::default() };
        Shared::new(config, Default::default()).unwrap()
    }

    fn stack(name: &str) -> Stack {
        Stack::from_raw(&crate::playerdata::item_from_tag(&compound([("id", Tag::String(name.to_owned())), ("count", Tag::Int(2))])).unwrap())
    }

    fn run(shared: &Shared, ticks: u32) {
        for _ in 0..ticks {
            shared.advance_world();
            shared.vaults.tick(shared);
        }
    }

    #[test]
    fn a_vault_opens_once_for_each_player_and_only_to_its_key() {
        let shared = flat();
        let pos = (0, -60, 0);
        shared.world.chunk_body(0, 0);
        shared.edit_block(pos, shared.world.blocks().parse_state("vault[facing=north,ominous=false,vault_state=active]").unwrap()).unwrap();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert_eq!(shared.vaults.insert(&shared, pos, a, &stack("ominous_trial_key")), None, "the wrong key");
        assert_eq!(shared.vaults.insert(&shared, pos, a, &stack("trial_key")), Some(1));
        assert_eq!(state_of(&shared, pos), Some("unlocking"));
        let vault = Vault::at(&shared, pos);
        assert_eq!((vault.rewarded.clone(), vault.items.last()), (vec![a], Some(&vault.shown)), "what comes next is shown");
        let waiting = vault.items.len();
        run(&shared, 13);
        assert_eq!(state_of(&shared, pos), Some("unlocking"), "for fourteen ticks");
        run(&shared, 2);
        assert_eq!(state_of(&shared, pos), Some("ejecting"));
        assert!(shared.drops.positions().is_empty(), "nothing out yet");
        run(&shared, 21);
        assert_eq!(shared.drops.positions().len(), 1, "one thing a second");
        run(&shared, 20 * waiting as u32 + 1);
        assert_eq!(state_of(&shared, pos), Some("inactive"), "nobody near: asleep again");
        assert!(Vault::at(&shared, pos).items.is_empty());
        // Awake for somebody else, but shut to the first.
        shared.edit_block(pos, shared.world.blocks().parse_state("vault[facing=north,ominous=false,vault_state=active]").unwrap()).unwrap();
        assert_eq!(shared.vaults.insert(&shared, pos, a, &stack("trial_key")), None, "once for each player");
        assert_eq!(shared.vaults.insert(&shared, pos, b, &stack("trial_key")), Some(1));
    }

    #[test]
    fn a_vault_is_kept_as_the_game_keeps_it() {
        let shared = flat();
        let pos = (3, -60, 3);
        shared.world.chunk_body(0, 0);
        shared.edit_block(pos, shared.world.blocks().parse_state("vault[facing=north,ominous=true,vault_state=active]").unwrap()).unwrap();
        let read = |s: &str| crate::script::snbt::parse(s).unwrap();
        // One told its own settings, as a structure's is, with a player it knows.
        let mut told = read("{id:\"minecraft:vault\",x:3,y:-60,z:3,config:{loot_table:\"minecraft:chests/trial_chambers/reward_ominous\",key_item:{id:\"minecraft:ominous_trial_key\",count:1}},server_data:{rewarded_players:[[I;0,0,0,7]]}}");
        shared.world.entities().take_in_from_game(std::slice::from_ref(&told));
        assert_eq!(shared.vaults.insert(&shared, pos, Uuid::from_u128(7), &stack("ominous_trial_key")), None);
        assert_eq!(shared.vaults.insert(&shared, pos, Uuid::from_u128(8), &stack("ominous_trial_key")), Some(1));
        let names = |_: Pos| Some("vault");
        let kept = shared.world.entities().to_game((0, 0), &names);
        let of = |k: &str, f: &str| kept[0].get(k).and_then(|t| t.get(f)).cloned();
        assert_eq!(of("server_data", "rewarded_players"), Some(read("[[I;0,0,0,7],[I;0,0,0,8]]")));
        assert_eq!(of("config", "key_item"), told.get("config").and_then(|c| c.get("key_item")).cloned());
        assert!(of("shared_data", "display_item").is_some());
        // Its own business stays its own.
        let sent = shared.world.entities().in_chunk((0, 0)).into_iter().find(|e| e.0 == pos).unwrap();
        let (sent, _) = crate::nbt::read_network(&sent.2).unwrap();
        assert!(sent.get("shared_data").is_some() && sent.get("server_data").is_none() && sent.get("config").is_none());
        told = made(&shared.world, pos);
        assert_eq!(told.get("config").and_then(|c| c.get("loot_table")).and_then(Tag::as_str), Some("minecraft:chests/trial_chambers/reward"), "one put down later has the usual settings");
    }
}
