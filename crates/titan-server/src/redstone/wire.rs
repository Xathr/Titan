//! Redstone wire as the game's redstone experiment has it (`ExperimentalRedstoneWireEvaluator`):
//! a change is worked out for the whole run of wire at once, each wire changing once, and what is
//! beside the wire hears of it in an order that goes by the way the power came, not by where in
//! the world it is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};

use super::{ALL, DOWN, Dir, Pos, Role, UP, View, add, neg, observed, side_name, update};

/// The way an update is going: up, forward, and which side comes first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Heading {
    up: Dir,
    front: Dir,
    right: bool,
}

impl Heading {
    /// Any of the 48 there are, on its left side first.
    fn any() -> Self {
        static LAST: AtomicU32 = AtomicU32::new(0x9E37_79B9);
        let mut n = LAST.load(Ordering::Relaxed);
        n ^= n << 13;
        n ^= n >> 17;
        n ^= n << 5;
        LAST.store(n, Ordering::Relaxed);
        let up = ALL[(n >> 8) as usize % 6];
        let fronts: Vec<Dir> = ALL.into_iter().filter(|d| *d != up && *d != neg(up)).collect();
        Self { up, front: fronts[(n >> 16) as usize % 4], right: false }
    }

    fn with_front(self, front: Dir) -> Self {
        let up = if front == self.up { neg(self.front) } else if front == neg(self.up) { self.front } else { self.up };
        Self { up, front, ..self }
    }

    fn with_up(self, up: Dir) -> Self {
        let front = if up == self.front { neg(self.up) } else if up == neg(self.front) { self.up } else { self.front };
        Self { up, front, ..self }
    }

    /// Turned to `front`, unless that is up or down for it.
    fn turned(self, front: Dir) -> Self {
        if front == self.up || front == neg(self.up) { self } else { Self { front, ..self } }
    }

    fn side(self) -> Dir {
        let (f, u) = (self.front, self.up);
        let right = (f.1 * u.2 - f.2 * u.1, f.2 * u.0 - f.0 * u.2, f.0 * u.1 - f.1 * u.0);
        if self.right { right } else { neg(right) }
    }

    /// The sides of a block in the order they hear of a change: back, front, sides, down, up.
    fn order(self) -> [Dir; 6] {
        let side = self.side();
        [neg(self.front), self.front, side, neg(side), neg(self.up), self.up]
    }

    /// Its number in the game's list.
    pub fn number(self) -> i32 {
        let axis = |d: Dir| if d.0 != 0 { 0 } else if d.1 != 0 { 1 } else { 2 };
        let first = if axis(self.up) == 1 { axis(self.front) == 0 } else { axis(self.front) == 1 };
        let back = self.front.0 + self.front.1 + self.front.2 < 0;
        (super::face_index(self.up) * 4 + i32::from(first) * 2 + i32::from(back)) * 2 + i32::from(self.right)
    }

    /// The way the change of the block at `from` comes to the wire at `to`, by what that block
    /// is (`ExperimentalRedstoneUtils.initialOrientation`, as the parts call it).
    pub(super) fn of(v: &View<'_>, from: Pos, to: Pos) -> Self {
        let any = Self::any();
        let (front, up) = match v.role(from) {
            Role::Torch | Role::WallTorch => (None, Some(UP)),
            Role::Repeater | Role::Comparator | Role::Hook | Role::Lectern | Role::TrappedChest => (v.facing(from).map(neg), Some(UP)),
            Role::Observer | Role::Rod => (v.facing(from).map(neg), None),
            Role::Lever | Role::Button => {
                let front = v.attached(from);
                (front, if front.is_some_and(|f| f.1 == 0) { Some(UP) } else { v.facing(from) })
            }
            _ => (None, None),
        };
        let mut way = up.map_or(any, |up| any.with_up(up));
        way = front.map_or(way, |front| way.with_front(front));
        // The last step to the wire: from the block itself, or from the one next to it that is told too.
        let step = |a: Pos| ALL.into_iter().find(|d| add(a, *d) == to);
        let last = step(from).or_else(|| step(add(from, front?))).or_else(|| ALL.into_iter().find_map(|d| step(add(from, d))));
        last.map_or(way, |d| way.with_front(d))
    }
}

