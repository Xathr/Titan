//! The two files that describe a world to the game and to Paper:
//! `level.dat` and, since 26.x, `data/minecraft/world_gen_settings.dat`
//! (where the seed lives).
//!
//! Titan writes them for worlds made by the game's own generator, when they are
//! missing, so other servers open the world with the same seed. Existing files
//! (from a Paper world, say) are never overwritten; the seed in them is used.

use std::io;
use std::path::Path;

use crate::anvil::DATA_VERSION;
use crate::nbt::{self, Tag, compound};
use crate::terrain::Kind;

const SETTINGS: &str = "data/minecraft/world_gen_settings.dat";

fn now_millis() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn dimension(dim_type: &str, settings: &str, biome_source: Tag) -> Tag {
    compound([
        ("type", Tag::String(format!("minecraft:{dim_type}"))),
        ("generator", compound([("type", Tag::String("minecraft:noise".into())), ("settings", Tag::String(format!("minecraft:{settings}"))), ("biome_source", biome_source)])),
    ])
}

fn preset(name: &str) -> Tag {
    compound([("type", Tag::String("minecraft:multi_noise".into())), ("preset", Tag::String(format!("minecraft:{name}")))])
}

/// `level.dat` as the game writes it for a new world, minus the optional parts.
pub fn level_tag(name: &str, game_type: i32, spawn: (i32, i32, i32)) -> Tag {
    compound([(
        "Data",
        compound([
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("GameType", Tag::Int(game_type)),
            ("LastPlayed", Tag::Long(now_millis())),
            ("LevelName", Tag::String(name.to_owned())),
            ("ServerBrands", Tag::List(vec![Tag::String("titan".into())])),
            ("Time", Tag::Long(0)),
            ("Version", compound([("Id", Tag::Int(DATA_VERSION)), ("Name", Tag::String(titan_protocol::GAME_VERSION.into())), ("Series", Tag::String("main".into())), ("Snapshot", Tag::Byte(0))])),
            ("WasModded", Tag::Byte(1)),
            ("allowCommands", Tag::Byte(1)),
            ("difficulty_settings", compound([("difficulty", Tag::String("normal".into())), ("hardcore", Tag::Byte(0)), ("locked", Tag::Byte(0))])),
            ("initialized", Tag::Byte(1)),
            ("spawn", compound([("dimension", Tag::String("minecraft:overworld".into())), ("pitch", Tag::Float(0.0)), ("pos", Tag::IntArray(vec![spawn.0, spawn.1, spawn.2])), ("yaw", Tag::Float(0.0))])),
            ("version", Tag::Int(19133)),
            ("version_history", Tag::List(vec![Tag::Int(DATA_VERSION)])),
        ]),
    )])
}

/// The world generation settings: the seed and the three standard dimensions, the
/// overworld made with the named noise settings (`overworld`, `amplified` or `large_biomes`).
/// The game's own flat overworld (`FlatLevelGeneratorSettings.getDefault`).
fn flat() -> Tag {
    let layer = |block: &str, height: i32| compound([("block", Tag::String(format!("minecraft:{block}"))), ("height", Tag::Int(height))]);
    let settings = compound([
        ("biome", Tag::String("minecraft:plains".into())),
        ("features", Tag::Byte(0)),
        ("lakes", Tag::Byte(0)),
        ("layers", Tag::List(vec![layer("bedrock", 1), layer("dirt", 2), layer("grass_block", 1)])),
        ("structure_overrides", Tag::List(vec![Tag::String("minecraft:strongholds".into()), Tag::String("minecraft:villages".into())])),
    ]);
    compound([("type", Tag::String("minecraft:overworld".into())), ("generator", compound([("type", Tag::String("minecraft:flat".into())), ("settings", settings)]))])
}

/// The world as the game describes it: `kind` the overworld's, and whether it has structures.
pub fn settings_tag(seed: i64, kind: Kind, structures: bool) -> Tag {
    let overworld = match kind.settings_written() {
        Some(settings) => compound([
            ("type", Tag::String("minecraft:overworld".into())),
            ("generator", compound([("type", Tag::String("minecraft:flat".into())), ("settings", crate::script::packs::from_json(&settings))])),
        ]),
        None if kind.is_vanilla_overworld() => dimension("overworld", kind.overworld_settings(), preset("overworld")),
        None => flat(),
    };
    compound([
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "data",
            compound([
                ("seed", Tag::Long(seed)),
                ("generate_structures", Tag::Byte(i8::from(structures))),
                ("bonus_chest", Tag::Byte(0)),
                (
                    "dimensions",
                    compound([
                        ("minecraft:overworld", overworld),
                        ("minecraft:the_nether", dimension("the_nether", "nether", preset("nether"))),
                        ("minecraft:the_end", dimension("the_end", "end", compound([("type", Tag::String("minecraft:the_end".into()))]))),
                    ]),
                ),
            ]),
        ),
    ])
}

