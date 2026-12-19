//! Scoreboards and teams (`Scoreboard`): objectives that keep a score for
//! each player (or any name), shown in the sidebar, the player list or below
//! names; and teams, with their colour, prefix and suffix on names, whether
//! teammates may hurt each other, and whether name tags show. `/scoreboard`
//! and `/team` change them; they are kept in `scoreboard.txt` in the world
//! folder, the same in every dimension.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use titan_protocol::packets::play::{ResetScore, SetDisplayObjective, SetObjective, SetPlayerTeam, SetScore, TeamSettings};

use crate::players::{Frame, Players, frame};

/// What an objective counts. `dummy` is only changed by commands; the rest the game keeps up.
pub const CRITERIA: [&str; 5] = ["dummy", "deathCount", "playerKillCount", "totalKillCount", "health"];

/// Where an objective can be shown, by the game's numbers: 0 to 2, then 3 to 18 a team colour's sidebar.
pub const SLOTS: [&str; 3] = ["list", "sidebar", "below_name"];

/// The sixteen colours, as teams name them.
pub const COLORS: [&str; 16] = ["black", "dark_blue", "dark_green", "dark_aqua", "dark_red", "dark_purple", "gold", "gray", "dark_gray", "blue", "green", "aqua", "red", "light_purple", "yellow", "white"];

#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    pub display: String,
    pub criteria: String,
    pub hearts: bool,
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
}

impl Team {
    fn new(name: &str) -> Self {
        Self { display: name.to_owned(), prefix: String::new(), suffix: String::new(), color: None, friendly_fire: true, see_invisible: true, nametag: 0, collision: 0, members: Vec::new() }
    }

    fn settings(&self) -> TeamSettings {
        TeamSettings { display: self.display.clone(), prefix: self.prefix.clone(), suffix: self.suffix.clone(), nametag: self.nametag, collision: self.collision, color: self.color, options: u8::from(self.friendly_fire) | (u8::from(self.see_invisible) << 1) }
    }

    /// A member's name as chat shows it: the prefix, the name in the team's colour, the suffix.
    pub fn styled(&self, name: &str) -> String {
        let colour = self.color.map(|c| format!("§{:x}", c)).unwrap_or_default();
        format!("{}{colour}{name}§r{}", self.prefix, self.suffix)
    }
}

#[derive(Default)]
struct Board {
    objectives: BTreeMap<String, Objective>,
    /// Scores, by holder and then objective.
    scores: BTreeMap<String, BTreeMap<String, i32>>,
    /// The objective shown in each place (0 to 18).
    display: BTreeMap<i32, String>,
    teams: BTreeMap<String, Team>,
}

#[derive(Default)]
pub struct Scoreboard {
    board: Mutex<Board>,
    file: Option<PathBuf>,
}