/// Wire being worked out: what each will have, in the order they were come to.
#[derive(Default)]
struct Run {
    order: Vec<Pos>,
    known: HashMap<Pos, (Heading, u8)>,
    off: Queue,
    on: Queue,
}

/// Wires waiting their turn, each once.
#[derive(Default)]
struct Queue {
    line: VecDeque<Pos>,
    there: HashSet<Pos>,
}

impl Queue {
    fn push(&mut self, p: Pos) {
        if self.there.insert(p) {
            self.line.push_back(p);
        }
    }

    fn pop(&mut self) -> Option<Pos> {
        let p = self.line.pop_front()?;
        self.there.remove(&p);
        Some(p)
    }
}

impl Run {
    fn power(&self, v: &View<'_>, p: Pos) -> u8 {
        self.known.get(&p).map_or_else(|| v.wire_power(p), |k| k.1)
    }

    fn set(&mut self, p: Pos, power: u8, way: Heading) {
        if let Some(known) = self.known.get_mut(&p) {
            known.1 = power;
        } else {
            self.known.insert(p, (way, power));
            self.order.push(p);
        }
    }

    /// What the wire at `p` gets from other blocks, and from the wire round it.
    fn wanted(&self, v: &View<'_>, p: Pos) -> (u8, u8) {
        let blocks = ALL.iter().map(|&d| v.power_from(p, d, false)).max().unwrap_or(0);
        let open = !v.conductor(add(p, UP));
        let mut wire = 0;
        for d in super::SIDES {
            let q = add(p, d);
            wire = wire.max(self.power(v, q));
            if !v.conductor(q) {
                wire = wire.max(self.power(v, add(q, DOWN)));
            } else if open {
                wire = wire.max(self.power(v, add(q, UP)));
            }
        }
        (blocks, wire.saturating_sub(1))
    }

    fn spread(&mut self, v: &View<'_>, p: Pos, power: u8, way: Heading, fading: bool) {
        // (Up is up for every wire here.)
        let level = [way.order()[0], way.order()[1], way.order()[2], way.order()[3]];
        for d in level {
            self.reach(v, add(p, d), power, way.with_front(d), fading);
        }
        for d in level.into_iter().filter(|d| !v.conductor(add(p, *d))) {
            self.reach(v, add(add(p, d), DOWN), power, way.with_front(d), fading);
        }
        if !v.conductor(add(p, UP)) {
            for d in level {
                self.reach(v, add(add(p, d), UP), power, way.with_front(d), fading);
            }
        }
    }

    fn reach(&mut self, v: &View<'_>, p: Pos, from: u8, way: Heading, fading: bool) {
        if v.role(p) != Role::Wire {
            return;
        }
        let power = self.power(v, p);
        if power + 1 < from && !self.on.there.contains(&p) {
            self.on.push(p);
            self.set(p, power, way);
        }
        if fading && power > from && !self.off.there.contains(&p) {
            self.off.push(p);
            self.set(p, power, way);
        }
    }

    fn work_out(&mut self, v: &View<'_>, start: Pos, way: Heading) {
        self.set(start, v.wire_power(start), way);
        self.off.push(start);
        while let Some(p) = self.off.pop() {
            let (way, old) = self.known[&p];
            let (blocks, wire) = self.wanted(v, p);
            let new = blocks.max(wire);
            let power = if new < old {
                if blocks > 0 {
                    self.on.push(p);
                }
                0
            } else {
                new
            };
            self.set(p, power, way);
            self.spread(v, p, power, way, old > new);
        }
        while let Some(p) = self.on.pop() {
            let (way, old) = self.known[&p];
            let (blocks, wire) = self.wanted(v, p);
            let new = old.max(blocks).max(wire);
            self.set(p, new, way);
            self.spread(v, p, new, way, false);
        }
    }
}

