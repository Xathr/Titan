//! Scoreboards and teams (`Scoreboard`): objectives that keep a score for
//! each player (or any name), shown in the sidebar, the player list or below
//! names; and teams, with their colour, prefix and suffix on names, whether
//! teammates may hurt each other, and whether name tags show. `/scoreboard`
//! and `/team` change them; they are kept as the game keeps them, in
//! `data/minecraft/scoreboard.dat` in the world
//! folder, the same in every dimension.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{NumberFormat, ResetScore, SetDisplayObjective, SetObjective, SetPlayerTeam, SetScore, TeamSettings};

use crate::nbt::Tag;
use crate::players::{Frame, Players, frame};

/// What an objective counts. `dummy` is only changed by commands; the rest the game keeps up.
/// (`trigger` ones players change themselves with `/trigger`, where they have leave to.)
/// Besides these: `teamkill.<colour>`, `killedByTeam.<colour>`, and every statistic, as
/// `minecraft.mined:minecraft.stone` or `minecraft.custom:minecraft.jump`.
pub const CRITERIA: [&str; 11] = ["dummy", "trigger", "deathCount", "playerKillCount", "totalKillCount", "health", "food", "air", "armor", "xp", "level"];

/// Those the game alone sets.
const READ_ONLY: [&str; 6] = ["health", "food", "air", "armor", "xp", "level"];

/// A criterion as the game writes it, if there is such a one.
pub fn criterion(name: &str) -> Option<String> {
    let team = |rest: &str| COLORS.contains(&rest);
    if CRITERIA.contains(&name) || name.strip_prefix("teamkill.").or_else(|| name.strip_prefix("killedByTeam.")).is_some_and(team) {
        return Some(name.to_owned());
    }
    crate::statistics::stat_named(name).and_then(|(kind, what)| crate::statistics::criterion(kind, what))
}

/// Where an objective can be shown, by the game's numbers: 0 to 2, then 3 to 18 a team colour's sidebar.
pub const SLOTS: [&str; 3] = ["list", "sidebar", "below_name"];

/// The sixteen colours, as teams name them.
/// Those colours, as red, green and blue.
pub const TEAM_RGB: [i32; 16] = [0x00_00_00, 0x00_00_AA, 0x00_AA_00, 0x00_AA_AA, 0xAA_00_00, 0xAA_00_AA, 0xFF_AA_00, 0xAA_AA_AA, 0x55_55_55, 0x55_55_FF, 0x55_FF_55, 0x55_FF_FF, 0xFF_55_55, 0xFF_55_FF, 0xFF_FF_55, 0xFF_FF_FF];

pub const COLORS: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];

#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    pub display: String,
    pub criteria: String,
    pub hearts: bool,
    /// How its numbers show, unless a line says otherwise.
    pub format: Option<Shown>,
    /// Whether its lines' names are worked out again each time they show (`displayautoupdate`).
    pub auto: bool,
}

/// How the number beside a line shows, when not as it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Blank,
    /// As these words in its place.
    Fixed(String),
    /// In a style, as it was typed (`{color:"red",bold:true}`).
    Styled(String),
}

impl Shown {
    /// What a command says: `blank`, `fixed <words>` or `styled <style>`.
    pub fn read(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let (kind, rest) = text.split_once(char::is_whitespace).map_or((text, ""), |(k, r)| (k, r.trim()));
        match kind {
            "blank" if rest.is_empty() => Ok(Self::Blank),
            "fixed" if !rest.is_empty() => Ok(Self::Fixed(crate::admin::text_of(rest))),
            "styled" => match crate::script::snbt::parse(rest) {
                Ok(Tag::Compound(_)) => Ok(Self::Styled(rest.to_owned())),
                _ => Err(format!("! Not a style: {rest} (such as {{color:\"red\",bold:true}})")),
            },
            _ => Err("! A number format is blank, fixed <words> or styled <style>".to_owned()),
        }
    }

    fn packed(&self) -> NumberFormat {
        match self {
            Self::Blank => NumberFormat::Blank,
            Self::Fixed(words) => NumberFormat::Fixed(words.clone()),
            Self::Styled(style) => NumberFormat::Styled(crate::nbt::write_network(&crate::script::snbt::parse(style).unwrap_or_else(|_| Tag::Compound(Default::default())))),
        }
    }

    /// One kept in Titan's older file: its kind and its words.
    fn of(kind: &str, words: &str) -> Option<Self> {
        Some(match kind {
            "blank" => Self::Blank,
            "fixed" => Self::Fixed(words.to_owned()),
            "styled" => Self::Styled(words.to_owned()),
            _ => return None,
        })
    }
}

/// What one line shows that is its own: words in place of the holder's name, and how its number shows.
#[derive(Clone, Debug, Default, PartialEq)]
struct Line {
    name: Option<String>,
    format: Option<Shown>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Team {
    pub display: String,
    pub prefix: String,
    pub suffix: String,
    pub color: Option<i32>,
    pub friendly_fire: bool,
    pub see_invisible: bool,
    /// 0 always, 1 never, 2 hidden from other teams, 3 hidden from its own.
    pub nametag: i32,
    /// 0 always, 1 never, 2 push other teams, 3 push its own.
    pub collision: i32,
    pub members: Vec<String>,
    /// Who is told when a member dies: 0 everyone, 1 nobody, 2 only its own team, 3 only the others.
    pub death: i32,
}

impl Team {
    fn new(name: &str) -> Self {
        Self { display: name.to_owned(), prefix: String::new(), suffix: String::new(), color: None, friendly_fire: true, see_invisible: true, nametag: 0, collision: 0, members: Vec::new(), death: 0 }
    }

    fn settings(&self) -> TeamSettings {
        TeamSettings { display: self.display.clone(), prefix: self.prefix.clone(), suffix: self.suffix.clone(), nametag: self.nametag, collision: self.collision, color: self.color, options: u8::from(self.friendly_fire) | (u8::from(self.see_invisible) << 1) }
    }

    /// Whether a player is told that a member of this team died (`deathMessageVisibility`).
    pub fn tells_of_death(&self, to: &str) -> bool {
        let own = self.members.iter().any(|m| m == to);
        match self.death {
            1 => false,
            2 => own,
            3 => !own,
            _ => true,
        }
    }