impl Scoreboard {
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("scoreboard.txt"));
        let mut board = Board::default();
        for line in file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines() {
            let p: Vec<&str> = line.split('\t').collect();
            match p.as_slice() {
                ["O", name, criteria, hearts, display] => {
                    board.objectives.insert((*name).to_owned(), Objective { display: (*display).to_owned(), criteria: (*criteria).to_owned(), hearts: *hearts == "1" });
                }
                ["S", owner, objective, score] => {
                    if let Ok(score) = score.parse() {
                        board.scores.entry((*owner).to_owned()).or_default().insert((*objective).to_owned(), score);
                    }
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
                    });
                }
                _ => {}
            }
        }
        Self { board: Mutex::new(board), file }
    }

    fn board(&self) -> std::sync::MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, b: &Board) {
        let Some(file) = &self.file else { return };
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        let mut out = String::new();
        for (name, o) in &b.objectives {
            out.push_str(&format!("O\t{name}\t{}\t{}\t{}\n", o.criteria, u8::from(o.hearts), clean(&o.display)));
        }
        for (owner, scores) in &b.scores {
            for (objective, score) in scores {
                out.push_str(&format!("S\t{}\t{objective}\t{score}\n", clean(owner)));
            }
        }
        for (slot, objective) in &b.display {
            out.push_str(&format!("D\t{slot}\t{objective}\n"));
        }
        for (name, t) in &b.teams {
            let flags = format!("{}{}", if t.friendly_fire { "f" } else { "" }, if t.see_invisible { "s" } else { "" });
            let color = t.color.map_or_else(|| "-".to_owned(), |c| c.to_string());
            out.push_str(&format!("T\t{name}\t{}\t{}\t{}\t{color}\t{flags}\t{}\t{}\t{}\n", clean(&t.display), clean(&t.prefix), clean(&t.suffix), t.nametag, t.collision, t.members.join(",")));
        }
        let _ = std::fs::write(file, out);
    }

    /// Changes the board and saves it, sending what changed to every player.
    fn change<R>(&self, players: &Players, f: impl FnOnce(&mut Board, &mut Vec<Frame>) -> R) -> R {
        let mut b = self.board();
        let mut frames = Vec::new();
        let out = f(&mut b, &mut frames);
        self.save(&b);
        drop(b);
        for f in frames {
            players.broadcast_everywhere(f);
        }
        out
    }

    /// Everything, for a player arriving.
    pub fn join_packets(&self, out: &mut Vec<u8>) {
        let b = self.board();
        for (name, o) in &b.objectives {
            let _ = titan_protocol::encode_typed(out, &SetObjective { name: name.clone(), method: 0, display: o.display.clone(), hearts: o.hearts });
        }
        for (owner, scores) in &b.scores {
            for (objective, score) in scores {
                let _ = titan_protocol::encode_typed(out, &SetScore { owner: owner.clone(), objective: objective.clone(), score: *score });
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
            b.objectives.insert(name.to_owned(), Objective { display: display.to_owned(), criteria: criteria.to_owned(), hearts });
            frames.push(frame(&SetObjective { name: name.to_owned(), method: 0, display: display.to_owned(), hearts }));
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
            frames.push(frame(&SetObjective { name: name.to_owned(), method: 1, display: String::new(), hearts: false }));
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
            frames.push(frame(&SetObjective { name: name.to_owned(), method: 2, display: o.display.clone(), hearts: o.hearts }));
            true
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
            frames.push(frame(&SetScore { owner: owner.to_owned(), objective: objective.to_owned(), score: *slot }));
            Ok(*slot)
        })
    }

    pub fn reset(&self, players: &Players, owner: &str, objective: Option<&str>) {
        self.change(players, |b, frames| {
            match objective {
                Some(o) => {
                    if let Some(s) = b.scores.get_mut(owner) {
                        s.remove(o);
                    }
                }
                None => {
                    b.scores.remove(owner);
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

/// `/scoreboard objectives ...` and `/scoreboard players ...`.
pub fn command(command: &str, ctx: &crate::commands::Context<'_>) -> Result<String, String> {
    let shared = ctx.server.ok_or("! That needs a running server")?;
    let board = &shared.scoreboard;
    let players = ctx.players;
    let words: Vec<&str> = command.split_whitespace().collect();
    let rest = |n: usize| command.split_whitespace().skip(n).collect::<Vec<_>>().join(" ");
    let int = |i: usize| -> Result<i32, String> { words.get(i).ok_or("! A number is missing")?.parse::<i32>().map_err(|_| format!("! Not a whole number: {}", words[i])) };
    // Holders: player names, selectors, or `*` for every holder there is.
    let holders = |w: &str| -> Result<Vec<String>, String> {
        if w == "*" {
            return Ok(board.board().scores.keys().cloned().collect());
        }
        if w.starts_with('@') {
            return Ok(crate::admin::targets(w, ctx)?.into_iter().map(|t| t.1).collect());
        }
        Ok(vec![players.uuid_of(w).map_or_else(|| w.to_owned(), |t| t.1)])
    };
    match (words.get(1).copied(), words.get(2).copied()) {
        (Some("objectives"), Some("list") | None) => {
            let list = board.objectives();
            Ok(if list.is_empty() { "There are no objectives".to_owned() } else { format!("There are {} objective(s): §f{}", list.len(), list.iter().map(|(n, o)| format!("{n}§7 ({})§f", o.criteria)).collect::<Vec<_>>().join(", ")) })
        }
        (Some("objectives"), Some("add")) => {
            let (Some(name), Some(criteria)) = (words.get(3), words.get(4)) else { return Err("! Usage: /scoreboard objectives add <name> <criteria> [display name]".to_owned()) };
            if !CRITERIA.contains(criteria) {
                return Err(format!("! Criteria Titan keeps: {}", CRITERIA.join(", ")));
            }
            let display = if words.len() > 5 { crate::admin::text_of(&rest(5)) } else { (*name).to_owned() };
            board.add_objective(players, name, criteria, &display)?;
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
            let (Some(name), Some(what)) = (words.get(3), words.get(4)) else { return Err("! Usage: /scoreboard objectives modify <name> <displayname|rendertype> <value>".to_owned()) };
            let done = match *what {
                "displayname" => board.modify_objective(players, name, Some(&crate::admin::text_of(&rest(5))), None),
                "rendertype" => board.modify_objective(players, name, None, Some(words.get(5) == Some(&"hearts"))),
                _ => return Err("! Change displayname or rendertype".to_owned()),
            };
            if done { Ok(format!("Changed objective {name}")) } else { Err(format!("! There is no objective called {name}")) }
        }
        (Some("players"), Some("list")) => match words.get(3) {
            Some(who) => {
                let mut lines = Vec::new();
                for h in holders(who)? {
                    let scores = board.scores_of(&h);
                    lines.push(if scores.is_empty() { format!("{h} has no scores") } else { format!("{h} has {} score(s): {}", scores.len(), scores.iter().map(|(o, s)| format!("{o} = {s}")).collect::<Vec<_>>().join(", ")) });
                }
                Ok(lines.join("\n"))
            }
            None => {
                let all: Vec<String> = board.board().scores.keys().cloned().collect();
                Ok(if all.is_empty() { "There are no tracked entities".to_owned() } else { format!("There are {} tracked entities: {}", all.len(), all.join(", ")) })
            }
        },
        (Some("players"), Some("get")) => {
            let (Some(who), Some(objective)) = (words.get(3), words.get(4)) else { return Err("! Usage: /scoreboard players get <holder> <objective>".to_owned()) };
            let name = holders(who)?.into_iter().next().ok_or("! Nobody was found")?;
            board.get(&name, objective).map(|s| format!("{name} has {s} [{objective}]")).ok_or_else(|| format!("! {name} has no score for {objective}"))
        }
        (Some("players"), Some(how @ ("set" | "add" | "remove"))) => {
            let (Some(who), Some(objective)) = (words.get(3), words.get(4)) else { return Err(format!("! Usage: /scoreboard players {how} <holders> <objective> <number>")) };
            let n = int(5)?;
            let names = holders(who)?;
            for name in &names {
                board.update(players, name, objective, |old| match how {
                    "set" => n,
                    "add" => old.saturating_add(n),
                    _ => old.saturating_sub(n),
                })?;
            }
            Ok(if names.len() == 1 { format!("Set [{objective}] for {} to {}", names[0], board.get(&names[0], objective).unwrap_or(0)) } else { format!("Changed [{objective}] for {} holders", names.len()) })
        }
        (Some("players"), Some("reset")) => {
            let who = words.get(3).ok_or("! Usage: /scoreboard players reset <holders> [objective]")?;
            let names = holders(who)?;
            for name in &names {
                board.reset(players, name, words.get(4).copied());
            }
            Ok(format!("Reset scores for {} holder(s)", names.len()))
        }
        _ => Err("! Usage: /scoreboard <objectives|players> ...".to_owned()),
    }
}

/// `/team ...`.
pub fn team_command(command: &str, ctx: &crate::commands::Context<'_>) -> Result<String, String> {
    let shared = ctx.server.ok_or("! That needs a running server")?;
    let board = &shared.scoreboard;
    let players = ctx.players;
    let words: Vec<&str> = command.split_whitespace().collect();
    let rest = |n: usize| command.split_whitespace().skip(n).collect::<Vec<_>>().join(" ");
    let members = |from: usize| -> Result<Vec<String>, String> {
        if words.len() <= from {
            return Ok(crate::admin::targets("@s", ctx)?.into_iter().map(|t| t.1).collect());
        }
        let mut out = Vec::new();
        for w in &words[from..] {
            if w.starts_with('@') {
                out.extend(crate::admin::targets(w, ctx)?.into_iter().map(|t| t.1));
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
                    other => return Err(format!("! {other}? Options: displayName, color, prefix, suffix, friendlyFire, seeFriendlyInvisibles, nametagVisibility, collisionRule")),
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