/// Looks at the wire at `p` again, a change having come to it that `way`. Returns how many
/// blocks were told of what came of it.
pub fn run(v: &View<'_>, p: Pos, way: Heading) -> usize {
    let mut run = Run::default();
    run.work_out(v, p, Heading { right: false, ..way.with_up(UP) });
    let mut changed = Vec::new();
    crate::redstone::settling(|| {
        for &p in &run.order {
            let (way, power) = run.known[&p];
            if v.wire_power(p) != power && v.set(p, &[("power", &power.to_string())]) {
                changed.push((p, way));
            }
        }
    });
    let mut told = 0;
    let mut tell = |p: Pos| {
        let role = v.role(p);
        if role.reacts() && role != Role::Wire {
            update(v, p);
            told += 1;
        }
    };
    for &(p, _) in &changed {
        observed(v, p);
    }
    for &(p, way) in &changed {
        crate::overlays::wire(v.shared, p, way);
        for d in way.order() {
            // It gives power down, and to the sides it runs to.
            if !(d == DOWN || d != UP && v.prop(p, side_name(d)).is_some_and(|s| s != "none")) {
                continue;
            }
            let q = add(p, d);
            tell(q);
            if v.conductor(q) {
                for e in way.turned(d).order().into_iter().filter(|e| *e != neg(d)) {
                    tell(add(q, e));
                }
            }
        }
    }
    told
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORTH: Dir = (0, 0, -1);
    const EAST: Dir = (1, 0, 0);

    #[test]
    fn the_new_wire_goes_the_way_the_power_came_and_to_the_left_first() {
        let shared = crate::script::tests::flat(None);
        let y = -60;
        let put = |p: Pos, spec: &str| shared.edit_block(p, shared.world.blocks().parse_state(spec).unwrap()).unwrap();
        // A line east from a lever, that splits north and south.
        put((0, y, 0), "lever[face=floor,facing=east,powered=true]");
        for p in [(1, y, 0), (2, y, 0), (3, y, 0), (3, y, -1), (3, y, 1)] {
            put(p, "redstone_wire[north=side,south=side,east=side,west=side,power=0]");
        }
        let v = View::new(&shared);
        let way = Heading::of(&v, (0, y, 0), (1, y, 0));
        assert_eq!(way.front, EAST);
        let mut run = Run::default();
        run.work_out(&v, (1, y, 0), way.with_up(UP));
        assert_eq!(run.order, [(1, y, 0), (2, y, 0), (3, y, 0), (3, y, -1), (3, y, 1)]);
        assert_eq!(run.order.iter().map(|p| run.known[p].1).collect::<Vec<_>>(), [15, 14, 13, 12, 12]);
        assert_eq!(run.known[&(3, y, -1)].0.front, NORTH);
    }

    /// All 48, checked against what the game's own `Orientation` says of them.
    #[test]
    fn headings_are_numbered_and_ordered_as_the_games() {
        let mut all = HashSet::new();
        let mut text = String::new();
        for up in ALL {
            for front in ALL.into_iter().filter(|f| *f != up && *f != neg(up)) {
                for right in [false, true] {
                    let h = Heading { up, front, right };
                    assert!(all.insert(h.number()));
                    let six = |ds: [Dir; 6]| ds.map(|d| super::super::face_index(d).to_string()).concat();
                    text.push_str(&format!("{} {} {} {}\n", h.number(), six(h.order()), ALL.map(|d| h.with_front(d).number().to_string()).join(","), ALL.map(|d| h.with_up(d).number().to_string()).join(",")));
                }
            }
        }
        assert_eq!(all.len(), 48);
        if let Ok(to) = std::env::var("TITAN_HEADINGS") {
            std::fs::write(to, &text).unwrap();
        }
        let h = Heading { up: UP, front: NORTH, right: false };
        assert_eq!(h.order(), [neg(NORTH), NORTH, neg(EAST), EAST, DOWN, UP]);
        assert_eq!(h.with_front(UP), Heading { up: neg(NORTH), front: UP, right: false });
    }
}
