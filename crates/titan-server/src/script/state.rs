//! What commands keep: tags on players, `/data` storage, markers, scheduled
//! functions, chunks kept loaded, stopwatches and the tick rate.
//!
//! It is saved in `commands.dat` in the world folder; what the game keeps too (scheduled
//! functions, forced chunks, stopwatches, random sequences) in the game's files, and storage where the
//! game keeps it (`data/<namespace>/command_storage.dat`), so a data pack's own
//! data goes with the world.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::snbt::{self, Reader};
use super::{Cell, Res, Source, V3, done, number, position, take, word};
use crate::attributes::{ALL as ATTRIBUTES, Instance};
use crate::nbt::{Tag, compound};
use crate::state::Shared;

/// A `marker`.
#[derive(Clone, Debug)]
pub struct Marker {
    pub id: i32,
    pub uuid: Uuid,
    pub dim: u8,
    pub pos: V3,
    pub rot: (f32, f32),
    /// Its fields besides those: `Tags`, `data`, `CustomName`.
    pub nbt: Tag,
}

impl Marker {
    pub fn tags(&self) -> Vec<String> {
        self.nbt.get("Tags").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(Tag::as_str).map(str::to_owned).collect()
    }

    pub fn name(&self) -> String {
        match self.nbt.get("CustomName") {
            Some(Tag::String(s)) => s.clone(),
            Some(t) => t.get("text").and_then(Tag::as_str).unwrap_or("Marker").to_owned(),
            None => "Marker".to_owned(),
        }
    }
}

/// How fast the world runs (`/tick`).
pub struct TickRate {
    /// Ticks a second, as the bits of an `f32`.
    rate: AtomicU32,
    frozen: AtomicBool,
    /// Ticks left to run while frozen, and ticks left to run as fast as they go.
    steps: AtomicI64,
    sprint: AtomicI64,
    sprinting: Mutex<Option<(Instant, i64)>>,
}

impl Default for TickRate {
    fn default() -> Self {
        Self { rate: AtomicU32::new(20.0f32.to_bits()), frozen: AtomicBool::new(false), steps: AtomicI64::new(0), sprint: AtomicI64::new(0), sprinting: Mutex::default() }
    }
}

impl TickRate {
    pub fn rate(&self) -> f32 {
        f32::from_bits(self.rate.load(Ordering::Relaxed))
    }

    /// Whether the next tick is to follow at once.
    pub fn is_sprinting(&self) -> bool {
        self.sprint.load(Ordering::Relaxed) > 0
    }

    /// Whether the world moves this tick, counting a step or a sprint's tick off.
    pub fn moves(&self, shared: &Shared) -> bool {
        if self.is_sprinting() {
            if self.sprint.fetch_sub(1, Ordering::Relaxed) == 1 {
                self.report(shared);
            }
            return true;
        }
        !self.frozen.load(Ordering::Relaxed) || (self.steps.load(Ordering::Relaxed) > 0 && self.steps.fetch_sub(1, Ordering::Relaxed) > 0)
    }

    fn report(&self, shared: &Shared) {
        if let Some((began, ticks)) = self.sprinting.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let ticks = ticks - self.sprint.load(Ordering::Relaxed);
            let took = began.elapsed().as_secs_f64().max(1e-9);
            let line = format!("Sprint completed with {:.0} ticks per second, or {:.2} ms per tick", ticks as f64 / took, took * 1000.0 / ticks.max(1) as f64);
            tracing::info!("{line}");
            shared.players.broadcast_everywhere(crate::players::frame(&titan_protocol::packets::play::SystemChat::new(line)));
        }
    }

    /// What tells a player's game how fast the world runs, if that is not as usual.
    pub fn join_packet(&self) -> Option<titan_protocol::packets::play::TickingState> {
        let packet = self.packet();
        (packet.frozen || packet.rate != 20.0).then_some(packet)
    }

    fn packet(&self) -> titan_protocol::packets::play::TickingState {
        titan_protocol::packets::play::TickingState { rate: self.rate(), frozen: self.frozen.load(Ordering::Relaxed) }
    }
}

#[derive(Default)]
struct Kept {
    /// Attributes changed, by who and which.
    attributes: HashMap<Uuid, BTreeMap<usize, Instance>>,
    tags: HashMap<Uuid, Vec<String>>,
    storage: BTreeMap<String, Tag>,
    markers: Vec<Marker>,
    /// When (by the world's ticks) a function is to run.
    schedule: Vec<(i64, String)>,
    forced: BTreeSet<(u8, i32, i32)>,
    stopwatches: HashMap<String, (Instant, Duration)>,
    /// How players show on locator bars, where `/waypoint` changed it.
    icons: HashMap<Uuid, crate::locator::Icon>,
    sequences: super::sequences::Sequences,
}

/// The game's own files for what it keeps of this, in the world folder and in a dimension's.
const SCHEDULED: &str = "data/minecraft/scheduled_events.dat";
const STOPWATCHES: &str = "data/minecraft/stopwatches.dat";
const SEQUENCES: &str = "data/minecraft/random_sequences.dat";
const TICKETS: &str = "data/minecraft/chunk_tickets.dat";

