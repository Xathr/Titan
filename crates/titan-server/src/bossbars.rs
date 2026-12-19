//! Boss bars made with `/bossbar`: named bars across the top of the screen,
//! each shown to the players it is set for. Kept in `bossbars.txt` in the
//! world folder.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{BossChange, BossEvent};
use uuid::Uuid;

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
    /// Who sees it, by name in lower case.
    pub players: Vec<String>,
}

impl Bar {
    pub fn progress(&self) -> f32 {
        if self.max <= 0 { 0.0 } else { (self.value as f32 / self.max as f32).clamp(0.0, 1.0) }
    }

    pub fn add_packet(&self) -> BossEvent {
        BossEvent { id: self.uuid, change: BossChange::Add { title: self.name.clone(), progress: self.progress(), color: self.color, notches: self.style, flags: 0 } }
    }

    pub fn shown_to(&self, player: &str) -> bool {
        self.visible && self.players.iter().any(|p| p.eq_ignore_ascii_case(player))
    }
}

#[derive(Default)]
pub struct BossBars {
    bars: Mutex<BTreeMap<String, Bar>>,
    file: Mutex<Option<PathBuf>>,
}

impl BossBars {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("bossbars.txt"));
        let mut bars = BTreeMap::new();
        for line in file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines() {
            // id <TAB> uuid <TAB> color <TAB> style <TAB> value <TAB> max <TAB> visible <TAB> players <TAB> name
            let p: Vec<&str> = line.splitn(9, '\t').collect();
            if let [id, uuid, color, style, value, max, visible, players, name] = p[..] {
                let num = |v: &str| v.parse::<i32>().unwrap_or(0);
                let bar = Bar { uuid: uuid.parse().unwrap_or_else(|_| Uuid::new_v4()), name: name.to_owned(), color: num(color), style: num(style), value: num(value), max: num(max), visible: visible == "1", players: players.split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect() };
                bars.insert(id.to_owned(), bar);
            }
        }
        Self { bars: Mutex::new(bars), file: Mutex::new(file) }
    }

    fn save(&self, bars: &BTreeMap<String, Bar>) {
        if let Some(file) = self.file.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let text: String = bars.iter().map(|(id, b)| format!("{id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", b.uuid, b.color, b.style, b.value, b.max, u8::from(b.visible), b.players.join(","), b.name.replace(['\t', '\n'], " "))).collect();
            let _ = std::fs::write(file, text);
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
                send(name, BossChange::Title(bar.name.clone()));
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
    pub fn join_packets(&self, player: &str) -> Vec<BossEvent> {
        self.bars.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|b| b.shown_to(player)).map(Bar::add_packet).collect()
    }
}
