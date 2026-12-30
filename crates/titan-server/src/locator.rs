//! The locator bar: which players show on whose bar, and where.
//!
//! As in the game, a player in sight is shown at the block they stand in, one
//! further off by their chunk, and one more than 332 blocks away only by the
//! direction they are in. Crouching, being invisible or wearing a head or a
//! carved pumpkin hides a player, and spectators are seen by nobody but
//! spectators. The `locator_bar` rule turns it off.

use std::collections::HashMap;
use std::sync::Mutex;

use titan_protocol::packets::play::{TrackedWaypoint, WaypointOperation, WaypointPlace};
use uuid::Uuid;

use crate::players::{Seen, frame};
use crate::state::Shared;

/// Further than this only the direction is told.
const REALLY_FAR: f64 = 332.0;
/// The direction is told again when it changed by more than half a degree.
const TURN: f32 = std::f32::consts::PI / 360.0;
/// The most players whose bars are looked at in one tick.
const BARS_A_TICK: usize = 32;

/// How a player looks on the bars of others: the style, and the colour if one was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub style: String,
    pub color: Option<i32>,
}

impl Default for Icon {
    fn default() -> Self {
        Self { style: "minecraft:default".to_owned(), color: None }
    }
}

#[derive(Default)]
pub struct Locator {
    /// What each player was last told of each other: (who sees, who is seen).
    shown: Mutex<HashMap<(Uuid, Uuid), (WaypointPlace, Icon)>>,
}

/// Where a player shows on another's bar, if they do.
fn place(from: &Seen, to: &Seen, radius: i32) -> Option<WaypointPlace> {
    if from.dim != to.dim {
        return None;
    }
    let away = (to.pos.0 - from.pos.0, to.pos.1 - from.pos.1, to.pos.2 - from.pos.2);
    let far = (away.0 * away.0 + away.1 * away.1 + away.2 * away.2).sqrt();
    if !to.spectator && (from.spectator || from.hidden || far >= from.transmits.min(to.receives)) {
        return None;
    }
    if far > REALLY_FAR {
        // A quarter turn on from the way between them, as the game counts it.
        return Some(WaypointPlace::Azimuth(away.0.atan2(-away.2) as f32));
    }
    let block = (from.pos.0.floor() as i32, from.pos.1.floor() as i32, from.pos.2.floor() as i32);
    let chunk = (block.0 >> 4, block.2 >> 4);
    let center = ((to.pos.0.floor() as i32) >> 4, (to.pos.2.floor() as i32) >> 4);
    if (chunk.0 - center.0).abs().max((chunk.1 - center.1).abs()) > radius {
        return Some(WaypointPlace::Chunk(chunk.0, chunk.1));
    }
    Some(WaypointPlace::Block(block))
}

impl Locator {
    /// One tick: tells every player what changed on their bar.
    pub fn tick(&self, shared: &Shared, now: i64) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        let mut seen = if shared.rules.on(crate::gamerules::rule::LOCATOR_BAR) { shared.players.seen_by_all() } else { Vec::new() };
        // Creatures show too, where they were given a range to be seen from. (They see nothing.)
        let players = seen.len();
        if players > 0 {
            for (uuid, id, pos, transmits) in shared.mobs.beacons() {
                seen.push(Seen { uuid, id, name: uuid.to_string(), dim: shared.dim, pos, spectator: false, hidden: false, transmits, receives: 0.0 });
            }
        }
        if seen.len() < 2 && shown.is_empty() {
            return;
        }
        for s in seen.iter_mut().take(players) {
            s.transmits = shared.players.attribute(s.uuid, "waypoint_transmit_range");
            s.receives = shared.players.attribute(s.uuid, "waypoint_receive_range");
        }
        // Those who left are off every bar.
        let here: HashMap<Uuid, i32> = seen.iter().map(|s| (s.uuid, s.id)).collect();
        shown.retain(|(who, whom), _| {
            let stays = here.contains_key(who) && here.contains_key(whom);
            if !stays {
                if let Some(id) = here.get(who).copied().or_else(|| shared.players.entity_id_of(*who)) {
                    shared.players.send_to(id, frame(&TrackedWaypoint::gone(*whom)));
                }
            }
            stays
        });
        let icons: Vec<Icon> = seen.iter().map(|s| icon_of(shared, s)).collect();
        let radius = i32::from(shared.live.view_distance());
        let turns = players.div_ceil(BARS_A_TICK).max(1);
        let turn = now.rem_euclid(turns as i64) as usize;
        for to in seen.iter().take(players).skip(turn).step_by(turns) {
            for (from, icon) in seen.iter().zip(&icons) {
                if from.uuid == to.uuid {
                    continue;
                }
                let key = (to.uuid, from.uuid);
                let is = place(from, to, radius);
                let was = shown.get(&key);
                let operation = match (was, &is) {
                    (None, None) => continue,
                    (Some(_), None) => {
                        shown.remove(&key);
                        shared.players.send_to(to.id, frame(&TrackedWaypoint::gone(from.uuid)));
                        continue;
                    }
                    (Some((old, how)), Some(new)) if how == icon => match (old, new) {
                        (WaypointPlace::Azimuth(a), WaypointPlace::Azimuth(b)) if (a - b).abs() <= TURN => continue,
                        (a, b) if a == b => continue,
                        (a, b) if std::mem::discriminant(a) == std::mem::discriminant(b) => WaypointOperation::Update,
                        _ => WaypointOperation::Track,
                    },
                    _ => WaypointOperation::Track,
                };
                let Some(is) = is else { continue };
                shared.players.send_to(to.id, frame(&TrackedWaypoint { operation, who: from.uuid, style: icon.style.clone(), color: icon.color, place: is.clone() }));
                shown.insert(key, (is, icon.clone()));
            }
        }
    }
}

