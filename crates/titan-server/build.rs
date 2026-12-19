//! Fingerprints the world generator (its code and data, and how the server
//! turns its blocks into block states), so chunks kept on disk from an
//! earlier generator are never mixed with new ones.

use std::path::Path;

include!("build_version.rs");

fn hash_tree(path: &Path, h: &mut u64) {
    let mut entries: Vec<_> = match std::fs::read_dir(path) {
        Ok(dir) => dir.flatten().map(|e| e.path()).collect(),
        Err(_) => {
            if let Ok(bytes) = std::fs::read(path) {
                for b in path.to_string_lossy().bytes().chain(bytes) {
                    *h ^= u64::from(b);
                    *h = h.wrapping_mul(0x100_0000_01b3);
                }
            }
            return;
        }
    };
    entries.sort();
    for entry in entries {
        hash_tree(&entry, h);
    }
}

fn main() {
    let inputs = ["../titan-worldgen/src", "../titan-worldgen/data", "src/terrain.rs", "data/world_blocks.txt"];
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for input in inputs {
        println!("cargo:rerun-if-changed={input}");
        hash_tree(Path::new(input), &mut h);
    }
    println!("cargo:rustc-env=TITAN_GENERATOR_ID={h:016x}");
    println!("cargo:rerun-if-changed=build_version.rs");
    release_version();
}
