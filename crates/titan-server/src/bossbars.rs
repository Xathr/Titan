//! Boss bars made with `/bossbar`: named bars across the top of the screen,
//! each shown to the players it is set for. Kept in `bossbars.txt` in the
//! world folder.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent};
use uuid::Uuid;

use crate::nbt::{Tag, compound};

/// Where the game keeps its boss bars in a world folder.
const GAME_FILE: &str = "data/minecraft/custom_boss_events.dat";

pub const COLORS: [&str; 7] = ["pink", "blue", "red", "green", "yellow", "purple", "white"];
pub const STYLES: [&str; 5] = ["progress", "notched_6", "notched_10", "notched_12", "notched_20"];

#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub uuid: Uuid,
    pub name: String,
    pub color: i32,
    pub style: i32,
    pub value: i32,
    pub max: i32,
    pub visible: bool,
    /// Who sees it, by name in lower case. (By id where the game's file says so, until they are seen.)
    pub players: Vec<String>,
}

impl Bar {
    pub fn progress(&self) -> f32 {
        if self.max <= 0 { 0.0 } else { (self.value as f32 / self.max as f32).clamp(0.0, 1.0) }
    }

    pub fn add_packet(&self) -> BossEvent {
        BossEvent { id: self.uuid, change: BossChange::Add { title: self.name.clone().into(), progress: self.progress(), color: self.color, notches: self.style, flags: 0 } }
    }

    pub fn shown_to(&self, player: &str) -> bool {
        self.visible && self.players.iter().any(|p| p.eq_ignore_ascii_case(player))
    }
}

#[derive(Default)]
pub struct BossBars {
    bars: Mutex<BTreeMap<String, Bar>>,
    /// Whose name (in lower case) is whose id: the game keeps who sees a bar by id.
    ids: Mutex<BTreeMap<String, Uuid>>,
    file: Mutex<Option<PathBuf>>,
}