/// How a player shows: as `/waypoint` made them, else in their team's colour.
fn icon_of(shared: &Shared, s: &Seen) -> Icon {
    let mut icon = shared.script.icon_of(s.uuid).unwrap_or_default();
    if icon.color.is_none() {
        // (Black would not be seen: the game takes a dark grey for it.)
        icon.color = shared.scoreboard.team_of(&s.name).and_then(|(_, t)| t.color).and_then(|c| match c {
            0 => Some(0x30_30_30),
            c => crate::scoreboard::TEAM_RGB.get(c as usize).copied(),
        });
    }
    icon
}

/// `/waypoint <list|modify>`.
pub fn command(src: &crate::script::Source, r: &mut crate::script::Reader<'_>) -> Result<(i32, String), String> {
    use crate::script::word;
    let shared = &src.shared;
    match word(r, "list or modify")? {
        "list" => {
            let names: Vec<String> = shared.players.seen_by_all().into_iter().filter(|s| s.dim == shared.dim && !s.hidden && !s.spectator).map(|s| s.name).collect();
            let dimension = shared.dimension_name();
            if names.is_empty() {
                return Ok((0, format!("No waypoints in {dimension}")));
            }
            Ok((names.len() as i32, format!("{} waypoint(s) in {dimension}: {}", names.len(), names.join(", "))))
        }
        "modify" => {
            let mut who = crate::script::players(src, r)?;
            if who.len() != 1 {
                return Err("! Only one waypoint is allowed here, but that means several".to_owned());
            }
            let who = who.remove(0).uuid;
            let mut icon = shared.script.icon_of(who).unwrap_or_default();
            let said = match word(r, "color or style")? {
                "color" => match word(r, "The colour, hex or reset")? {
                    "reset" => {
                        icon.color = None;
                        "Reset waypoint color".to_owned()
                    }
                    "hex" => {
                        let hex = word(r, "The colour in hex")?;
                        let color = u32::from_str_radix(hex, 16).ok().filter(|_| matches!(hex.len(), 3 | 6)).ok_or_else(|| format!("! Not a hex colour: {hex} (such as FF8800)"))?;
                        // Three digits stand for six, each twice.
                        let color = if hex.len() == 3 { [8, 4, 0].iter().fold(0, |all, s| (all << 8) | (((color >> s) & 15) * 17)) } else { color };
                        icon.color = Some(color as i32);
                        format!("Waypoint color is now {color:06X}")
                    }
                    name => {
                        let i = crate::scoreboard::COLORS.iter().position(|c| *c == name).ok_or_else(|| format!("! No colour called {name}"))?;
                        icon.color = Some(crate::scoreboard::TEAM_RGB[i]);
                        format!("Waypoint color is now {name}")
                    }
                },
                "style" => {
                    icon.style = match word(r, "reset or set")? {
                        "reset" => Icon::default().style,
                        "set" => crate::script::full(word(r, "The style")?),
                        other => return Err(format!("! {other}? Use reset or set")),
                    };
                    "Waypoint style changed".to_owned()
                }
                other => return Err(format!("! {other}? Use color or style")),
            };
            shared.script.set_icon(who, icon);
            Ok((0, said))
        }
        other => Err(format!("! {other}? Use list or modify")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn someone(id: u128, pos: (f64, f64, f64)) -> Seen {
        Seen { uuid: Uuid::from_u128(id), id: id as i32, name: format!("P{id}"), dim: 0, pos, spectator: false, hidden: false, transmits: 6.0e7, receives: 6.0e7 }
    }

    #[test]
    fn near_by_block_further_by_chunk_and_far_by_direction() {
        let me = someone(1, (0.5, 64.0, 0.5));
        assert_eq!(place(&someone(2, (10.2, 70.9, -3.5)), &me, 8), Some(WaypointPlace::Block((10, 70, -4))));
        assert_eq!(place(&someone(2, (200.0, 64.0, 0.0)), &me, 8), Some(WaypointPlace::Chunk(12, 0)));
        // The angle is a yaw: south is 0, west a quarter turn, north half of one.
        let Some(WaypointPlace::Azimuth(west)) = place(&someone(2, (-1000.0, 64.0, 0.5)), &me, 8) else { panic!() };
        assert!((west - std::f32::consts::FRAC_PI_2).abs() < 0.01, "{west}");
        let Some(WaypointPlace::Azimuth(south)) = place(&someone(2, (0.5, 64.0, 1000.0)), &me, 8) else { panic!() };
        assert!(south.abs() < 0.01, "{south}");
    }

    #[test]
    fn who_hides_is_not_shown_but_to_spectators() {
        let me = someone(1, (0.5, 64.0, 0.5));
        let hidden = Seen { hidden: true, ..someone(2, (5.0, 64.0, 5.0)) };
        assert_eq!(place(&hidden, &me, 8), None);
        assert!(place(&hidden, &Seen { spectator: true, ..someone(1, (0.5, 64.0, 0.5)) }, 8).is_some());
        assert_eq!(place(&Seen { spectator: true, ..someone(2, (5.0, 64.0, 5.0)) }, &me, 8), None);
        assert_eq!(place(&Seen { dim: 1, ..someone(2, (5.0, 64.0, 5.0)) }, &me, 8), None);
        assert_eq!(place(&Seen { transmits: 4.0, ..someone(2, (5.0, 64.0, 5.0)) }, &me, 8), None);
    }
}