impl Kept {
    /// Takes in what the game's files say.
    fn take_in_from_game(&mut self, world: &std::path::Path) {
        use crate::nbt::read_data;
        for event in read_data(&world.join(SCHEDULED)).iter().filter_map(|d| d.get("events")?.as_list()).flatten() {
            let Some(call) = event.get("callback") else { continue };
            if let (Some(at), Some(id)) = (event.get("trigger_time").and_then(Tag::as_number), call.get("id").and_then(Tag::as_str)) {
                let tag = call.get("type").and_then(Tag::as_str).is_some_and(|t| t.ends_with("function_tag"));
                self.schedule.push((at as i64, if tag { format!("#{}", super::full(id)) } else { super::full(id) }));
            }
        }
        if let Some(Tag::Compound(all)) = read_data(&world.join(STOPWATCHES)).as_ref().and_then(|d| d.get("stopwatches")) {
            for (id, ms) in all {
                self.stopwatches.insert(id.clone(), (Instant::now(), Duration::from_millis(snbt::number(ms).unwrap_or(0.0).max(0.0) as u64)));
            }
        }
        if let Some(all) = read_data(&world.join(SEQUENCES)) {
            self.sequences = super::sequences::Sequences::from_tag(&all);
        }
        for dim in (0..3).chain(crate::land::worlds().map(|w| w.0)) {
            for ticket in read_data(&land_of(world, dim).join(TICKETS)).iter().filter_map(|d| d.get("tickets")?.as_list()).flatten() {
                if let (Some("minecraft:forced"), Some(Tag::IntArray(at))) = (ticket.get("type").and_then(Tag::as_str), ticket.get("chunk_pos")) {
                    if let [x, z] = at[..] {
                        self.forced.insert((dim, x, z));
                    }
                }
            }
        }
    }

    /// Writes them. (One with nothing in it only where there is one already.)
    fn to_game(&self, world: &std::path::Path) -> std::io::Result<()> {
        let write = |path: PathBuf, empty: bool, data: Tag| if empty && !path.exists() { Ok(()) } else { crate::nbt::save_data(&path, data) };
        let events = self.schedule.iter().map(|(at, id)| {
            let (kind, name) = id.strip_prefix('#').map_or(("minecraft:function", id.as_str()), |tag| ("minecraft:function_tag", tag));
            compound([("trigger_time", Tag::Long(*at)), ("id", Tag::String(id.clone())), ("callback", compound([("type", Tag::String(kind.to_owned())), ("id", Tag::String(name.to_owned()))]))])
        });
        write(world.join(SCHEDULED), self.schedule.is_empty(), compound([("events", Tag::List(events.collect()))]))?;
        let watches = self.stopwatches.iter().map(|(id, (from, had))| (id.clone(), Tag::Long((*had + from.elapsed()).as_millis() as i64)));
        write(world.join(STOPWATCHES), self.stopwatches.is_empty(), compound([("stopwatches", Tag::Compound(watches.collect()))]))?;
        write(world.join(SEQUENCES), self.sequences.is_plain(), self.sequences.to_tag())?;
        for dim in (0..3).chain(crate::land::worlds().map(|w| w.0)) {
            // (Level 31 is that of a chunk whose creatures move: `ChunkMap.FORCED_TICKET_LEVEL`.)
            let all: Vec<Tag> = self.forced.iter().filter(|f| f.0 == dim).map(|f| compound([("chunk_pos", Tag::IntArray(vec![f.1, f.2])), ("type", Tag::String("minecraft:forced".to_owned())), ("level", Tag::Int(31))])).collect();
            write(land_of(world, dim).join(TICKETS), all.is_empty(), compound([("tickets", Tag::List(all))]))?;
        }
        Ok(())
    }
}

fn land_of(world: &std::path::Path, dim: u8) -> PathBuf {
    crate::layout::land(&crate::state::folder_of(world, dim))
}

/// What commands keep, the same for every dimension.
#[derive(Default)]
pub struct Script {
    kept: Mutex<Kept>,
    folder: Option<PathBuf>,
    dirty: AtomicBool,
    pub rate: TickRate,
    packs: std::sync::RwLock<std::sync::Arc<super::packs::Packs>>,
    /// Whether the packs' `load` functions have run since they were read.
    loaded: AtomicBool,
    /// Functions to run as the reward of an advancement, and for whom.
    rewards: Mutex<Vec<(Uuid, String)>>,
    /// Who struck whom last, and which player did, by entity id, each with the tick.
    blows: Mutex<HashMap<i32, [(i32, i64); 2]>>,
    /// Templates made by structure blocks but not written down, by name, as they would be in the file.
    templates: Mutex<HashMap<String, std::sync::Arc<Vec<u8>>>>,
}

