use std::time::Instant;
use titan_worldgen::{density::Data, overworld::Overworld};

fn main() {
    if std::env::var("JOIN").is_ok() {
        join_test();
        return;
    }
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
    let t = Instant::now();
    for i in 0..6 {
        let _ = world.finished_chunk(60 + i, 60);
    }
    println!("finished chunk (cold row of 6) avg {:?}", t.elapsed() / 6);
    let t = Instant::now();
    for i in 0..6 {
        let _ = world.finished_chunk(60 + i, 61);
    }
    println!("finished chunk (next row) avg {:?}", t.elapsed() / 6);
    {
        let t = Instant::now();
        for i in 0..6 {
            let _ = world.region_around(70 + i, 70);
        }
        println!("region_around (cached terrain after first) avg {:?}", t.elapsed() / 6);
        let t = Instant::now();
        for i in 0..6 {
            let mut region = world.region_around(70 + i, 70);
            world.decorate(&mut region);
        }
        println!("region + decorate avg {:?}", t.elapsed() / 6);
    }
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

#[allow(dead_code)]
pub fn join_test() {
    let data = Data::load();
    let world = Overworld::new(&data, 4321);
    let threads: usize = std::env::var("THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or(2);
    let mut keys: Vec<(i32, i32)> = (-8..=8).flat_map(|x| (-8..=8).map(move |z| (x, z))).collect();
    keys.sort_by_key(|&(x, z)| x * x + z * z);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let t = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(x, z)) = keys.get(i) else { break };
                let _ = world.finished_chunk(x, z);
            });
        }
    });
    println!("cache (terrain chunks, decorated chunks, changes): {:?}", world.cache_stats());
    println!("join 289 chunks on {threads} threads: {:?}", t.elapsed());
}