fn write_new(path: &Path, tag: &Tag) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, nbt::gzip(&nbt::write_root(tag)))
}

/// Writes whichever of the two files is missing.
pub fn write_missing(dir: &Path, seed: u64, spawn: (i32, i32, i32), kind: Kind, structures: bool) -> io::Result<()> {
    write_new(&dir.join("level.dat"), &level_tag("Titan", 1, spawn))?;
    write_new(&dir.join(SETTINGS), &settings_tag(seed as i64, kind, structures))
}

/// The features a world was made with (its experiments), as `level.dat` has them.
pub fn experiments(dir: &Path) -> Vec<String> {
    let read = || {
        let root = nbt::read_root(&nbt::ungzip(&std::fs::read(dir.join("level.dat")).ok()?).ok()?).ok()?;
        Some(root.get("Data")?.get("enabled_features")?.as_list()?.iter().filter_map(|f| f.as_str().map(crate::script::full)).collect())
    };
    read().unwrap_or_default()
}

/// Records a new spawn point in `level.dat`, keeping everything else in it.
pub fn write_spawn(dir: &Path, spawn: (i32, i32, i32)) -> io::Result<()> {
    let path = dir.join("level.dat");
    let bytes = std::fs::read(&path)?;
    let mut tag = nbt::read_root(&nbt::ungzip(&bytes).map_err(|e| io::Error::other(e.0))?).map_err(|e| io::Error::other(e.0))?;
    let Tag::Compound(root) = &mut tag else { return Err(io::Error::other("level.dat is not a compound")) };
    let Some((_, Tag::Compound(data))) = root.iter_mut().find(|(k, _)| k == "Data") else { return Err(io::Error::other("level.dat has no Data")) };
    let place = compound([("dimension", Tag::String("minecraft:overworld".into())), ("pitch", Tag::Float(0.0)), ("pos", Tag::IntArray(vec![spawn.0, spawn.1, spawn.2])), ("yaw", Tag::Float(0.0))]);
    data.retain(|(k, _)| !matches!(k.as_str(), "spawn" | "SpawnX" | "SpawnY" | "SpawnZ"));
    data.push(("spawn".to_owned(), place));
    let temp = path.with_extension("dat_new");
    std::fs::write(&temp, nbt::gzip(&nbt::write_root(&tag)))?;
    std::fs::rename(temp, path)
}

/// The spawn point recorded in `level.dat` (as the game writes it now, or
/// the older `SpawnX`, `SpawnY`, `SpawnZ`), if there is one.
pub fn read_spawn(dir: &Path) -> Option<(i32, i32, i32)> {
    let bytes = std::fs::read(dir.join("level.dat")).ok()?;
    let tag = nbt::read_root(&nbt::ungzip(&bytes).ok()?).ok()?;
    let data = tag.get("Data")?;
    if let Some(Tag::IntArray(pos)) = data.get("spawn").and_then(|s| s.get("pos")) {
        if let [x, y, z] = pos[..] {
            return Some((x, y, z));
        }
    }
    let int = |key: &str| match data.get(key)? {
        Tag::Int(v) => Some(*v),
        _ => None,
    };
    Some((int("SpawnX")?, int("SpawnY")?, int("SpawnZ")?))
}

/// The seed recorded by the game or Paper, if the world has one.
pub fn read_seed(dir: &Path) -> Option<u64> {
    let bytes = std::fs::read(dir.join(SETTINGS)).ok()?;
    let tag = nbt::read_root(&nbt::ungzip(&bytes).ok()?).ok()?;
    match tag.get("data")?.get("seed")? {
        Tag::Long(seed) => Some(*seed as u64),
        _ => None,
    }
}

/// Whether the game made a world with structures.
pub fn read_structures(dir: &Path) -> bool {
    let read = || Some(!matches!(nbt::read_root(&nbt::ungzip(&std::fs::read(dir.join(SETTINGS)).ok()?).ok()?).ok()?.get("data")?.get("generate_structures")?, Tag::Byte(0)));
    read().unwrap_or(true)
}