impl Script {
    /// A template that was made but not written down.
    pub fn template(&self, id: &str) -> Option<std::sync::Arc<Vec<u8>>> {
        self.templates.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    /// Keeps one, or forgets it.
    pub fn keep_template(&self, id: &str, raw: Option<Vec<u8>>) {
        let mut all = self.templates.lock().unwrap_or_else(|e| e.into_inner());
        match raw {
            Some(raw) => all.insert(id.to_owned(), std::sync::Arc::new(raw)),
            None => all.remove(id),
        };
    }

    /// `LivingEntity.setLastHurtByMob` and `setLastHurtByPlayer`: the game forgets each after a hundred ticks.
    pub fn struck(&self, victim: i32, by: i32, player: bool, now: i64) {
        if by == 0 || by == victim {
            return;
        }
        let mut blows = self.blows.lock().unwrap_or_else(|e| e.into_inner());
        if blows.len() >= 256 {
            blows.retain(|_, b| b.iter().any(|b| now - b.1 <= 100));
        }
        let b = blows.entry(victim).or_insert([(0, i64::MIN / 2); 2]);
        b[0] = (by, now);
        if player {
            b[1] = (by, now);
        }
    }

    fn blow(&self, victim: i32, which: usize, now: i64) -> Option<i32> {
        self.blows.lock().unwrap_or_else(|e| e.into_inner()).get(&victim).map(|b| b[which]).filter(|b| now - b.1 <= 100).map(|b| b.0)
    }

    /// Who struck it last, by entity id.
    pub fn attacker_of(&self, victim: i32, now: i64) -> Option<i32> {
        self.blow(victim, 0, now)
    }

    /// The player who did, though something else may have since.
    pub fn player_behind(&self, victim: i32, now: i64) -> Option<i32> {
        self.blow(victim, 1, now)
    }
}

fn ints(uuid: Uuid) -> Tag {
    let v = uuid.as_u128();
    Tag::IntArray(vec![(v >> 96) as i32, (v >> 64) as i32, (v >> 32) as i32, v as i32])
}

fn read_file(path: &std::path::Path) -> Option<Tag> {
    crate::nbt::read_root(&crate::nbt::ungzip(&std::fs::read(path).ok()?).ok()?).ok()
}

fn write_file(path: &std::path::Path, tag: &Tag) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, crate::nbt::gzip(&crate::nbt::write_root(tag)))?;
    std::fs::rename(temp, path)
}

