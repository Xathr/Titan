//! Where the game keeps the parts of a world (since 26.1).
//!
//! Every dimension has a folder of its own under `dimensions/`, the overworld too, with its
//! `region`, `entities`, `poi` and `data`; what is about players is under `players/`. Worlds
//! from before (the game's, Paper's and Titan's own) had the overworld's land in the world
//! folder itself, the nether's in `DIM-1`, the end's in `DIM1` and players' things in
//! `playerdata`, `stats` and `advancements`. Such a world is put in today's order when it is
//! opened, as the game does it (`DimensionStorageFileFix`, `PlayerStorageFileFix`): folders
//! are given new places, nothing is written anew and nothing is thrown away.

use std::io;
use std::path::{Path, PathBuf};

pub const OVERWORLD: &str = "dimensions/minecraft/overworld";
pub const NETHER: &str = "dimensions/minecraft/the_nether";
pub const END: &str = "dimensions/minecraft/the_end";

/// Where the land of a dimension is (its `region`, `entities`, `poi` and `data`), by the folder
/// its other files are in: for the overworld, whose others are in the world folder itself, its
/// folder in there; for the rest that very folder.
pub fn land(dir: &Path) -> PathBuf {
    let of_its_own = dir.components().any(|c| c.as_os_str() == "dimensions") || dir.file_name().is_some_and(|n| n == "DIM-1" || n == "DIM1");
    if of_its_own { dir.to_owned() } else { dir.join(OVERWORLD) }
}

/// Moves `from` to `to`, if it is there. Where something is there already, folders of `data`
/// are put together; of anything else, what has been played on (`from`) comes in its place, and
/// what was there is kept beside it under another name.
fn put(from: &Path, to: &Path, moved: &mut usize) -> io::Result<()> {
    if !from.exists() {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // (One with nothing in it is no loss.)
    if to.is_dir() && std::fs::read_dir(to)?.next().is_none() {
        std::fs::remove_dir(to)?;
    }
    if to.exists() {
        if from.is_dir() && to.is_dir() && to.ancestors().take(2).any(|p| p.file_name().is_some_and(|n| n == "data")) {
            return put_all(from, to, moved);
        }
        let name = to.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let aside = (1..).map(|n| to.with_file_name(format!("{name}-other-{n}"))).find(|p| !p.exists()).expect("some number is free");
        std::fs::rename(to, &aside)?;
        tracing::warn!("{} was there twice; the one Titan has been using stays in use, and the other is kept as {}", to.display(), aside.display());
    }
    std::fs::rename(from, to)?;
    *moved += 1;
    Ok(())
}

/// Everything in one folder into another; the first is taken away if that leaves it empty.
fn put_all(from: &Path, to: &Path, moved: &mut usize) -> io::Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    let inside: Vec<PathBuf> = std::fs::read_dir(from)?.filter_map(|e| Some(e.ok()?.path())).collect();
    for path in inside {
        if let Some(name) = path.file_name() {
            put(&path, &to.join(name), moved)?;
        }
    }
    let _ = std::fs::remove_dir(from);
    Ok(())
}

/// A file of older versions of the game, where today's is not there.
fn rename_missing(from: &Path, to: &Path, moved: &mut usize) -> io::Result<()> {
    if to.exists() { Ok(()) } else { put(from, to, moved) }
}

