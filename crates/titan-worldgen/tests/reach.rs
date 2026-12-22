//! How far worlds reach is one thing for the whole process, so this has one of its own.

use titan_worldgen::density::Data;
use titan_worldgen::overworld::{Flat, Overworld};
use titan_worldgen::reach;

/// The names of a chunk's blocks from layer -64 to 319.
fn usual_part(world: &Overworld, (cx, cz): (i32, i32)) -> Vec<String> {
    let blocks = world.finished_chunk(cx, cz);
    let (from, tall) = ((-64 - reach::low_y()) as usize, reach::tall() as usize);
    blocks.chunks(tall).flat_map(|column| &column[from..from + 384]).map(|b| world.palette().name(*b).to_owned()).collect()
}

#[test]
fn worlds_that_could_go_further_are_as_they_were() {
    let data = Data::load();
    let spots = [(0, 0), (9, -14), (-31, 22), (100, 100)];
    let made = |data: &Data| {
        let (over, nether) = (Overworld::new(data, 5), Overworld::nether(data, 5));
        spots.iter().map(|s| (usual_part(&over, *s), usual_part(&nether, *s))).collect::<Vec<_>>()
    };
    let before = made(&data);
    reach::stretch(-128, 511);
    assert_eq!((reach::low_y(), reach::tall(), reach::section_count()), (-128, 640, 40));
    for ((spot, now), then) in spots.iter().zip(made(&data)).zip(&before) {
        let differ = |a: &[String], b: &[String]| a.iter().zip(b).filter(|(a, b)| a != b).count();
        assert_eq!((differ(&now.0, &then.0), differ(&now.1, &then.1)), (0, 0), "chunk {spot:?}");
    }
    let world = Overworld::new(&data, 5);
    let blocks = world.finished_chunk(0, 0);
    assert!(blocks.chunks(640).all(|column| column[..64].iter().chain(&column[448..]).all(|b| *b == 0) && column[64] != 0), "nothing under it or over it");
    // A flat world from the very bottom to the very top.
    let flat = Flat { layers: vec![("minecraft:bedrock".into(), 1), ("minecraft:stone".into(), 700)], biome: "plains".into(), ..Default::default() };
    let world = Overworld::flat(&data, 5, &flat, (-128, 511));
    let blocks = world.finished_chunk(3, 3);
    assert_eq!(blocks.len(), 256 * 640);
    assert!(blocks.iter().all(|b| *b != 0));
}