impl Script {
    pub fn load(folder: Option<PathBuf>, next_id: &dyn Fn() -> i32) -> Self {
        let mut kept = Kept::default();
        if let Some(dir) = &folder {
            kept.take_in_from_game(dir);
            if let Some(root) = read_file(&dir.join("commands.dat")) {
                let list = |key: &str| root.get(key).and_then(Tag::as_list).unwrap_or(&[]).to_vec();
                if let Some(Tag::Compound(players)) = root.get("tags") {
                    for (id, tags) in players {
                        if let Ok(id) = Uuid::parse_str(id) {
                            kept.tags.insert(id, tags.as_list().unwrap_or(&[]).iter().filter_map(Tag::as_str).map(str::to_owned).collect());
                        }
                    }
                }
                for m in list("markers") {
                    let n = |k: &str| -> Vec<f64> { m.get(k).and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(snbt::number).collect() };
                    let (pos, rot) = (n("Pos"), n("Rotation"));
                    let (Some(Tag::IntArray(u)), &[x, y, z]) = (m.get("UUID"), &pos[..]) else { continue };
                    let uuid = Uuid::from_u128(u.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)));
                    kept.markers.push(Marker { id: next_id(), uuid, dim: m.get("Dim").and_then(Tag::as_int).unwrap_or(0) as u8, pos: (x, y, z), rot: (rot.first().copied().unwrap_or(0.0) as f32, rot.get(1).copied().unwrap_or(0.0) as f32), nbt: m.get("nbt").cloned().unwrap_or_else(|| Tag::Compound(Vec::new())) });
                }
                // (Those that follow were kept here once, by older versions.)
                for s in list("schedule") {
                    if let (Some(Tag::Long(at)), Some(id)) = (s.get("at"), s.get("function").and_then(Tag::as_str)) {
                        kept.schedule.push((*at, id.to_owned()));
                    }
                }
                for f in list("forced") {
                    if let Tag::IntArray(v) = f {
                        if let [d, x, z] = v[..] {
                            kept.forced.insert((d as u8, x, z));
                        }
                    }
                }
                for a in list("attributes") {
                    let (Some(Tag::IntArray(u)), Some(name)) = (a.get("who"), a.get("id").and_then(Tag::as_str)) else { continue };
                    let Some(which) = crate::attributes::id_of(name) else { continue };
                    let who = Uuid::from_u128(u.iter().fold(0u128, |a, &p| (a << 32) | u128::from(p as u32)));
                    let laid = a.get("laid").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|l| Some((l.get("id")?.as_str()?.to_owned(), l.get("amount").and_then(snbt::number)?, l.get("operation").and_then(Tag::as_int)?))).collect();
                    kept.attributes.entry(who).or_default().insert(which, Instance { base: a.get("base").and_then(snbt::number), laid });
                }
                if let Some(Tag::Compound(all)) = root.get("locator_bar_icons") {
                    for (who, icon) in all {
                        if let (Ok(who), Some(style)) = (Uuid::parse_str(who), icon.get("style").and_then(Tag::as_str)) {
                            kept.icons.insert(who, crate::locator::Icon { style: style.to_owned(), color: icon.get("color").and_then(Tag::as_int) });
                        }
                    }
                }
                if let Some(Tag::Compound(all)) = root.get("stopwatches") {
                    for (id, ms) in all {
                        kept.stopwatches.insert(id.clone(), (Instant::now(), Duration::from_millis(snbt::number(ms).unwrap_or(0.0) as u64)));
                    }
                }
            }
            // Storage: where the game keeps it now, and where it did before.
            let mut take_in = |space: &str, path: &std::path::Path| {
                let Some(root) = read_file(path) else { return };
                if let Some(Tag::Compound(all)) = root.get("data").and_then(|d| d.get("contents")) {
                    for (id, tag) in all {
                        kept.storage.entry(format!("{space}:{id}")).or_insert_with(|| tag.clone());
                    }
                }
            };
            for entry in std::fs::read_dir(dir.join("data")).into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.path().is_dir() {
                    take_in(&name, &entry.path().join("command_storage.dat"));
                } else if let Some(space) = name.strip_prefix("command_storage_").and_then(|n| n.strip_suffix(".dat")) {
                    take_in(space, &entry.path());
                }
            }
        }
        Self { kept: Mutex::new(kept), folder, ..Default::default() }
    }

    /// The world's folder, if it is saved.
    pub fn world(&self) -> Option<PathBuf> {
        self.folder.clone()
    }

    pub fn packs(&self) -> std::sync::Arc<super::packs::Packs> {
        self.packs.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_packs(&self, packs: super::packs::Packs) {
        *self.packs.write().unwrap_or_else(|e| e.into_inner()) = std::sync::Arc::new(packs);
        self.loaded.store(false, Ordering::Relaxed);
    }

    /// True the first time it is asked after the packs were read.
    pub fn first_tick(&self) -> bool {
        !self.loaded.swap(true, Ordering::Relaxed)
    }

    pub fn reward(&self, player: Uuid, function: &str) {
        self.rewards.lock().unwrap_or_else(|e| e.into_inner()).push((player, function.to_owned()));
    }

    pub fn take_rewards(&self) -> Vec<(Uuid, String)> {
        std::mem::take(&mut *self.rewards.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn change<R>(&self, f: impl FnOnce(&mut Kept) -> R) -> R {
        self.dirty.store(true, Ordering::Relaxed);
        f(&mut self.kept())
    }

    /// Writes what changed since the last time.
    pub fn save(&self) {
        let Some(dir) = &self.folder else { return };
        if !self.dirty.swap(false, Ordering::Relaxed) {
            return;
        }
        let kept = self.kept();
        let markers = kept.markers.iter().map(|m| compound([("UUID", ints(m.uuid)), ("Dim", Tag::Int(i32::from(m.dim))), ("Pos", Tag::List(vec![Tag::Double(m.pos.0), Tag::Double(m.pos.1), Tag::Double(m.pos.2)])), ("Rotation", Tag::List(vec![Tag::Float(m.rot.0), Tag::Float(m.rot.1)])), ("nbt", m.nbt.clone())])).collect();
        let root = compound([
            ("tags", Tag::Compound(kept.tags.iter().filter(|(_, t)| !t.is_empty()).map(|(id, t)| (id.to_string(), Tag::List(t.iter().cloned().map(Tag::String).collect()))).collect())),
            ("markers", Tag::List(markers)),
            ("attributes", Tag::List(kept.attributes.iter().flat_map(|(who, all)| all.iter().map(|(name, a)| {
                let mut f = vec![("who".to_owned(), ints(*who)), ("id".to_owned(), Tag::String(ATTRIBUTES[*name].name.to_owned())), ("laid".to_owned(), Tag::List(a.laid.iter().map(|l| compound([("id", Tag::String(l.0.clone())), ("amount", Tag::Double(l.1)), ("operation", Tag::Int(l.2))])).collect()))];
                f.extend(a.base.map(|b| ("base".to_owned(), Tag::Double(b))));
                Tag::Compound(f)
            }).collect::<Vec<_>>()).collect())),
            ("locator_bar_icons", Tag::Compound(kept.icons.iter().map(|(who, icon)| {
                let mut f = vec![("style".to_owned(), Tag::String(icon.style.clone()))];
                f.extend(icon.color.map(|c| ("color".to_owned(), Tag::Int(c))));
                (who.to_string(), Tag::Compound(f))
            }).collect())),
        ]);
        let mut spaces: BTreeMap<&str, Vec<(String, Tag)>> = BTreeMap::new();
        for (id, tag) in &kept.storage {
            if let Some((space, path)) = id.split_once(':') {
                spaces.entry(space).or_default().push((path.to_owned(), tag.clone()));
            }
        }
        let mut wrote = write_file(&dir.join("commands.dat"), &root).and(kept.to_game(dir));
        for (space, all) in spaces {
            let tag = compound([("data", compound([("contents", Tag::Compound(all))])), ("DataVersion", Tag::Int(crate::anvil::DATA_VERSION))]);
            wrote = wrote.and(write_file(&dir.join("data").join(space).join("command_storage.dat"), &tag));
        }
        if let Err(err) = wrote {
            self.dirty.store(true, Ordering::Relaxed);
            tracing::error!(%err, "could not save what commands keep; will try again");
        }
    }

    /// Asks for or changes `/random`'s sequences.
    pub fn sequences<R>(&self, f: impl FnOnce(&mut super::sequences::Sequences) -> R) -> R {
        self.change(|k| f(&mut k.sequences))
    }

    pub fn tags_of(&self, player: Uuid) -> Vec<String> {
        self.kept().tags.get(&player).cloned().unwrap_or_default()
    }

    pub fn tag_player(&self, player: Uuid, tag: &str, add: bool) -> bool {
        self.change(|k| crate::mobs::script::retag(k.tags.entry(player).or_default(), tag, add))
    }

    pub fn storage(&self, id: &str) -> Tag {
        self.kept().storage.get(id).cloned().unwrap_or_else(|| Tag::Compound(Vec::new()))
    }

    /// Looks at a storage without copying it. Its owner is held for that long: `f` may ask nothing else of it.
    pub fn look_at_storage<R>(&self, id: &str, f: impl FnOnce(&Tag) -> R) -> R {
        match self.kept().storage.get(id) {
            Some(tag) => f(tag),
            None => f(&Tag::Compound(Vec::new())),
        }
    }

    /// Changes a storage where it is; `f` says how many things it changed.
    pub fn alter_storage(&self, id: &str, f: impl FnOnce(&mut Tag) -> super::Res<usize>) -> super::Res<usize> {
        self.change(|k| match k.storage.get_mut(id) {
            Some(tag) => f(tag),
            None => {
                let mut tag = Tag::Compound(Vec::new());
                let changed = f(&mut tag)?;
                if changed > 0 {
                    k.storage.insert(id.to_owned(), tag);
                }
                Ok(changed)
            }
        })
    }

    pub fn store(&self, id: &str, tag: Tag) {
        self.change(|k| k.storage.insert(id.to_owned(), tag));
    }

    pub fn markers(&self, dim: u8) -> Vec<Marker> {
        self.kept().markers.iter().filter(|m| m.dim == dim).cloned().collect()
    }

    pub fn marker(&self, uuid: Uuid) -> Option<Marker> {
        self.kept().markers.iter().find(|m| m.uuid == uuid).cloned()
    }

    pub fn add_marker(&self, marker: Marker) {
        self.change(|k| k.markers.push(marker));
    }

    pub fn change_marker<R>(&self, uuid: Uuid, f: impl FnOnce(&mut Marker) -> R) -> Option<R> {
        self.change(|k| k.markers.iter_mut().find(|m| m.uuid == uuid).map(f))
    }

    pub fn drop_marker(&self, uuid: Uuid) -> bool {
        self.change(|k| {
            let before = k.markers.len();
            k.markers.retain(|m| m.uuid != uuid);
            k.markers.len() != before
        })
    }

    /// Runs a function later: instead of those already waiting, or as well as them.
    pub fn plan(&self, at: i64, id: &str, instead: bool) {
        self.change(|k| {
            if instead {
                k.schedule.retain(|s| s.1 != id);
            }
            k.schedule.push((at, id.to_owned()));
        });
    }

    pub fn unplan(&self, id: &str) -> usize {
        self.change(|k| {
            let before = k.schedule.len();
            k.schedule.retain(|s| s.1 != id);
            before - k.schedule.len()
        })
    }

    /// The functions whose time has come, the earliest first.
    pub fn due(&self, now: i64) -> Vec<String> {
        let mut kept = self.kept();
        if !kept.schedule.iter().any(|s| s.0 <= now) {
            return Vec::new();
        }
        self.dirty.store(true, Ordering::Relaxed);
        let (mut due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut kept.schedule).into_iter().partition(|s| s.0 <= now);
        kept.schedule = later;
        due.sort_by_key(|s| s.0);
        due.into_iter().map(|s| s.1).collect()
    }

    /// The chunks `/forceload` keeps in a dimension.
    pub fn forced(&self, dim: u8) -> Vec<(i32, i32)> {
        self.kept().forced.iter().filter(|f| f.0 == dim).map(|f| (f.1, f.2)).collect()
    }

    /// What `/attribute` changed on someone.
    pub fn attributes_of(&self, who: Uuid) -> BTreeMap<usize, Instance> {
        self.kept().attributes.get(&who).cloned().unwrap_or_default()
    }

    /// The packet that tells games of the attributes changed on a creature, if any were.
    pub fn attribute_packet(&self, who: Uuid, entity_id: i32, usual: &dyn Fn(&str) -> Option<f64>) -> Option<Vec<u8>> {
        let all = self.kept().attributes.get(&who)?.clone();
        let list: Vec<crate::effects::Attribute> = all.into_iter().map(|(id, a)| (id as i32, a.base.or_else(|| usual(ATTRIBUTES[id].name)).unwrap_or(ATTRIBUTES[id].usual), a.laid)).collect();
        (!list.is_empty()).then(|| crate::effects::attribute_packet(entity_id, &list))
    }

    /// How a player shows on locator bars, if `/waypoint` changed it.
    pub fn icon_of(&self, who: Uuid) -> Option<crate::locator::Icon> {
        self.kept().icons.get(&who).cloned()
    }

    pub fn set_icon(&self, who: Uuid, icon: crate::locator::Icon) {
        self.change(|k| if icon == Default::default() { k.icons.remove(&who) } else { k.icons.insert(who, icon) });
    }

    pub fn stopwatch(&self, id: &str) -> Option<f64> {
        self.kept().stopwatches.get(id).map(|(from, had)| (*had + from.elapsed()).as_secs_f64())
    }
}

/// `/stopwatch <create|query|restart|remove> <id>`.
pub fn stopwatch(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let script = &src.shared.script;
    let what = word(r, "create, query, restart or remove")?;
    let id = super::full(word(r, "The stopwatch")?);
    let there = script.stopwatch(&id);
    let missing = || format!("! There is no stopwatch {id}");
    match what {
        "create" => {
            if there.is_some() {
                return Err(format!("! The stopwatch {id} already exists"));
            }
            script.change(|k| k.stopwatches.insert(id.clone(), (Instant::now(), Duration::ZERO)));
            Ok((1, format!("Created stopwatch {id}")))
        }
        "query" => {
            let seconds = there.ok_or_else(missing)?;
            let scale: f64 = super::maybe(r, "The scale", 1.0)?;
            Ok(((seconds * scale) as i32, format!("Stopwatch {id} has run for {seconds:.2} seconds")))
        }
        "restart" => {
            there.ok_or_else(missing)?;
            script.change(|k| k.stopwatches.insert(id.clone(), (Instant::now(), Duration::ZERO)));
            Ok((1, format!("Restarted stopwatch {id}")))
        }
        "remove" => {
            there.ok_or_else(missing)?;
            script.change(|k| k.stopwatches.remove(&id));
            Ok((1, format!("Removed stopwatch {id}")))
        }
        other => Err(format!("! {other}? Use create, query, restart or remove")),
    }
}

/// So many ticks: `30`, `30t`, `5s`, `2d`.
pub fn ticks(r: &mut Reader<'_>, what: &str) -> Res<i64> {
    let w = word(r, what)?;
    // The suffix is a single ASCII letter, so only strip it when the last char
    // is one of the three; slicing by bytes would split a multi-byte last char.
    let (n, by) = match w.as_bytes().last() {
        Some(b't' | b's' | b'd') if w.len() > 1 => (&w[..w.len() - 1], match w.as_bytes()[w.len() - 1] { b't' => 1.0, b's' => 20.0, _ => 24_000.0 }),
        _ => (w, 1.0),
    };
    let n = n.parse::<f64>().ok().filter(|n| *n >= 0.0 && n.is_finite()).ok_or_else(|| format!("! Not a time: {w} (such as 30, 30t, 5s or 1d)"))?;
    Ok((n * by).round() as i64)
}

/// `/tick <query|rate|freeze|unfreeze|step|sprint>`.
pub fn tick(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    use titan_protocol::packets::play::TickingStep;
    let shared = &src.shared;
    let rate = &shared.script.rate;
    let tell = || {
        shared.players.broadcast_everywhere(crate::players::frame(&rate.packet()));
        shared.players.broadcast_everywhere(crate::players::frame(&TickingStep { steps: rate.steps.load(Ordering::Relaxed) as i32 }));
    };
    let stop_sprint = || {
        let going = rate.sprint.swap(0, Ordering::Relaxed) > 0;
        if going {
            rate.report(shared);
        }
        going
    };
    match word(r, "query, rate, freeze, unfreeze, step or sprint")? {
        "query" => {
            let (now, frozen) = (rate.rate(), rate.frozen.load(Ordering::Relaxed));
            let how = if rate.is_sprinting() { "sprinting" } else if frozen { "frozen" } else { "running" };
            let took = shared.stats.tick_times(Duration::from_secs(5)).map_or(0.0, |t| t.average);
            Ok((now as i32, format!("The game is {how}. Target rate: §a{now:.1}§r ticks per second (§a{:.1}§r ms a tick). Average time a tick: §a{took:.1}§r ms", 1000.0 / now)))
        }
        "rate" => {
            let new: f32 = number(r, "The rate")?;
            if !(1.0..=10_000.0).contains(&new) {
                return Err("! The rate must be from 1 to 10000 ticks a second".to_owned());
            }
            rate.rate.store(new.to_bits(), Ordering::Relaxed);
            tell();
            Ok((new as i32, format!("Set the target tick rate to §a{new:.1}§r per second")))
        }
        what @ ("freeze" | "unfreeze") => {
            let freeze = what == "freeze";
            if freeze {
                stop_sprint();
                rate.steps.store(0, Ordering::Relaxed);
            }
            rate.frozen.store(freeze, Ordering::Relaxed);
            tell();
            Ok((i32::from(freeze), if freeze { "The game is frozen".to_owned() } else { "The game runs normally".to_owned() }))
        }
        "step" => {
            if take(r, "stop") {
                let had = rate.steps.swap(0, Ordering::Relaxed);
                tell();
                return if had > 0 { Ok((1, "Interrupted the current tick step".to_owned())) } else { Err("! No tick step in progress".to_owned()) };
            }
            let n = if done(r) { 1 } else { ticks(r, "How many ticks")? };
            if !rate.frozen.load(Ordering::Relaxed) {
                return Err("! Unable to step the game: it must be frozen first (/tick freeze)".to_owned());
            }
            rate.steps.store(n, Ordering::Relaxed);
            tell();
            Ok((1, format!("Stepping {n} tick(s)")))
        }
        "sprint" => {
            if take(r, "stop") {
                return if stop_sprint() { Ok((1, "Interrupted the current tick sprint".to_owned())) } else { Err("! No tick sprint in progress".to_owned()) };
            }
            let n = ticks(r, "How many ticks")?.max(1);
            stop_sprint();
            *rate.sprinting.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), n));
            rate.sprint.store(n, Ordering::Relaxed);
            Ok((1, format!("Sprinting through {n} ticks")))
        }
        other => Err(format!("! {other}? Use query, rate, freeze, unfreeze, step or sprint")),
    }
}