/// Puts a world folder in today's order.
pub fn upgrade(world: &Path) -> io::Result<()> {
    if land(world) == world {
        return Ok(());
    }
    let mut moved = 0;
    let n = &mut moved;
    for part in ["region", "entities", "poi"] {
        put(&world.join(part), &world.join(OVERWORLD).join(part), n)?;
    }
    for (old, new) in [("DIM-1", NETHER), ("DIM1", END)] {
        put_all(&world.join(old), &world.join(new), n)?;
    }
    for (old, new) in [("playerdata", "players/data"), ("stats", "players/stats"), ("advancements", "players/advancements")] {
        put(&world.join(old), &world.join(new), n)?;
    }
    let data = world.join("data");
    // What each dimension has its own of.
    rename_missing(&data.join("minecraft/world_border.dat"), &world.join(OVERWORLD).join("data/minecraft/world_border.dat"), n)?;
    for (from, dimension) in [(data.clone(), OVERWORLD), (world.join(NETHER).join("data"), NETHER), (world.join(END).join("data"), END)] {
        let to = world.join(dimension).join("data/minecraft");
        for (old, new) in [("chunks.dat", "chunk_tickets.dat"), ("raids.dat", "raids.dat"), ("raids_end.dat", "raids.dat"), ("world_border.dat", "world_border.dat")] {
            rename_missing(&from.join(old), &to.join(new), n)?;
        }
    }
    for name in ["scoreboard", "stopwatches", "random_sequences"] {
        rename_missing(&data.join(format!("{name}.dat")), &data.join(format!("minecraft/{name}.dat")), n)?;
    }
    rename_missing(&data.join("idcounts.dat"), &data.join("minecraft/maps/last_id.dat"), n)?;
    for file in std::fs::read_dir(&data).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if let Some(map) = name.strip_prefix("map_").and_then(|m| m.strip_suffix(".dat")).filter(|m| m.parse::<u32>().is_ok()) {
            rename_missing(&file.path(), &data.join(format!("minecraft/maps/{map}.dat")), n)?;
        }
    }
    if moved > 0 {
        tracing::info!("The world's folders were put where the game keeps them now (dimensions/minecraft/..., players/...)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("titan-layout-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, name: &str, text: &str) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(dir: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(dir.join(name)).ok()
    }

    #[test]
    fn an_older_world_is_put_in_todays_order() {
        let dir = world("old");
        for (name, text) in [
            ("level.dat", "level"), ("region/r.0.0.mca", "land"), ("entities/r.0.0.mca", "pigs"), ("poi/r.0.0.mca", "beds"), ("blockentities.json", "signs"),
            ("DIM-1/region/r.0.0.mca", "nether"), ("DIM-1/creatures.txt", "striders"), ("DIM-1/data/raids.dat", "raids"), ("DIM1/data/minecraft/ender_dragon_fight.dat", "dragon"),
            ("DIM1/data/raids_end.dat", "end raids"), ("playerdata/a.dat", "amy"), ("stats/a.json", "stats"), ("advancements/a.json", "earned"),
            ("data/minecraft/world_border.dat", "border"), ("data/minecraft/weather.dat", "rain"), ("data/chunks.dat", "forced"), ("data/idcounts.dat", "7"), ("data/map_7.dat", "map"), ("data/scoreboard.dat", "scores"),
        ] {
            write(&dir, name, text);
        }
        upgrade(&dir).unwrap();
        for (name, text) in [
            ("level.dat", "level"), ("blockentities.json", "signs"), ("data/minecraft/weather.dat", "rain"), ("data/minecraft/scoreboard.dat", "scores"), ("data/minecraft/maps/7.dat", "map"), ("data/minecraft/maps/last_id.dat", "7"),
            ("dimensions/minecraft/overworld/region/r.0.0.mca", "land"), ("dimensions/minecraft/overworld/entities/r.0.0.mca", "pigs"), ("dimensions/minecraft/overworld/poi/r.0.0.mca", "beds"),
            ("dimensions/minecraft/overworld/data/minecraft/world_border.dat", "border"), ("dimensions/minecraft/overworld/data/minecraft/chunk_tickets.dat", "forced"),
            ("dimensions/minecraft/the_nether/region/r.0.0.mca", "nether"), ("dimensions/minecraft/the_nether/creatures.txt", "striders"), ("dimensions/minecraft/the_nether/data/minecraft/raids.dat", "raids"),
            ("dimensions/minecraft/the_end/data/minecraft/ender_dragon_fight.dat", "dragon"), ("dimensions/minecraft/the_end/data/minecraft/raids.dat", "end raids"),
            ("players/data/a.dat", "amy"), ("players/stats/a.json", "stats"), ("players/advancements/a.json", "earned"),
        ] {
            assert_eq!(read(&dir, name).as_deref(), Some(text), "{name}");
        }
        for gone in ["region", "entities", "poi", "DIM-1", "DIM1", "playerdata", "stats", "advancements"] {
            assert!(!dir.join(gone).exists(), "{gone}");
        }
        // Again: nothing to do.
        upgrade(&dir).unwrap();
        assert_eq!(read(&dir, "dimensions/minecraft/overworld/region/r.0.0.mca").as_deref(), Some("land"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_world_of_todays_game_is_left_as_it_is_and_nothing_is_lost_where_both_are_there() {
        let dir = world("both");
        write(&dir, "dimensions/minecraft/overworld/region/r.0.0.mca", "the game's");
        write(&dir, "players/data/a.dat", "amy");
        upgrade(&dir).unwrap();
        assert_eq!((read(&dir, "dimensions/minecraft/overworld/region/r.0.0.mca").as_deref(), read(&dir, "players/data/a.dat").as_deref()), (Some("the game's"), Some("amy")));
        assert_eq!(std::fs::read_dir(dir.join("dimensions/minecraft/overworld")).unwrap().count(), 1);
        // Opened by the game after Titan had played on it: two lands.
        write(&dir, "region/r.0.0.mca", "played on");
        upgrade(&dir).unwrap();
        assert_eq!(read(&dir, "dimensions/minecraft/overworld/region/r.0.0.mca").as_deref(), Some("played on"));
        assert_eq!(read(&dir, "dimensions/minecraft/overworld/region-other-1/r.0.0.mca").as_deref(), Some("the game's"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_dimension_has_its_land_in_a_folder_of_its_own() {
        let world = Path::new("worlds/mine");
        assert_eq!(land(world), world.join(OVERWORLD));
        assert_eq!(land(&world.join(NETHER)), world.join(NETHER));
        assert_eq!(land(Path::new("mine_nether/DIM-1")), Path::new("mine_nether/DIM-1"));
    }
}