impl BossBars {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("bossbars.txt"));
        let (mut bars, mut ids) = (BTreeMap::new(), BTreeMap::new());
        for line in file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines() {
            // id <TAB> uuid <TAB> color <TAB> style <TAB> value <TAB> max <TAB> visible <TAB> players <TAB> name
            let p: Vec<&str> = line.splitn(9, '\t').collect();
            if let [id, uuid, color, style, value, max, visible, players, name] = p[..] {
                let num = |v: &str| v.parse::<i32>().unwrap_or(0);
                // (Each name with its id after it, where that is known.)
                let players = players.split(',').filter(|s| !s.is_empty()).map(|p| {
                    let (name, id) = p.split_once('=').unwrap_or((p, ""));
                    if let Ok(id) = id.parse() {
                        ids.insert(name.to_owned(), id);
                    }
                    name.to_owned()
                });
                let bar = Bar { uuid: uuid.parse().unwrap_or_else(|_| Uuid::new_v4()), name: name.to_owned(), color: num(color), style: num(style), value: num(value), max: num(max), visible: visible == "1", players: players.collect() };
                bars.insert(id.to_owned(), bar);
            }
        }
        // A world from the game's own server has its bars in the game's file only: taken from there.
        if let Some(file) = file.as_ref().filter(|f| !f.exists()) {
            if let Some(Tag::Compound(kept)) = file.parent().and_then(|world| crate::nbt::read_data(&world.join(GAME_FILE))) {
                for (id, b) in kept.iter() {
                    let number = |key: &str, otherwise: i32| b.get(key).and_then(Tag::as_number).map_or(otherwise, |n| n as i32);
                    let place = |key: &str, list: &[&str], otherwise: i32| b.get(key).and_then(Tag::as_str).and_then(|w| list.iter().position(|n| *n == w)).map_or(otherwise, |i| i as i32);
                    let name = b.get("Name").map_or_else(|| id.clone(), crate::textdata::from_tag);
                    bars.insert(id.trim_start_matches("minecraft:").to_owned(), Bar { uuid: Uuid::new_v4(), name, color: place("Color", &COLORS, 6), style: place("Overlay", &STYLES, 0), value: number("Value", 0), max: number("Max", 100), visible: number("Visible", 0) != 0, players: b.get("Players").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(crate::script::uuid_of).map(|id| id.to_string()).collect() });
                }
            }
        }
        Self { bars: Mutex::new(bars), ids: Mutex::new(ids), file: Mutex::new(file) }
    }

    fn save(&self, bars: &BTreeMap<String, Bar>) {
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let ids = self.ids.lock().unwrap_or_else(|e| e.into_inner());
            let named = |p: &String| ids.get(p).map_or_else(|| p.clone(), |id| format!("{p}={id}"));
            let text: String = bars.iter().map(|(id, b)| format!("{id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", b.uuid, b.color, b.style, b.value, b.max, u8::from(b.visible), b.players.iter().map(named).collect::<Vec<_>>().join(","), b.name.replace(['\t', '\n'], " "))).collect();
            let _ = std::fs::write(file, text);
            // And as the game keeps them (`data/minecraft/custom_boss_events.dat`), for a world
            // taken to the game's own server: each bar by its name there, with how it looks and
            // how full it is, and who sees it.
            let events = bars.iter().map(|(id, b)| {
                let id = if id.contains(':') { id.clone() } else { format!("minecraft:{id}") };
                let word = |list: &[&str], i: i32| Tag::String(list.get(i.max(0) as usize).copied().unwrap_or(list[0]).to_owned());
                let players = b.players.iter().filter_map(|p| ids.get(p).copied().or_else(|| p.parse().ok())).map(crate::vaults::int_uuid).collect();
                (id, compound([("Name", crate::textdata::to_tag(&b.name)), ("Visible", Tag::Byte(i8::from(b.visible))), ("Value", Tag::Int(b.value)), ("Max", Tag::Int(b.max)), ("Color", word(&COLORS, b.color)), ("Overlay", word(&STYLES, b.style)), ("DarkenScreen", Tag::Byte(0)), ("PlayBossMusic", Tag::Byte(0)), ("CreateWorldFog", Tag::Byte(0)), ("Players", Tag::List(players))]))
            });
            if let Some(dat) = file.parent().map(|world| world.join(GAME_FILE)) {
                let _ = crate::nbt::save_data(&dat, Tag::Compound(events.collect()));
            }
        }
    }

    /// Changes the bars (adding, removing, editing) and saves them; returns what `change` returned.
    pub fn with<R>(&self, change: impl FnOnce(&mut BTreeMap<String, Bar>) -> R) -> R {
        let mut bars = self.bars.lock().unwrap_or_else(|e| e.into_inner());
        let out = change(&mut bars);
        self.save(&bars);
        out
    }

    pub fn get(&self, id: &str) -> Option<Bar> {
        self.bars.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    pub fn ids(&self) -> Vec<String> {
        self.bars.lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().collect()
    }

    /// Sets a bar (made if new) and tells players what changed: it comes to those now
    /// shown it, goes from those no longer, and changes for the rest.
    pub fn put(&self, players: &crate::players::Players, id: &str, change: impl FnOnce(&mut Bar)) {
        let mut bars = self.bars.lock().unwrap_or_else(|e| e.into_inner());
        let before = bars.get(id).cloned();
        let mut bar = before.clone().unwrap_or(Bar { uuid: Uuid::new_v4(), name: id.to_owned(), color: 6, style: 0, value: 0, max: 100, visible: true, players: Vec::new() });
        change(&mut bar);
        let saw: Vec<String> = before.iter().filter(|b| b.visible).flat_map(|b| b.players.clone()).collect();
        {
            let mut ids = self.ids.lock().unwrap_or_else(|e| e.into_inner());
            for name in &bar.players {
                if let Some((id, _)) = players.uuid_of(name) {
                    ids.insert(name.to_lowercase(), id);
                }
            }
        }
        let sees: Vec<String> = if bar.visible { bar.players.clone() } else { Vec::new() };
        let send = |name: &str, change: BossChange| {
            if let Some((entity, _)) = players.entity_of(name) {
                players.send_to(entity, crate::players::frame(&BossEvent { id: bar.uuid, change }));
            }
        };
        for name in saw.iter().filter(|n| !sees.contains(n)) {
            send(name, BossChange::Remove);
        }
        for name in &sees {
            if saw.contains(name) {
                send(name, BossChange::Title(bar.name.clone().into()));
                send(name, BossChange::Progress(bar.progress()));
                send(name, BossChange::Style { color: bar.color, notches: bar.style });
            } else {
                send(name, bar.add_packet().change);
            }
        }
        bars.insert(id.to_owned(), bar);
        self.save(&bars);
    }

    /// Takes a bar away from everyone.
    pub fn take_away(&self, players: &crate::players::Players, id: &str) {
        let mut bars = self.bars.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bar) = bars.remove(id) {
            for name in &bar.players {
                if let Some((entity, _)) = players.entity_of(name) {
                    players.send_to(entity, crate::players::frame(&BossEvent { id: bar.uuid, change: BossChange::Remove }));
                }
            }
            self.save(&bars);
        }
    }

    /// The bars a player arriving sees.
    pub fn join_packets(&self, player: &str, id: Uuid) -> Vec<BossEvent> {
        let mut bars = self.bars.lock().unwrap_or_else(|e| e.into_inner());
        // Those told by id have a name from now on.
        let written = id.to_string();
        for place in bars.values_mut().flat_map(|b| b.players.iter_mut()).filter(|p| **p == written) {
            *place = player.to_lowercase();
            self.ids.lock().unwrap_or_else(|e| e.into_inner()).insert(player.to_lowercase(), id);
        }
        bars.values().filter(|b| b.shown_to(player)).map(Bar::add_packet).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_also_kept_as_the_game_keeps_them() {
        let dir = std::env::temp_dir().join(format!("titan-bars-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bars = BossBars::load(Some(dir.clone()));
        bars.with(|all| {
            all.insert("raid".to_owned(), Bar { uuid: Uuid::new_v4(), name: "§cThe Raid".to_owned(), color: 2, style: 3, value: 40, max: 80, visible: true, players: vec!["amy".to_owned()] });
        });
        let data = crate::nbt::read_data(&dir.join(GAME_FILE)).unwrap();
        let raid = data.get("minecraft:raid").unwrap();
        let word = |key: &str| raid.get(key).and_then(Tag::as_str);
        assert_eq!((word("Color"), word("Overlay")), (Some("red"), Some("notched_12")));
        assert_eq!((raid.get("Value").and_then(Tag::as_int), raid.get("Max").and_then(Tag::as_int)), (Some(40), Some(80)));
        assert_eq!(raid.get("Players").and_then(Tag::as_list).map(<[Tag]>::len), Some(0), "nobody knows who amy is yet");
        bars.ids.lock().unwrap().insert("amy".to_owned(), Uuid::from_u128(9));
        bars.with(|_| {});
        assert_eq!(BossBars::load(Some(dir.clone())).ids.lock().unwrap().get("amy"), Some(&Uuid::from_u128(9)));
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(dir.join(GAME_FILE), std::path::Path::new(&to).join("custom_boss_events.dat"));
        }
        // Titan's own file is what it reads; a world with only the game's has its bars from that.
        assert_eq!(BossBars::load(Some(dir.clone())).get("raid").unwrap().players, ["amy"]);
        std::fs::remove_file(dir.join("bossbars.txt")).unwrap();
        let from_game = BossBars::load(Some(dir.clone())).get("raid").unwrap();
        assert_eq!((from_game.name.as_str(), from_game.color, from_game.style, from_game.value, from_game.max, from_game.visible), ("§cThe Raid", 2, 3, 40, 80, true));
        // Who sees it comes from the game's file too, by id until they join.
        let bars = BossBars::load(Some(dir.clone()));
        assert!(bars.join_packets("Bob", Uuid::from_u128(8)).is_empty());
        assert_eq!(bars.join_packets("Amy", Uuid::from_u128(9)).len(), 1);
        assert_eq!(bars.get("raid").unwrap().players, ["amy"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
