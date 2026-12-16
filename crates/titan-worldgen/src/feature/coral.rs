//! Coral reefs: the trees and claws of coral in warm oceans. Each is a shape
//! made of coral blocks; the block itself (and the coral growing on it) is a
//! feature of its own that the shape places again and again.

use super::growth::shuffle;
use super::{Region, Wg};

type Pos = (i32, i32, i32);
/// Places one coral block with what grows on it; false if it could not go there.
type Block<'a> = &'a mut dyn FnMut(&mut Region, &mut Wg, Pos) -> bool;

/// The four sides in the game's order: north, east, south, west.
const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// A trunk with a few branches that climb away from it.
pub(super) fn place_tree(region: &mut Region, random: &mut Wg, origin: Pos, block: Block<'_>) -> bool {
    let mut pos = origin;
    let trunk_height = random.next_int_bounded(3) + 1;
    for _ in 0..trunk_height {
        if !block(region, random, pos) {
            return true;
        }
        pos.1 += 1;
    }
    let top = pos;
    let branches = (random.next_int_bounded(3) + 2) as usize;
    let mut sides = SIDES;
    shuffle(&mut sides, random);
    for &(dx, dz) in &sides[..branches] {
        let mut pos = (top.0 + dx, top.1, top.2 + dz);
        let height = random.next_int_bounded(5) + 2;
        let mut segment = 0;
        for j in 0..height {
            if !block(region, random, pos) {
                break;
            }
            pos.1 += 1;
            if j != 0 {
                segment += 1;
                if segment < 2 || random.next_float() >= 0.25 {
                    continue;
                }
            }
            pos.0 += dx;
            pos.2 += dz;
            segment = 0;
        }
    }
    true
}

/// A few arms that reach out to the sides and then curl one way.
pub(super) fn place_claw(region: &mut Region, random: &mut Wg, origin: Pos, block: Block<'_>) -> bool {
    if !block(region, random, origin) {
        return false;
    }
    let claw = random.next_int_bounded(4) as usize;
    let count = (random.next_int_bounded(2) + 2) as usize;
    let mut possible = [claw, (claw + 1) % 4, (claw + 3) % 4];
    shuffle(&mut possible, random);
    let (cx, cz) = SIDES[claw];
    'arms: for &branch in &possible[..count] {
        let (bx, bz) = SIDES[branch];
        let mut pos = origin;
        let sideways = random.next_int_bounded(2) + 1;
        pos.0 += bx;
        pos.2 += bz;
        let (segment, inward): (Pos, i32) = if branch == claw {
            ((cx, 0, cz), random.next_int_bounded(3) + 2)
        } else {
            pos.1 += 1;
            let segment = if random.next_int_bounded(2) == 0 { (bx, 0, bz) } else { (0, 1, 0) };
            (segment, random.next_int_bounded(3) + 3)
        };
        for _ in 0..sideways {
            if !block(region, random, pos) {
                break;
            }
            pos = (pos.0 + segment.0, pos.1 + segment.1, pos.2 + segment.2);
        }
        pos = (pos.0 - segment.0, pos.1 - segment.1 + 1, pos.2 - segment.2);
        for _ in 0..inward {
            pos.0 += cx;
            pos.2 += cz;
            if !block(region, random, pos) {
                continue 'arms;
            }
            if random.next_float() < 0.25 {
                pos.1 += 1;
            }
        }
    }
    true
}