/// `/forceload <add|remove|query>`: chunks that stay loaded with nobody near.
pub fn forceload(src: &Source, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let script = &src.shared.script;
    let dim = src.shared.dim;
    let what = word(r, "add, remove or query")?;
    let column = |r: &mut Reader<'_>| -> Res<(i32, i32)> {
        let (x, z) = (word(r, "x")?, word(r, "z")?);
        let p = position(src, &mut Reader::new(&format!("{x} {} {z}", if x.starts_with('^') { "^" } else { "~" })))?;
        Ok((p.0.floor() as i32 >> 4, p.2.floor() as i32 >> 4))
    };
    let shown = |list: &[(i32, i32)]| list.iter().map(|c| format!("[{}, {}]", c.0, c.1)).collect::<Vec<_>>().join(", ");
    if what == "remove" && take(r, "all") {
        script.change(|k| k.forced.retain(|f| f.0 != dim));
        return Ok((0, format!("Unmarked all force loaded chunks in {}", src.shared.dimension_name())));
    }
    if what == "query" && done(r) {
        let all = script.forced(dim);
        return Ok((all.len() as i32, if all.is_empty() { "No force loaded chunks were found here".to_owned() } else { format!("{} force loaded chunk(s) were found at: {}", all.len(), shown(&all)) }));
    }
    let a = column(r)?;
    if what == "query" {
        return if script.forced(dim).contains(&a) { Ok((1, format!("The chunk at {} is marked for force loading", shown(&[a])))) } else { Err(format!("! The chunk at {} is not marked for force loading", shown(&[a]))) };
    }
    let b = if done(r) { a } else { column(r)? };
    let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
    let count = (i64::from(hi.0) - i64::from(lo.0) + 1) * (i64::from(hi.1) - i64::from(lo.1) + 1);
    if count > 256 {
        return Err(format!("! Too many chunks in that area (at most 256, and it has {count})"));
    }
    let cells: Vec<(i32, i32)> = (lo.0..=hi.0).flat_map(|x| (lo.1..=hi.1).map(move |z| (x, z))).collect();
    let changed = match what {
        "add" => script.change(|k| cells.iter().filter(|c| k.forced.insert((dim, c.0, c.1))).count()),
        "remove" => script.change(|k| cells.iter().filter(|c| k.forced.remove(&(dim, c.0, c.1))).count()),
        other => return Err(format!("! {other}? Use add, remove or query")),
    };
    if changed == 0 {
        return Err(format!("! No chunks were {} for force loading", if what == "add" { "marked" } else { "removed" }));
    }
    if what == "add" {
        keep_forced(&src.shared);
    } else {
        for c in cells {
            src.shared.world.unanchor(c);
        }
    }
    Ok((changed as i32, format!("{} {changed} chunk(s) in {} for force loading", if what == "add" { "Marked" } else { "Unmarked" }, src.shared.dimension_name())))
}

