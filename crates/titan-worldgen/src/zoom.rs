//! Smoothing biomes between 4-block cells.
//!
//! The biome map is known per 4 by 4 by 4 cell. To find the biome of one block
//! the game looks at the eight cells around it and picks one at random, with
//! the odds shaped by distance, so that biome borders come out ragged instead
//! of square. "Random" here is a fixed function of the world seed.

use sha2::{Digest, Sha256};

/// The seed the biome zoom uses: a hash of the world seed.
pub fn zoom_seed(world_seed: i64) -> i64 {
    let digest = Sha256::digest(world_seed.to_le_bytes());
    i64::from_le_bytes(digest[0..8].try_into().expect("8 bytes"))
}

fn lcg_next(value: i64, add: i64) -> i64 {
    let value = value.wrapping_mul(value.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407));
    value.wrapping_add(add)
}

fn fiddle(value: i64) -> f64 {
    let uniform = f64::from(((value >> 24).rem_euclid(1024)) as i32) / 1024.0;
    (uniform - 0.5) * 0.9
}

fn fiddled_distance(seed: i64, x: i32, y: i32, z: i32, dx: f64, dy: f64, dz: f64) -> f64 {
    let (x, y, z) = (i64::from(x), i64::from(y), i64::from(z));
    let mut v = seed;
    for c in [x, y, z, x, y, z] {
        v = lcg_next(v, c);
    }
    let fx = fiddle(v);
    v = lcg_next(v, seed);
    let fy = fiddle(v);
    v = lcg_next(v, seed);
    let fz = fiddle(v);
    let square = |a: f64| a * a;
    // 26.4 adds the three terms in this order (26.3 added z first); it matters in rare ties.
    square(dx + fx) + square(dy + fy) + square(dz + fz)
}

/// The 4-block cell whose biome a block takes.
pub fn cell_for_block(zoom_seed: i64, x: i32, y: i32, z: i32) -> (i32, i32, i32) {
    let (ax, ay, az) = (x - 2, y - 2, z - 2);
    let (px, py, pz) = (ax >> 2, ay >> 2, az >> 2);
    let (fx, fy, fz) = (f64::from(ax & 3) / 4.0, f64::from(ay & 3) / 4.0, f64::from(az & 3) / 4.0);
    let mut best = 0;
    let mut best_distance = f64::INFINITY;
    for i in 0..8 {
        let (x_even, y_even, z_even) = (i & 4 == 0, i & 2 == 0, i & 1 == 0);
        let (cx, cy, cz) = (if x_even { px } else { px + 1 }, if y_even { py } else { py + 1 }, if z_even { pz } else { pz + 1 });
        let distance = fiddled_distance(
            zoom_seed,
            cx,
            cy,
            cz,
            if x_even { fx } else { fx - 1.0 },
            if y_even { fy } else { fy - 1.0 },
            if z_even { fz } else { fz - 1.0 },
        );
        if best_distance > distance {
            best = i;
            best_distance = distance;
        }
    }
    (if best & 4 == 0 { px } else { px + 1 }, if best & 2 == 0 { py } else { py + 1 }, if best & 1 == 0 { pz } else { pz + 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `S` lines give the zoom seed the game makes from a world seed; `Z`
    /// lines the cell it chose for a block.
    #[test]
    fn matches_the_game() {
        let (mut seeds, mut cells) = (0, 0);
        for line in include_str!("../tests/zoom_fixtures.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            if p[0] == "S" {
                assert_eq!(zoom_seed(p[1].parse().unwrap()), p[2].parse::<i64>().unwrap());
                seeds += 1;
            } else {
                let n: Vec<i32> = p[2..].iter().map(|v| v.parse().unwrap()).collect();
                assert_eq!(cell_for_block(p[1].parse().unwrap(), n[0], n[1], n[2]), (n[3], n[4], n[5]), "block {} {} {}", n[0], n[1], n[2]);
                cells += 1;
            }
        }
        assert_eq!((seeds, cells), (3, 30));
    }
}
