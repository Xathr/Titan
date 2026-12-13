use std::time::Instant;
use titan_worldgen::{density::Data, overworld::Overworld};

fn main() {
    if std::env::var("MARKED").is_ok() {
        marked();
        return;
    }
    let data = Data::load();
    let world = Overworld::new(&data, 1234);
    let _ = world.generate_chunk(200, 200); // warm up
    let mut times: Vec<f64> = (0..24)
        .map(|i| {
            let t = Instant::now();
            let _ = world.generate_chunk(210 + i % 6, 210 + i / 6);
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("chunk ms: min {:.1} median {:.1}", times[0], times[times.len() / 2]);
}

#[allow(dead_code)]
pub fn marked() {
    let data = Data::load();
    let world = Overworld::new(&data, 1234);
    let counts: Vec<usize> = (0..10).map(|i| world.generate_chunk_marked(787 + i, -2542).1.len()).collect();
    println!("marked fluid blocks per chunk: {counts:?}");
}