/// Has the chunks `/forceload` keeps in memory (made or read away from the tick, where they are not).
pub fn keep_forced(shared: &std::sync::Arc<Shared>) {
    let missing: Vec<(i32, i32)> = shared.script.forced(shared.dim).into_iter().filter(|c| !shared.world.is_resident(c.0, c.1)).collect();
    if missing.is_empty() {
        return;
    }
    let shared = shared.clone();
    let _ = std::thread::Builder::new().name("forceload".to_owned()).spawn(move || {
        crate::stats::background_thread();
        for (cx, cz) in missing {
            shared.world.block_at(cx * 16, 64, cz * 16);
        }
    });
}

/// The entity types and such a source's `in` may name.
pub fn dimension(src: &Source, name: &str) -> Res<u8> {
    crate::land::number_of(name).ok_or_else(|| format!("! There is no dimension {name}")).map(|d| if src.shared.dimensions().iter().any(|s| s.dim == d) { d } else { src.shared.dim })
}

/// Where a block's middle is.
pub fn middle(c: Cell) -> V3 {
    (f64::from(c.0) + 0.5, f64::from(c.1) + 0.5, f64::from(c.2) + 0.5)
}

/// `/attribute <target> <attribute> <get|base|modifier> ...`.
pub fn attribute(src: &Source, b: &super::Being, r: &mut Reader<'_>) -> Res<(i32, String)> {
    let name = word(r, "The attribute")?;
    let Some(which) = crate::attributes::id_of(name) else { return Err(format!("! There is no attribute {name}")) };
    let known = &ATTRIBUTES[which];
    let name = known.name;
    let player = b.who == super::Who::Player;
    if !matches!(b.who, super::Who::Player | super::Who::Creature) {
        return Err(format!("! {} is not a valid entity for this command", b.name));
    }
    if player && matches!(name, "flying_speed" | "follow_range" | "spawn_reinforcements" | "tempt_range") {
        return Err(format!("! Entity {} has no attribute {name}", b.name));
    }
    let home = b.home(src);
    let script = &src.shared.script;
    let own = script.kept().attributes.get(&b.uuid).and_then(|a| a.get(&which)).cloned().unwrap_or_default();
    // (One changed only by what is laid on it shows that already.)
    let had = if own.base.is_none() && !own.laid.is_empty() { home.mobs.born(b.id, name) } else { home.mobs.usual(b.id, name) };
    let usual = if player { known.usual } else { had.ok_or_else(|| format!("! Entity {} has no attribute {name}", b.name))? };
    // What a player wears, holds and is under is laid on too.
    let now = if player { home.players.instance(b.uuid, which).unwrap_or_else(|| own.clone()) } else { own.clone() };
    let scaled = |r: &mut Reader<'_>, v: f64| -> Res<i32> { Ok((v * super::maybe(r, "The scale", 1.0f64)?) as i32) };
    let mut new = own.clone();
    // (What a creature has is kept with it as it comes to, so its base is written down here.)
    let fixed = if player { None } else { Some(usual) };
    new.base = new.base.or(fixed);
    let line = match word(r, "get, base or modifier")? {
        "get" => {
            let v = now.value(usual).clamp(known.least, known.most);
            return Ok((scaled(r, v)?, format!("Value of attribute {name} for entity {} is {v}", b.name)));
        }
        "base" => match word(r, "get, set or reset")? {
            "get" => {
                let v = now.base.unwrap_or(usual);
                return Ok((scaled(r, v)?, format!("Base value of attribute {name} for entity {} is {v}", b.name)));
            }
            "set" => {
                let v: f64 = number(r, "The value")?;
                if !v.is_finite() {
                    return Err("! That is not a number that fits".to_owned());
                }
                new.base = Some(v);
                format!("Base value for attribute {name} for entity {} set to {v}", b.name)
            }
            "reset" => {
                let born = if player { None } else { home.mobs.born(b.id, name) };
                new.base = born;
                format!("Base value for attribute {name} for entity {} reset to default {}", b.name, born.unwrap_or(usual))
            }
            other => return Err(format!("! {other}? Use get, set or reset")),
        },
        "modifier" => {
            let what = word(r, "add, remove or value")?;
            if what == "value" && word(r, "get")? != "get" {
                return Err("! Use modifier value get <id>".to_owned());
            }
            let id = super::full(word(r, "The modifier's id")?);
            let at = now.laid.iter().position(|l| l.0 == id);
            let missing = || format!("! Attribute {name} for entity {} has no modifier {id}", b.name);
            match what {
                "value" => {
                    let v = now.laid[at.ok_or_else(missing)?].1;
                    return Ok((scaled(r, v)?, format!("Value of modifier {id} on attribute {name} for entity {} is {v}", b.name)));
                }
                "add" => {
                    if at.is_some() {
                        return Err(format!("! Modifier {id} is already present on attribute {name} for entity {}", b.name));
                    }
                    let v: f64 = number(r, "The value")?;
                    let op = match word(r, "add_value, add_multiplied_base or add_multiplied_total")? {
                        "add_value" => 0,
                        "add_multiplied_base" => 1,
                        "add_multiplied_total" => 2,
                        other => return Err(format!("! {other}? Use add_value, add_multiplied_base or add_multiplied_total")),
                    };
                    new.laid.push((id.clone(), v, op));
                    format!("Added modifier {id} to attribute {name} for entity {}", b.name)
                }
                "remove" => {
                    at.ok_or_else(missing)?;
                    let at = own.laid.iter().position(|l| l.0 == id).ok_or_else(|| format!("! Modifier {id} on {} comes from what they hold, wear or are under", b.name))?;
                    new.laid.remove(at);
                    format!("Removed modifier {id} from attribute {name} for entity {}", b.name)
                }
                other => return Err(format!("! {other}? Use add, remove or value")),
            }
        }
        other => return Err(format!("! {other}? Use get, base or modifier")),
    };
    super::end(r)?;
    let value = new.value(usual).clamp(known.least, known.most);
    script.change(|k| k.attributes.entry(b.uuid).or_default().insert(which, new.clone()));
    if player {
        crate::attributes::refresh(&home, b.uuid);
    } else {
        home.mobs.set_attribute(b.id, name, value);
        if let Some(packet) = script.attribute_packet(b.uuid, b.id, &|n| home.mobs.usual(b.id, n)) {
            home.players.broadcast(packet.into());
        }
    }
    if new == Instance::default() {
        script.change(|k| k.attributes.get_mut(&b.uuid).map(|a| a.remove(&which)));
    }
    Ok((1, line))
}

