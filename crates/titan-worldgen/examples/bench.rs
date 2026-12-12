use std::time::Instant;
use titan_worldgen::{density::Data, overworld::Overworld};

fn main() {
    let data = Data::load();
    let t = Instant::now();
    let world = Overworld::new(&data, 1234);
    println!("setup {:?}", t.elapsed());
    let t = Instant::now();
    let _ = world.fill_chunk(40, 40);
    println!("fill (first) {:?}", t.elapsed());
    let t = Instant::now();
    for i in 0..8 {
        let _ = world.fill_chunk(41 + i, 40);
    }
    println!("fill avg {:?}", t.elapsed() / 8);
    let t = Instant::now();
    for i in 0..8 {
        let _ = world.generate_chunk(41 + i, 41);
    }
    println!("full chunk avg {:?}", t.elapsed() / 8);
    let plain = Overworld::new(&data, 1234).without_caves();
    let t = Instant::now();
    for i in 0..8 {
        let _ = plain.generate_chunk(41 + i, 41);
    }
    println!("no caves avg {:?}", t.elapsed() / 8);
    let t = Instant::now();
    for i in 0..8 {
        let _ = world.chunk_biomes(41 + i, 42);
    }
    println!("biomes avg {:?}", t.elapsed() / 8);
}

#[allow(dead_code)]
fn extra() {}