    /// A member's name as chat shows it: the prefix, the name in the team's colour, the suffix.
    pub fn styled(&self, name: &str) -> String {
        let colour = self.color.map(|c| format!("§{:x}", c)).unwrap_or_default();
        format!("{}{colour}{name}§r{}", self.prefix, self.suffix)
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
struct Board {
    /// Who may use `/trigger` once on which objective.
    leave: std::collections::BTreeSet<(String, String)>,
    objectives: BTreeMap<String, Objective>,
    /// Scores, by holder and then objective.
    scores: BTreeMap<String, BTreeMap<String, i32>>,
    /// The objective shown in each place (0 to 18).
    display: BTreeMap<i32, String>,
    teams: BTreeMap<String, Team>,
    /// What lines show that is their own, by holder and objective.
    lines: BTreeMap<(String, String), Line>,
}

/// Where the scoreboard is kept in the world folder, as the game keeps it.
const FILE: &str = "data/minecraft/scoreboard.dat";
const NAMETAGS: [&str; 4] = ["always", "never", "hideForOtherTeams", "hideForOwnTeam"];
const COLLISIONS: [&str; 4] = ["always", "never", "pushOtherTeams", "pushOwnTeam"];

/// How a number shows, as the game keeps it: `{type:"blank"}`, `{type:"fixed",value:…}`, or
/// `{type:"styled",…}` with the style's own fields beside the type.
fn format_tag(shown: &Shown) -> Tag {
    let named = |kind: &str| ("type".to_owned(), Tag::String(format!("minecraft:{kind}")));
    Tag::Compound(match shown {
        Shown::Blank => vec![named("blank")],
        Shown::Fixed(words) => vec![named("fixed"), ("value".to_owned(), crate::textdata::to_tag(words))],
        Shown::Styled(style) => {
            let mut all = vec![named("styled")];
            if let Ok(Tag::Compound(fields)) = crate::script::snbt::parse(style) {
                all.extend(fields.into_iter().filter(|(key, _)| key != "type"));
            }
            all
        }
    }.into_iter().collect())
}

fn format_of(tag: &Tag) -> Option<Shown> {
    match tag.get("type")?.as_str()?.trim_start_matches("minecraft:") {
        "blank" => Some(Shown::Blank),
        "fixed" => Some(Shown::Fixed(crate::textdata::from_tag(tag.get("value")?))),
        "styled" => {
            let Tag::Compound(fields) = tag else { return None };
            let style = Tag::Compound(fields.iter().filter(|(key, _)| key.as_str() != "type").map(|(k, v)| (k.clone(), v.clone())).collect());
            Some(Shown::Styled(crate::script::snbt::print(&style)))
        }
        _ => None,
    }
}

fn slot_name(slot: i32) -> Option<String> {
    match slot {
        0..=2 => Some(SLOTS[slot as usize].to_owned()),
        3..=18 => Some(format!("sidebar.team.{}", COLORS[slot as usize - 3])),
        _ => None,
    }
}

impl Board {
    /// The whole board as the game keeps it (`ScoreboardSaveData`).
    fn to_game(&self) -> Tag {
        use crate::textdata::to_tag;
        let text = |key: &str, value: &str| (key.to_owned(), Tag::String(value.to_owned()));
        let flag = |key: &str, on: bool| (key.to_owned(), Tag::Byte(i8::from(on)));
        let objectives = self.objectives.iter().map(|(name, o)| {
            let mut tag = vec![text("Name", name), text("CriteriaName", &o.criteria), ("DisplayName".to_owned(), to_tag(&o.display)), text("RenderType", if o.hearts { "hearts" } else { "integer" }), flag("display_auto_update", o.auto)];
            tag.extend(o.format.as_ref().map(|f| ("format".to_owned(), format_tag(f))));
            Tag::Compound(tag.into_iter().collect())
        });
        let scores = self.scores.iter().flat_map(|(owner, scores)| scores.iter().map(move |(objective, score)| (owner, objective, score))).map(|(owner, objective, score)| {
            // (A trigger is locked until its holder is given leave to use it.)
            let trigger = self.objectives.get(objective).is_some_and(|o| o.criteria == "trigger");
            let locked = trigger && !self.leave.contains(&(owner.clone(), objective.clone()));
            let mut tag = vec![text("Name", owner), text("Objective", objective), ("Score".to_owned(), Tag::Int(*score)), flag("Locked", locked)];
            if let Some(line) = self.lines.get(&(owner.clone(), objective.clone())) {
                tag.extend(line.name.as_ref().map(|n| ("display".to_owned(), to_tag(n))));
                tag.extend(line.format.as_ref().map(|f| ("format".to_owned(), format_tag(f))));
            }
            Tag::Compound(tag.into_iter().collect())
        });
        let slots = self.display.iter().filter_map(|(slot, objective)| Some((slot_name(*slot)?, Tag::String(objective.clone()))));
        let teams = self.teams.iter().map(|(name, t)| {
            let mut tag = vec![
                text("Name", name),
                ("DisplayName".to_owned(), to_tag(&t.display)),
                flag("AllowFriendlyFire", t.friendly_fire),
                flag("SeeFriendlyInvisibles", t.see_invisible),
                ("MemberNamePrefix".to_owned(), to_tag(&t.prefix)),
                ("MemberNameSuffix".to_owned(), to_tag(&t.suffix)),
                text("NameTagVisibility", NAMETAGS[t.nametag.clamp(0, 3) as usize]),
                text("DeathMessageVisibility", NAMETAGS[t.death.clamp(0, 3) as usize]),
                text("CollisionRule", COLLISIONS[t.collision.clamp(0, 3) as usize]),
                ("Players".to_owned(), Tag::List(t.members.iter().map(|m| Tag::String(m.clone())).collect())),
            ];
            tag.extend(t.color.and_then(|c| COLORS.get(c as usize)).map(|c| text("TeamColor", c)));
            Tag::Compound(tag.into_iter().collect())
        });
        crate::nbt::compound([
            ("Objectives", Tag::List(objectives.collect())),
            ("PlayerScores", Tag::List(scores.collect())),
            ("DisplaySlots", Tag::Compound(slots.collect())),
            ("Teams", Tag::List(teams.collect())),
        ])
    }

    /// A board the game (or Titan) kept.
    fn from_game(data: &Tag) -> Self {
        use crate::textdata::from_tag;
        let mut board = Self::default();
        let list = |key: &str| data.get(key).and_then(Tag::as_list).unwrap_or(&[]);
        let word = |tag: &Tag, key: &str| tag.get(key).and_then(Tag::as_str).map(str::to_owned);
        let on = |tag: &Tag, key: &str, otherwise: bool| tag.get(key).and_then(Tag::as_number).map_or(otherwise, |n| n != 0.0);
        for o in list("Objectives") {
            let Some(name) = word(o, "Name") else { continue };
            let criteria = word(o, "CriteriaName").unwrap_or_else(|| "dummy".to_owned());
            let display = o.get("DisplayName").map_or_else(|| name.clone(), from_tag);
            board.objectives.insert(name, Objective { display, criteria, hearts: word(o, "RenderType").as_deref() == Some("hearts"), format: o.get("format").and_then(format_of), auto: on(o, "display_auto_update", false) });
        }
        for s in list("PlayerScores") {
            let (Some(owner), Some(objective)) = (word(s, "Name"), word(s, "Objective")) else { continue };
            let score = s.get("Score").and_then(Tag::as_number).unwrap_or(0.0) as i32;
            board.scores.entry(owner.clone()).or_default().insert(objective.clone(), score);
            let trigger = board.objectives.get(&objective).is_some_and(|o| o.criteria == "trigger");
            if trigger && !on(s, "Locked", false) {
                board.leave.insert((owner.clone(), objective.clone()));
            }
            let line = Line { name: s.get("display").map(from_tag), format: s.get("format").and_then(format_of) };
            if line != Line::default() {
                board.lines.insert((owner, objective), line);
            }
        }
        if let Some(Tag::Compound(slots)) = data.get("DisplaySlots") {
            for (slot, objective) in slots.iter() {
                let number = (0..19).find(|n| slot_name(*n).as_deref() == Some(slot.as_str()));
                if let Some((number, objective)) = number.zip(objective.as_str()) {
                    board.display.insert(number, objective.to_owned());
                }
            }
        }
        for t in list("Teams") {
            let Some(name) = word(t, "Name") else { continue };
            let place = |key: &str, names: &[&str; 4]| word(t, key).and_then(|w| names.iter().position(|n| *n == w)).unwrap_or(0) as i32;
            let text = |key: &str| t.get(key).map(from_tag).unwrap_or_default();
            board.teams.insert(name.clone(), Team {
                display: t.get("DisplayName").map_or(name, from_tag),
                prefix: text("MemberNamePrefix"),
                suffix: text("MemberNameSuffix"),
                color: word(t, "TeamColor").and_then(|c| COLORS.iter().position(|n| *n == c)).map(|c| c as i32),
                friendly_fire: on(t, "AllowFriendlyFire", true),
                see_invisible: on(t, "SeeFriendlyInvisibles", true),
                nametag: place("NameTagVisibility", &NAMETAGS),
                collision: place("CollisionRule", &COLLISIONS),
                members: t.get("Players").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(|m| m.as_str().map(str::to_owned)).collect(),
                death: place("DeathMessageVisibility", &NAMETAGS),
            });
        }
        board
    }

    /// An objective as the game is told of it: made (0) or changed (2).
    fn objective_frame(&self, name: &str, method: u8) -> Option<SetObjective> {
        let o = self.objectives.get(name)?;
        Some(SetObjective { name: name.to_owned(), method, display: o.display.clone(), hearts: o.hearts, format: o.format.as_ref().map(Shown::packed) })
    }

    /// A score as the game is told of it, with what its line shows of its own.
    fn score_frame(&self, owner: &str, objective: &str) -> Option<SetScore> {
        let score = *self.scores.get(owner)?.get(objective)?;
        let line = self.lines.get(&(owner.to_owned(), objective.to_owned()));
        Some(SetScore { owner: owner.to_owned(), objective: objective.to_owned(), score, shown: line.and_then(|l| l.name.clone()), format: line.and_then(|l| l.format.as_ref()).map(Shown::packed) })
    }
}

#[derive(Default)]
pub struct Scoreboard {
    board: Mutex<Board>,
    file: Option<PathBuf>,
    /// Whether it changed since it was last written (a data pack may change scores every tick).
    dirty: std::sync::atomic::AtomicBool,
}

impl Scoreboard {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let old = dir.as_ref().map(|d| d.join("scoreboard.txt"));
        let file = dir.map(|d| d.join(FILE));
        // As the game keeps it; else Titan's older `scoreboard.txt`, read once and written the new way.
        if let Some(board) = file.as_ref().and_then(|f| crate::nbt::read_data(f)).map(|data| Board::from_game(&data)) {
            return Self { board: Mutex::new(board), file, dirty: Default::default() };
        }
        let moved = old.as_ref().is_some_and(|f| f.exists());
        let mut board = Board::default();
        for line in old.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines() {
            let p: Vec<&str> = line.split('\t').collect();
            match p.as_slice() {
                ["O", name, criteria, hearts, display] => {
                    board.objectives.insert((*name).to_owned(), Objective { display: (*display).to_owned(), criteria: (*criteria).to_owned(), hearts: *hearts == "1", format: None, auto: false });
                }
                // How an objective's numbers show, and whether its names are worked out afresh.
                ["F", name, kind, words] => {
                    if let Some(o) = board.objectives.get_mut(*name) {
                        o.format = Shown::of(kind, words);
                    }
                }
                ["A", name] => {
                    if let Some(o) = board.objectives.get_mut(*name) {
                        o.auto = true;
                    }
                }
                // What a line shows of its own: its words, and how its number shows.
                ["N", owner, objective, words] => {
                    board.lines.entry(((*owner).to_owned(), (*objective).to_owned())).or_default().name = Some((*words).to_owned());
                }
                ["G", owner, objective, kind, words] => {
                    board.lines.entry(((*owner).to_owned(), (*objective).to_owned())).or_default().format = Shown::of(kind, words);
                }
                ["S", owner, objective, score] => {
                    if let Ok(score) = score.parse() {
                        board.scores.entry((*owner).to_owned()).or_default().insert((*objective).to_owned(), score);
                    }
                }
                ["L", holder, objective] => {
                    board.leave.insert(((*holder).to_owned(), (*objective).to_owned()));
                }
                ["D", slot, objective] => {
                    if let Ok(slot) = slot.parse() {
                        board.display.insert(slot, (*objective).to_owned());
                    }
                }
                ["T", name, display, prefix, suffix, color, flags, nametag, collision, members] => {
                    let num = |v: &str| v.parse::<i32>().unwrap_or(0);
                    board.teams.insert((*name).to_owned(), Team {
                        display: (*display).to_owned(),
                        prefix: (*prefix).to_owned(),
                        suffix: (*suffix).to_owned(),
                        color: color.parse().ok(),
                        friendly_fire: flags.contains('f'),
                        see_invisible: flags.contains('s'),
                        nametag: num(nametag),
                        collision: num(collision),
                        members: members.split(',').filter(|m| !m.is_empty()).map(str::to_owned).collect(),
                        death: 0,
                    });
                }
                _ => {}
            }
        }
        let this = Self { board: Mutex::new(board), file, dirty: std::sync::atomic::AtomicBool::new(moved) };
        if moved {
            this.save();
            if this.file.as_ref().is_some_and(|f| f.exists()) {
                let _ = old.map(std::fs::remove_file);
            }
        }
        this
    }

    fn board(&self) -> std::sync::MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the file, if anything changed since the last time.
    pub fn save(&self) {
        let Some(file) = &self.file else { return };
        if !self.dirty.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let data = self.board().to_game();
        if crate::nbt::save_data(file, data).is_err() {
            self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Changes the board and saves it, sending what changed to every player.
    fn change<R>(&self, players: &Players, f: impl FnOnce(&mut Board, &mut Vec<Frame>) -> R) -> R {
        let mut b = self.board();
        let mut frames = Vec::new();
        let out = f(&mut b, &mut frames);
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(b);
        for f in frames {
            players.broadcast_everywhere(f);
        }
        out
    }

    /// Everything, for a player arriving.
    pub fn join_packets(&self, out: &mut Vec<u8>) {
        let b = self.board();
        for name in b.objectives.keys() {
            if let Some(packet) = b.objective_frame(name, 0) {
                let _ = titan_protocol::encode_typed(out, &packet);
            }
        }
        for (owner, scores) in &b.scores {
            for objective in scores.keys() {
                if let Some(packet) = b.score_frame(owner, objective) {
                    let _ = titan_protocol::encode_typed(out, &packet);
                }
            }
        }
        for (slot, objective) in &b.display {
            let _ = titan_protocol::encode_typed(out, &SetDisplayObjective { slot: *slot, objective: objective.clone() });
        }
        for (name, t) in &b.teams {
            let _ = titan_protocol::encode_typed(out, &SetPlayerTeam { name: name.clone(), method: 0, settings: Some(t.settings()), players: t.members.clone() });
        }
    }

    pub fn objectives(&self) -> Vec<(String, Objective)> {
        self.board().objectives.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    pub fn add_objective(&self, players: &Players, name: &str, criteria: &str, display: &str) -> Result<(), String> {
        self.change(players, |b, frames| {
            if b.objectives.contains_key(name) {
                return Err(format!("! An objective called {name} already exists"));
            }
            let hearts = criteria == "health";
            b.objectives.insert(name.to_owned(), Objective { display: display.to_owned(), criteria: criteria.to_owned(), hearts, format: None, auto: false });
            frames.extend(b.objective_frame(name, 0).map(|packet| frame(&packet)));
            Ok(())
        })
    }

    pub fn remove_objective(&self, players: &Players, name: &str) -> bool {
        self.change(players, |b, frames| {
            if b.objectives.remove(name).is_none() {
                return false;
            }
            for scores in b.scores.values_mut() {
                scores.remove(name);
            }
            b.display.retain(|_, o| o != name);
            b.lines.retain(|(_, objective), _| objective != name);
            frames.push(frame(&SetObjective { name: name.to_owned(), method: 1, display: String::new(), hearts: false, format: None }));
            true
        })
    }

    pub fn modify_objective(&self, players: &Players, name: &str, display: Option<&str>, hearts: Option<bool>) -> bool {
        self.change(players, |b, frames| {
            let Some(o) = b.objectives.get_mut(name) else { return false };
            if let Some(d) = display {
                o.display = d.to_owned();
            }
            if let Some(h) = hearts {
                o.hearts = h;
            }
            frames.extend(b.objective_frame(name, 2).map(|packet| frame(&packet)));
            true
        })
    }

    /// Sets how an objective's numbers show (as they are, with `None`), or whether its lines'
    /// names are worked out afresh. False if there is no such objective.
    pub fn style_objective(&self, players: &Players, name: &str, format: Option<Option<Shown>>, auto: Option<bool>) -> bool {
        self.change(players, |b, frames| {
            let Some(o) = b.objectives.get_mut(name) else { return false };
            if let Some(format) = format {
                o.format = format;
            }
            if let Some(auto) = auto {
                o.auto = auto;
            }
            frames.extend(b.objective_frame(name, 2).map(|packet| frame(&packet)));
            true
        })
    }

    /// Sets what a holder's line shows of its own in an objective: words in place of their
    /// name (`name`), or how its number shows (`format`); `Some(None)` clears either. A holder
    /// with no score there is given one of 0, as the game does.
    pub fn style_line(&self, players: &Players, owner: &str, objective: &str, name: Option<Option<String>>, format: Option<Option<Shown>>) -> Result<(), String> {
        self.change(players, |b, frames| {
            if !b.objectives.contains_key(objective) {
                return Err(format!("! There is no objective called {objective}"));
            }
            b.scores.entry(owner.to_owned()).or_default().entry(objective.to_owned()).or_insert(0);
            let key = (owner.to_owned(), objective.to_owned());
            let line = b.lines.entry(key.clone()).or_default();
            if let Some(name) = name {
                line.name = name;
            }
            if let Some(format) = format {
                line.format = format;
            }
            if *line == Line::default() {
                b.lines.remove(&key);
            }
            frames.extend(b.score_frame(owner, objective).map(|packet| frame(&packet)));
            Ok(())
        })
    }

    /// Shows an objective in a place (or nothing there, with `None`).
    pub fn set_display(&self, players: &Players, slot: i32, objective: Option<&str>) -> Result<(), String> {
        self.change(players, |b, frames| {
            match objective {
                Some(o) if !b.objectives.contains_key(o) => return Err(format!("! There is no objective called {o}")),
                Some(o) => {
                    b.display.insert(slot, o.to_owned());
                }
                None => {
                    b.display.remove(&slot);
                }
            }
            frames.push(frame(&SetDisplayObjective { slot, objective: objective.unwrap_or("").to_owned() }));
            Ok(())
        })
    }

    /// Whether any objective follows a statistic.
    pub fn follows(&self) -> bool {
        self.board().objectives.values().any(|o| o.criteria.starts_with("minecraft."))
    }

    /// Whether commands may change the scores of an objective.
    pub fn may_set(&self, name: &str) -> Result<(), String> {
        match self.board().objectives.get(name) {
            Some(o) if READ_ONLY.contains(&o.criteria.as_str()) => Err(format!("! Scoreboard objective '{name}' is read-only")),
            _ => Ok(()),
        }
    }

    /// One killed another (by the names scores are kept under): teams' objectives count it.
    pub fn team_kill(&self, players: &Players, killer: &str, victim: &str) {
        for (counted, other, what) in [(killer, victim, "teamkill"), (victim, killer, "killedByTeam")] {
            if let Some(colour) = self.team_of(other).and_then(|t| t.1.color).and_then(|c| COLORS.get(c as usize)) {
                self.count(players, counted, &format!("{what}.{colour}"), 1, false);
            }
        }
    }

    pub fn has_objective(&self, name: &str) -> bool {
        self.board().objectives.contains_key(name)
    }

    /// Everyone and everything that has a score.
    pub fn holders(&self) -> Vec<String> {
        self.board().scores.iter().filter(|(_, s)| !s.is_empty()).map(|(k, _)| k.clone()).collect()
    }

    /// Lets a holder use `/trigger` on an objective once. False if they could already.
    pub fn give_leave(&self, holder: &str, objective: &str) -> bool {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        self.board().leave.insert((holder.to_owned(), objective.to_owned()))
    }

    /// Uses that leave up. False if there was none.
    pub fn take_leave(&self, holder: &str, objective: &str) -> bool {
        self.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        self.board().leave.remove(&(holder.to_owned(), objective.to_owned()))
    }

    pub fn get(&self, owner: &str, objective: &str) -> Option<i32> {
        self.board().scores.get(owner).and_then(|s| s.get(objective)).copied()
    }

    /// The scores a holder has: objective and score.
    pub fn scores_of(&self, owner: &str) -> Vec<(String, i32)> {
        self.board().scores.get(owner).map(|s| s.iter().map(|(k, v)| (k.clone(), *v)).collect()).unwrap_or_default()
    }

    /// Sets a score (to what `f` makes of the old one, 0 if there was none). Err if there is no such objective.
    pub fn update(&self, players: &Players, owner: &str, objective: &str, f: impl FnOnce(i32) -> i32) -> Result<i32, String> {
        self.change(players, |b, frames| {
            if !b.objectives.contains_key(objective) {
                return Err(format!("! There is no objective called {objective}"));
            }
            let slot = b.scores.entry(owner.to_owned()).or_default().entry(objective.to_owned()).or_insert(0);
            *slot = f(*slot);
            let now = *slot;
            frames.extend(b.score_frame(owner, objective).map(|packet| frame(&packet)));
            Ok(now)
        })
    }

    pub fn reset(&self, players: &Players, owner: &str, objective: Option<&str>) {
        self.change(players, |b, frames| {
            match objective {
                Some(o) => {
                    if let Some(s) = b.scores.get_mut(owner) {
                        s.remove(o);
                    }
                    b.lines.remove(&(owner.to_owned(), o.to_owned()));
                }
                None => {
                    b.scores.remove(owner);
                    b.lines.retain(|(holder, _), _| holder != owner);
                }
            }
            frames.push(frame(&ResetScore { owner: owner.to_owned(), objective: objective.map(str::to_owned) }));
        });
    }

    /// Something the game counts happened to a player: every objective of that criterion changes.
    /// (`set` replaces the score, as for health; otherwise it is added to.)
    pub fn count(&self, players: &Players, owner: &str, criteria: &str, amount: i32, set: bool) {
        let names: Vec<String> = self.board().objectives.iter().filter(|(_, o)| o.criteria == criteria).map(|(n, _)| n.clone()).collect();
        for name in names {
            let _ = self.update(players, owner, &name, |old| if set { amount } else { old.saturating_add(amount) });
        }
    }

    pub fn teams(&self) -> Vec<(String, Team)> {
        self.board().teams.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    pub fn team_of(&self, member: &str) -> Option<(String, Team)> {
        self.board().teams.iter().find(|(_, t)| t.members.iter().any(|m| m.eq_ignore_ascii_case(member))).map(|(k, v)| (k.clone(), v.clone()))
    }

    pub fn add_team(&self, players: &Players, name: &str, display: Option<&str>) -> Result<(), String> {
        self.change(players, |b, frames| {
            if b.teams.contains_key(name) {
                return Err(format!("! A team called {name} already exists"));
            }
            let mut t = Team::new(name);
            if let Some(d) = display {
                t.display = d.to_owned();
            }
            frames.push(frame(&SetPlayerTeam { name: name.to_owned(), method: 0, settings: Some(t.settings()), players: Vec::new() }));
            b.teams.insert(name.to_owned(), t);
            Ok(())
        })
    }

    pub fn remove_team(&self, players: &Players, name: &str) -> bool {
        self.change(players, |b, frames| {
            if b.teams.remove(name).is_none() {
                return false;
            }
            frames.push(frame(&SetPlayerTeam { name: name.to_owned(), method: 1, settings: None, players: Vec::new() }));
            true
        })
    }

    /// Changes a team's settings.
    pub fn modify_team(&self, players: &Players, name: &str, f: impl FnOnce(&mut Team) -> Result<(), String>) -> Result<(), String> {
        self.change(players, |b, frames| {
            let t = b.teams.get_mut(name).ok_or_else(|| format!("! There is no team called {name}"))?;
            f(t)?;
            frames.push(frame(&SetPlayerTeam { name: name.to_owned(), method: 2, settings: Some(t.settings()), players: Vec::new() }));
            Ok(())
        })
    }

    /// Puts members in a team (out of any other they were in). Empty `team` takes them out of their teams.
    pub fn join(&self, players: &Players, team: Option<&str>, members: &[String]) -> Result<usize, String> {
        self.change(players, |b, frames| {
            if let Some(name) = team {
                if !b.teams.contains_key(name) {
                    return Err(format!("! There is no team called {name}"));
                }
            }
            for (tname, t) in b.teams.iter_mut() {
                let leaving: Vec<String> = t.members.iter().filter(|m| members.iter().any(|n| n.eq_ignore_ascii_case(m))).cloned().collect();
                if !leaving.is_empty() && Some(tname.as_str()) != team {
                    t.members.retain(|m| !leaving.contains(m));
                    frames.push(frame(&SetPlayerTeam { name: tname.clone(), method: 4, settings: None, players: leaving }));
                }
            }
            if let Some(name) = team {
                let t = b.teams.get_mut(name).expect("checked above");
                let joining: Vec<String> = members.iter().filter(|n| !t.members.iter().any(|m| m.eq_ignore_ascii_case(n))).cloned().collect();
                t.members.extend(joining.iter().cloned());
                if !joining.is_empty() {
                    frames.push(frame(&SetPlayerTeam { name: name.to_owned(), method: 3, settings: None, players: joining }));
                }
            }
            Ok(members.len())
        })
    }

    /// Whether one player may hurt another: not when they are teammates and their team has friendly fire off.
    pub fn may_hurt(&self, attacker: &str, victim: &str) -> bool {
        match (self.team_of(attacker), self.team_of(victim)) {
            (Some((a, team)), Some((v, _))) if a == v => team.friendly_fire,
            _ => true,
        }
    }
}

/// `/scoreboard objectives ...` (`players` is with the commands that take every selector).
pub fn command(command: &str, ctx: &crate::commands::Context<'_>) -> Result<String, String> {
    let shared = ctx.server.ok_or("! That needs a running server")?;
    let board = &shared.scoreboard;
    let players = ctx.players;
    let words: Vec<&str> = crate::script::words(command);
    let rest = |n: usize| command.split_whitespace().skip(n).collect::<Vec<_>>().join(" ");
    match (words.get(1).copied(), words.get(2).copied()) {
        (Some("objectives"), Some("list") | None) => {
            let list = board.objectives();
            Ok(if list.is_empty() { "There are no objectives".to_owned() } else { format!("There are {} objective(s): §f{}", list.len(), list.iter().map(|(n, o)| format!("{n}§7 ({})§f", o.criteria)).collect::<Vec<_>>().join(", ")) })
        }
        (Some("objectives"), Some("add")) => {
            let (Some(name), Some(criteria)) = (words.get(3), words.get(4)) else { return Err("! Usage: /scoreboard objectives add <name> <criteria> [display name]".to_owned()) };
            let Some(criteria) = criterion(criteria) else {
                return Err(format!("! There is no criterion {criteria}. Use one of {}, teamkill.<colour>, killedByTeam.<colour>, or a statistic such as minecraft.mined:minecraft.stone", CRITERIA.join(", ")));
            };
            let display = if words.len() > 5 { crate::admin::text_of(&rest(5)) } else { (*name).to_owned() };
            board.add_objective(players, name, &criteria, &display)?;
            Ok(format!("Created new objective {name}"))
        }
        (Some("objectives"), Some("remove")) => {
            let name = words.get(3).ok_or("! Usage: /scoreboard objectives remove <name>")?;
            if board.remove_objective(players, name) { Ok(format!("Removed objective {name}")) } else { Err(format!("! There is no objective called {name}")) }
        }
        (Some("objectives"), Some("setdisplay")) => {
            let slot = words.get(3).ok_or("! Usage: /scoreboard objectives setdisplay <list|sidebar|below_name|sidebar.team.<colour>> [objective]")?;
            let number = match SLOTS.iter().position(|s| s == slot) {
                Some(i) => i as i32,
                None => slot.strip_prefix("sidebar.team.").and_then(|c| COLORS.iter().position(|n| *n == c)).map(|i| 3 + i as i32).ok_or_else(|| format!("! No such place: {slot}"))?,
            };
            board.set_display(players, number, words.get(4).copied())?;
            Ok(match words.get(4) {
                Some(o) => format!("Set display slot {slot} to show objective {o}"),
                None => format!("Cleared objective in display slot {slot}"),
            })
        }
        (Some("objectives"), Some("modify")) => {
            let (Some(name), Some(what)) = (words.get(3), words.get(4)) else { return Err("! Usage: /scoreboard objectives modify <name> <displayname|rendertype|numberformat|displayautoupdate> <value>".to_owned()) };
            let (done, said) = match *what {
                "displayname" => (board.modify_objective(players, name, Some(&crate::admin::text_of(&rest(5))), None), format!("Changed the display name of {name}")),
                "rendertype" => (board.modify_objective(players, name, None, Some(words.get(5) == Some(&"hearts"))), format!("Changed the render type of objective {name}")),
                // How its numbers show: `blank`, `fixed <words>`, `styled <style>`, or nothing after it for as they are.
                "numberformat" if words.len() == 5 => (board.style_objective(players, name, Some(None), None), format!("Cleared the default number format of objective {name}")),
                "numberformat" => (board.style_objective(players, name, Some(Some(Shown::read(&rest(5))?)), None), format!("Changed the default number format of objective {name}")),
                "displayautoupdate" => match words.get(5).copied() {
                    Some(on @ ("true" | "false")) => (board.style_objective(players, name, None, Some(on == "true")), format!("{} display auto-update for objective {name}", if on == "true" { "Enabled" } else { "Disabled" })),
                    _ => return Err("! Usage: /scoreboard objectives modify <name> displayautoupdate <true|false>".to_owned()),
                },
                _ => return Err("! Change displayname, rendertype, numberformat or displayautoupdate".to_owned()),
            };
            if done { Ok(said) } else { Err(format!("! There is no objective called {name}")) }
        }
        _ => Err("! Usage: /scoreboard <objectives|players> ...".to_owned()),
    }
}

/// `/team ...`.
pub fn team_command(command: &str, ctx: &crate::commands::Context<'_>) -> Result<String, String> {
    let shared = ctx.server.ok_or("! That needs a running server")?;
    let board = &shared.scoreboard;
    let players = ctx.players;
    let words: Vec<&str> = crate::script::words(command);
    let rest = |n: usize| command.split_whitespace().skip(n).collect::<Vec<_>>().join(" ");
    let members = |from: usize| -> Result<Vec<String>, String> {
        if words.len() <= from {
            return Ok(crate::admin::targets("@s", ctx)?.into_iter().map(|t| t.1).collect());
        }
        let mut out = Vec::new();
        for w in &words[from..] {
            if w.starts_with('@') {
                match crate::script::Source::of(ctx) {
                    Some(src) => out.extend(crate::script::beings(&src, &mut crate::script::snbt::Reader::new(w))?.iter().map(crate::script::Being::holder)),
                    None => out.extend(crate::admin::targets(w, ctx)?.into_iter().map(|t| t.1)),
                }
            } else {
                out.push(players.uuid_of(w).map_or_else(|| (*w).to_owned(), |t| t.1));
            }
        }
        Ok(out)
    };
    match words.get(1).copied() {
        Some("list") | None => match words.get(2) {
            Some(name) => {
                let t = board.teams().into_iter().find(|(n, _)| n == name).ok_or_else(|| format!("! There is no team called {name}"))?.1;
                Ok(if t.members.is_empty() { format!("There are no members on team {name}") } else { format!("Team {name} has {} member(s): {}", t.members.len(), t.members.join(", ")) })
            }
            None => {
                let teams = board.teams();
                Ok(if teams.is_empty() { "There are no teams".to_owned() } else { format!("There are {} team(s): {}", teams.len(), teams.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")) })
            }
        },
        Some("add") => {
            let name = words.get(2).ok_or("! Usage: /team add <name> [display name]")?;
            let display = (words.len() > 3).then(|| crate::admin::text_of(&rest(3)));
            board.add_team(players, name, display.as_deref())?;
            Ok(format!("Created team {name}"))
        }
        Some("remove") => {
            let name = words.get(2).ok_or("! Usage: /team remove <name>")?;
            if board.remove_team(players, name) { Ok(format!("Removed team {name}")) } else { Err(format!("! There is no team called {name}")) }
        }
        Some("empty") => {
            let name = words.get(2).ok_or("! Usage: /team empty <name>")?;
            let t = board.teams().into_iter().find(|(n, _)| n == name).ok_or_else(|| format!("! There is no team called {name}"))?.1;
            board.join(players, None, &t.members)?;
            Ok(format!("Removed {} member(s) from team {name}", t.members.len()))
        }
        Some("join") => {
            let name = words.get(2).ok_or("! Usage: /team join <team> [members]")?;
            let who = members(3)?;
            board.join(players, Some(name), &who)?;
            Ok(format!("Added {} member(s) to team {name}", who.len()))
        }
        Some("leave") => {
            let who = members(2)?;
            board.join(players, None, &who)?;
            Ok(format!("Removed {} member(s) from any team", who.len()))
        }
        Some("modify") => {
            let (Some(name), Some(option)) = (words.get(2), words.get(3)) else { return Err("! Usage: /team modify <team> <option> <value>".to_owned()) };
            let value = rest(4);
            let flag = |v: &str| match v {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err("! Use true or false".to_owned()),
            };
            let pick = |list: &[&str], v: &str| list.iter().position(|x| *x == v).map(|i| i as i32).ok_or_else(|| format!("! Use one of: {}", list.join(", ")));
            board.modify_team(players, name, |t| {
                match *option {
                    "displayName" => t.display = crate::admin::text_of(&value),
                    "prefix" => t.prefix = crate::admin::text_of(&value),
                    "suffix" => t.suffix = crate::admin::text_of(&value),
                    "color" => t.color = if value == "reset" { None } else { Some(pick(&COLORS, &value)?) },
                    "friendlyFire" => t.friendly_fire = flag(&value)?,
                    "seeFriendlyInvisibles" => t.see_invisible = flag(&value)?,
                    "nametagVisibility" => t.nametag = pick(&["always", "never", "hideForOtherTeams", "hideForOwnTeam"], &value)?,
                    "collisionRule" => t.collision = pick(&["always", "never", "pushOtherTeams", "pushOwnTeam"], &value)?,
                    "deathMessageVisibility" => t.death = pick(&NAMETAGS, &value)?,
                    other => return Err(format!("! {other}? Options: displayName, color, prefix, suffix, friendlyFire, seeFriendlyInvisibles, nametagVisibility, deathMessageVisibility, collisionRule")),
                }
                Ok(())
            })?;
            Ok(format!("Changed {option} of team {name}"))
        }
        Some(other) => Err(format!("! {other}? Use list, add, remove, empty, join, leave or modify")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_names_show_as_they_are_told_to() {
        let dir = std::env::temp_dir().join(format!("titan-score-shown-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let players = Players::new(4);
        let board = Scoreboard::load(Some(dir.clone()));
        board.add_objective(&players, "kills", "dummy", "Kills").unwrap();
        board.update(&players, "Amy", "kills", |_| 3).unwrap();
        // What a command says is read: blank, fixed words, a style.
        assert_eq!(Shown::read("blank"), Ok(Shown::Blank));
        assert_eq!(Shown::read("fixed  first place"), Ok(Shown::Fixed("first place".to_owned())));
        assert!(matches!(Shown::read("styled {color:\"red\",bold:true}"), Ok(Shown::Styled(_))));
        assert!(Shown::read("styled red").is_err() && Shown::read("wavy").is_err() && Shown::read("fixed").is_err());
        // The objective's numbers in red, Amy's line with words of its own and no number, Bob's (who had no score) fixed.
        assert!(board.style_objective(&players, "kills", Some(Some(Shown::read("styled {color:\"red\"}").unwrap())), Some(true)));
        assert!(!board.style_objective(&players, "deaths", Some(None), None));
        board.style_line(&players, "Amy", "kills", Some(Some("Amy the Bold".to_owned())), Some(Some(Shown::Blank))).unwrap();
        board.style_line(&players, "Bob", "kills", None, Some(Some(Shown::Fixed("out".to_owned())))).unwrap();
        assert!(board.style_line(&players, "Bob", "deaths", None, Some(None)).is_err());
        assert_eq!(board.get("Bob", "kills"), Some(0));
        let told = |board: &Scoreboard| {
            let b = board.board();
            (b.objective_frame("kills", 0).unwrap(), b.score_frame("Amy", "kills").unwrap(), b.score_frame("Bob", "kills").unwrap())
        };
        let (objective, amy, bob) = told(&board);
        assert!(matches!(&objective.format, Some(NumberFormat::Styled(style)) if style.first() == Some(&10)), "a style, as NBT");
        assert_eq!((amy.shown.as_deref(), amy.format.clone(), amy.score), (Some("Amy the Bold"), Some(NumberFormat::Blank), 3));
        assert_eq!((bob.shown.clone(), bob.format.clone()), (None, Some(NumberFormat::Fixed("out".to_owned()))));
        // On the wire: the score, then that it has words of its own, and its format's kind.
        let mut wire = Vec::new();
        titan_protocol::Encode::encode(&bob, &mut wire);
        assert_eq!(&wire[..14], b"\x03Bob\x05kills\x00\x00\x01\x02", "no words of its own; a format, the fixed kind");
        // Kept in the world folder and read back.
        board.save();
        let again = Scoreboard::load(Some(dir.clone()));
        assert_eq!(told(&again), told(&board));
        assert!(again.objectives().iter().any(|(name, o)| name == "kills" && o.auto));
        // Cleared, a line is as it was; a score reset takes what its line showed with it.
        board.style_line(&players, "Amy", "kills", Some(None), Some(None)).unwrap();
        assert_eq!((told(&board).1.shown, told(&board).1.format), (None, None));
        board.reset(&players, "Bob", Some("kills"));
        board.update(&players, "Bob", "kills", |_| 1).unwrap();
        assert_eq!(told(&board).2.format, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_board_kept_the_older_way_is_written_as_the_game_keeps_it() {
        let dir = std::env::temp_dir().join(format!("titan-score-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("scoreboard.txt"), "O\tkills\ttotalKillCount\t0\t§cKills\nO\tgo\ttrigger\t0\tgo\nF\tkills\tstyled\t{color:\"gold\"}\nS\tAmy\tkills\t7\nS\tAmy\tgo\t0\nS\tBob\tgo\t2\nL\tAmy\tgo\nN\tAmy\tkills\t§aAmy the Bold\nG\tAmy\tkills\tfixed\tfirst\nD\t1\tkills\nD\t15\tkills\nT\tred\tRed Team\t[R] \t\t12\ts\t2\t3\tAmy,Bob\n").unwrap();
        let board = Scoreboard::load(Some(dir.clone()));
        assert!(dir.join(FILE).exists() && !dir.join("scoreboard.txt").exists());
        // As the game has it.
        let data = crate::nbt::read_data(&dir.join(FILE)).unwrap();
        let find = |list: &str, key: &str, name: &str| data.get(list).and_then(Tag::as_list).unwrap().iter().find(|t| t.get(key).and_then(Tag::as_str) == Some(name)).cloned().unwrap();
        let kills = find("Objectives", "Name", "kills");
        assert_eq!(kills.get("CriteriaName").and_then(Tag::as_str), Some("totalKillCount"));
        assert_eq!(kills.get("format").and_then(|f| f.get("type")).and_then(Tag::as_str), Some("minecraft:styled"));
        assert_eq!(kills.get("format").and_then(|f| f.get("color")).and_then(Tag::as_str), Some("gold"));
        let scores = data.get("PlayerScores").and_then(Tag::as_list).unwrap();
        let score = |who: &str, what: &str| scores.iter().find(|s| s.get("Name").and_then(Tag::as_str) == Some(who) && s.get("Objective").and_then(Tag::as_str) == Some(what)).cloned().unwrap();
        assert_eq!(score("Amy", "kills").get("Score").and_then(Tag::as_int), Some(7));
        assert_eq!(score("Amy", "kills").get("format").and_then(|f| f.get("type")).and_then(Tag::as_str), Some("minecraft:fixed"));
        // A trigger is locked for all but those given leave to use it.
        assert_eq!((score("Amy", "go").get("Locked").and_then(Tag::as_number), score("Bob", "go").get("Locked").and_then(Tag::as_number)), (Some(0.0), Some(1.0)));
        assert_eq!(data.get("DisplaySlots").and_then(|d| d.get("sidebar")).and_then(Tag::as_str), Some("kills"));
        assert_eq!(data.get("DisplaySlots").and_then(|d| d.get("sidebar.team.red")).and_then(Tag::as_str), Some("kills"));
        let red = find("Teams", "Name", "red");
        assert_eq!((red.get("TeamColor").and_then(Tag::as_str), red.get("NameTagVisibility").and_then(Tag::as_str), red.get("CollisionRule").and_then(Tag::as_str)), (Some("red"), Some("hideForOtherTeams"), Some("pushOwnTeam")));
        assert_eq!(red.get("AllowFriendlyFire").and_then(Tag::as_number), Some(0.0));
        // And read back the same.
        let again = Scoreboard::load(Some(dir.clone()));
        let (was, now) = (board.board().clone(), again.board().clone());
        assert_eq!((&now.scores, &now.leave, &now.display, &now.teams, &now.lines), (&was.scores, &was.leave, &was.display, &was.teams, &was.lines));
        assert_eq!(now.objectives["kills"].display, "§cKills");
        assert_eq!(now.objectives["kills"].format.as_ref().map(Shown::packed), was.objectives["kills"].format.as_ref().map(Shown::packed));
        assert!(again.take_leave("Amy", "go") && !again.take_leave("Bob", "go"));
        // (With `TITAN_KEEP_SAVED` set to a folder, the file is copied there for the game's own code to read back.)
        if let Some(to) = std::env::var_os("TITAN_KEEP_SAVED") {
            let _ = std::fs::copy(dir.join(FILE), std::path::Path::new(&to).join("scoreboard.dat"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scores_and_teams_are_kept_and_read_back() {
        let dir = std::env::temp_dir().join(format!("titan-score-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let players = Players::new(4);
        let board = Scoreboard::load(Some(dir.clone()));
        board.add_objective(&players, "kills", "totalKillCount", "§cKills").unwrap();
        assert!(board.add_objective(&players, "kills", "dummy", "x").is_err());
        board.count(&players, "Amy", "totalKillCount", 1, false);
        board.count(&players, "Amy", "totalKillCount", 1, false);
        board.update(&players, "Bob", "kills", |_| 7).unwrap();
        board.set_display(&players, 1, Some("kills")).unwrap();
        board.add_team(&players, "red", Some("Red Team")).unwrap();
        board.modify_team(&players, "red", |t| {
            t.color = Some(12);
            t.friendly_fire = false;
            t.prefix = "[R] ".to_owned();
            Ok(())
        }).unwrap();
        board.join(&players, Some("red"), &["Amy".to_owned(), "Bob".to_owned()]).unwrap();
        assert!(!board.may_hurt("Amy", "Bob"), "no friendly fire");
        assert!(board.may_hurt("Amy", "Cat"));
        assert_eq!(board.team_of("amy").unwrap().1.styled("Amy"), "[R] §cAmy§r");
        assert!(Scoreboard::load(Some(dir.clone())).objectives().is_empty(), "only written when saved");
        board.save();
        let again = Scoreboard::load(Some(dir.clone()));
        assert_eq!((again.get("Amy", "kills"), again.get("Bob", "kills")), (Some(2), Some(7)));
        assert_eq!(again.board().display.get(&1), Some(&"kills".to_owned()));
        assert_eq!(again.team_of("Bob").map(|t| (t.0, t.1.color, t.1.friendly_fire)), Some(("red".to_owned(), Some(12), false)));
        let mut out = Vec::new();
        again.join_packets(&mut out);
        assert!(!out.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