#[cfg(test)]
mod kept_tests {
    use super::*;

    #[test]
    fn what_the_game_keeps_too_is_in_the_games_files() {
        let dir = std::env::temp_dir().join(format!("titan-script-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // As an older version kept them, all in one file.
        let old = snbt::parse("{schedule:[{at:900L,function:\"a:b\"}],forced:[[I;0,3,-4],[I;1,5,6]],stopwatches:{\"a:watch\":1500L}}").unwrap();
        write_file(&dir.join("commands.dat"), &old).unwrap();
        let script = Script::load(Some(dir.clone()), &|| 1);
        script.plan(1000, "#a:all", true);
        let rolled = script.sequences(|s| s.between("a:dice", 5, 1, 1000));
        script.save();
        let read = |path: &std::path::Path| crate::nbt::read_data(path).unwrap();
        assert_eq!(read(&dir.join(SCHEDULED)), snbt::parse("{events:[{trigger_time:900L,id:\"a:b\",callback:{type:\"minecraft:function\",id:\"a:b\"}},{trigger_time:1000L,id:\"#a:all\",callback:{type:\"minecraft:function_tag\",id:\"a:all\"}}]}").unwrap());
        assert_eq!(read(&dir.join(crate::layout::OVERWORLD).join(TICKETS)), snbt::parse("{tickets:[{chunk_pos:[I;3,-4],type:\"minecraft:forced\",level:31}]}").unwrap());
        assert_eq!(read(&dir.join(crate::layout::NETHER).join(TICKETS)).get("tickets").and_then(Tag::as_list).map(<[Tag]>::len), Some(1));
        assert!(!dir.join(crate::layout::END).join(TICKETS).exists(), "none there, and no file for it");
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            for file in [SCHEDULED, STOPWATCHES, SEQUENCES] {
                let _ = std::fs::copy(dir.join(file), std::path::Path::new(&to).join(std::path::Path::new(file).file_name().unwrap()));
            }
            let _ = std::fs::copy(dir.join(crate::layout::OVERWORLD).join(TICKETS), std::path::Path::new(&to).join("chunk_tickets.dat"));
        }
        // Read back, once each, from the game's files alone.
        let again = Script::load(Some(dir.clone()), &|| 1);
        assert_eq!((again.forced(0), again.forced(1)), (vec![(3, -4)], vec![(5, 6)]));
        assert_eq!(again.due(2000), ["a:b", "#a:all"]);
        assert!(again.kept().stopwatches["a:watch"].1 >= Duration::from_millis(1500));
        assert_eq!(again.sequences(|s| (s.names(), { s.reset("a:dice", 5, None); s.between("a:dice", 5, 1, 1000) })), (vec!["a:dice".to_owned()], rolled));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