/// A tag as JSON, as far as a flat world's settings go.
fn json(tag: &Tag) -> serde_json::Value {
    match tag {
        Tag::Compound(all) => all.iter().map(|(k, v)| (k.clone(), if matches!(k.as_str(), "features" | "lakes") { (v.as_number() == Some(1.0)).into() } else { json(v) })).collect::<serde_json::Map<_, _>>().into(),
        Tag::List(all) => all.iter().map(json).collect(),
        Tag::String(text) => text.as_str().into(),
        other => (other.as_number().unwrap_or(0.0) as i64).into(),
    }
}

/// The noise settings the game made a world's overworld with (`overworld`, `amplified`,
/// `large_biomes`, ...), if its settings file says; `superflat` for the usual flat world, and
/// what it is made of for any other (see [`Kind::Written`]).
pub fn read_overworld_settings(dir: &Path) -> Option<String> {
    let bytes = std::fs::read(dir.join(SETTINGS)).ok()?;
    let tag = nbt::read_root(&nbt::ungzip(&bytes).ok()?).ok()?;
    let generator = tag.get("data")?.get("dimensions")?.get("minecraft:overworld")?.get("generator")?;
    if generator.get("type").and_then(Tag::as_str) == Some("minecraft:flat") {
        let settings = json(generator.get("settings")?);
        let usual = json(flat().get("generator")?.get("settings")?);
        if settings == usual {
            return Some("superflat".to_owned());
        }
        return Kind::written(&settings.to_string()).map(|k| k.name().to_owned()).or_else(|| Some("superflat".to_owned()));
    }
    let name = generator.get("settings")?.as_str()?.to_owned();
    Some(name.strip_prefix("minecraft:").unwrap_or(&name).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_world_says_so_to_the_game() {
        let dir = std::env::temp_dir().join(format!("titan-leveldat-flat-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_missing(&dir, 5, (0, -60, 0), Kind::Superflat, false).unwrap();
        assert_eq!(read_overworld_settings(&dir).as_deref(), Some("superflat"));
        assert_eq!(read_seed(&dir), Some(5));
        assert!(!read_structures(&dir));
        let tag = settings_tag(5, Kind::Superflat, true);
        let settings = tag.get("data").and_then(|d| d.get("dimensions")?.get("minecraft:overworld")?.get("generator")?.get("settings")).unwrap();
        assert_eq!(settings.get("layers").and_then(Tag::as_list).map(<[Tag]>::len), Some(3));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_seed_survives_a_round_trip_and_existing_files_are_kept() {
        let dir = std::env::temp_dir().join(format!("titan-level-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_missing(&dir, (-5i64) as u64, (0, 70, 0), Kind::Amplified, true).unwrap();
        assert_eq!(read_spawn(&dir), Some((0, 70, 0)));
        assert_eq!(read_seed(&dir), Some((-5i64) as u64));
        assert_eq!(read_overworld_settings(&dir).as_deref(), Some("amplified"));
        write_missing(&dir, 9, (0, 70, 0), Kind::Vanilla, true).unwrap();
        assert_eq!(read_seed(&dir), Some((-5i64) as u64), "an existing file is not overwritten");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_world_of_ones_own_layers_is_kept_as_the_game_keeps_it() {
        let dir = std::env::temp_dir().join(format!("titan-leveldat-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let kind = Kind::written(r#"{"layers":[{"block":"minecraft:bedrock","height":1},{"block":"sand","height":9}],"biome":"desert","features":true,"structure_overrides":[]}"#).unwrap();
        write_missing(&dir, 5, (0, -54, 0), kind, true).unwrap();
        let back = Kind::parse(&read_overworld_settings(&dir).unwrap()).unwrap();
        assert_eq!(back.settings_written(), kind.settings_written());
        assert!(read_structures(&dir) && back.is_generated() && crate::land::is_flat(back));
        for wrong in ["{}", "{\"layers\":[{\"block\":\"nothing\",\"height\":1}]}", "{\"layers\":[{\"block\":\"stone\"}]}", "layers"] {
            assert!(Kind::written(wrong).is_none(), "{wrong}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Writes a sample world folder for the game's own reader to check.
    #[test]
    #[ignore = "writes /tmp/mca/lvl for an external check"]
    fn write_sample_for_the_game() {
        let dir = std::path::Path::new("/tmp/mca/lvl");
        let _ = std::fs::remove_dir_all(dir);
        write_missing(dir, 1234, (0, 70, 0), Kind::Vanilla, true).unwrap();
    }
}
