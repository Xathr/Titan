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

    /// The bars a player arriving sees.
    pub fn join_packets(&self, player: &str) -> Vec<BossEvent> {
        self.bars.lock().unwrap_or_else(|e| e.into_inner()).values().filter(|b| b.shown_to(player)).map(Bar::add_packet).collect()
    }
}
