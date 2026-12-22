//! An item's data (its components) between the two ways it is written: the bytes
//! the game sends, and the NBT it saves.
//!
//! Each kind Titan knows is described once ([`shape`]), and read and written both
//! ways from that. `tests/item_data.txt` holds the game's own of each to compare with.

use std::sync::OnceLock;

use crate::nbt::Tag;

/// How a value is written: as bytes, and as NBT.
enum Shape {
    /// Nothing: that it is there says it all.
    Unit,
    /// A whole number in as few bytes as it needs, or in four.
    Var,
    Int,
    /// The same as one byte of NBT.
    Small,
    Bool,
    Float,
    Double,
    Str,
    /// NBT as it is.
    Nbt,
    /// One of a list, by its place in it; a name of the game's (`minecraft:...`) or a plain word.
    Name(&'static dyn Fn() -> &'static [String]),
    Word(&'static [&'static str]),
    /// One of some words, each with a number of its own.
    Coded(&'static [(&'static str, i32)]),
    /// One of a registry, its number counted from one (0 stands for one written out in full).
    Holder(&'static str),
    List(&'static Shape),
    /// Names with numbers: enchantments with their levels.
    Levels,
    /// Names with words: a block's properties.
    Words,
    /// Text with a tamer version of it for those who asked for one; NBT leaves the wrapping off.
    Filtered(&'static Shape),
    Item,
    /// Slots in order, empty ones and all; NBT lists only the full ones.
    Slots,
    Fields(&'static [Field]),
    /// A player, by all there is to know or only some.
    Profile,
    /// An entity's kind, then its NBT without that.
    Entity,
    /// A block's place, packed.
    Place,
}

struct Field(&'static str, Shape, Missing);

/// What it means for a field not to be there.
enum Missing {
    /// It always is.
    Never,
    /// A yes or no before it says whether it is.
    Marked,
    /// It has its usual value, which NBT leaves out.
    Usual(i32),
    /// It is an empty list.
    Empty,
}

use Missing::{Empty, Marked, Never, Usual};
use Shape::{Coded, Bool, Double, Entity, Fields, Filtered, Float, Holder, Int, Item, Levels, List, Name, Nbt, Place, Profile, Slots, Small, Str, Unit, Var, Word, Words};

/// The game's names of the kinds of data, by number.
pub fn names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| include_str!("../data/item_components.txt").lines().collect())
}

fn full(list: impl Iterator<Item = String>) -> Vec<String> {
    list.map(|n| if n.contains(':') { n } else { format!("minecraft:{n}") }).collect()
}

fn potions() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| full(crate::effects::potion_names().map(str::to_owned)))
}

fn effects() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| full(crate::effects::EFFECTS.iter().map(|e| (*e).to_owned())))
}

fn attributes() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| full(crate::attributes::ALL.iter().map(|e| e.name.to_owned())))
}

fn kinds() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| full(names().iter().map(|e| (*e).to_owned())))
}

/// The sixteen colours, by number.
pub const DYES: [&str; 16] = ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
/// The patterns of tropical fish, with the game's numbers (the shape, then the pattern of it).
pub const FISH_PATTERNS: [(&str, i32); 12] = [("kob", 0), ("sunstreak", 256), ("snooper", 512), ("dasher", 768), ("brinely", 1024), ("spotty", 1280), ("flopper", 1), ("stripey", 257), ("glitter", 513), ("blockfish", 769), ("betty", 1025), ("clayfish", 1281)];
const COLOURS: Shape = Word(&DYES);
const EFFECT: Shape = Fields(&[Field("id", Name(&effects), Never), Field("amplifier", Small, Usual(0)), Field("duration", Var, Usual(0)), Field("ambient", Bool, Usual(0)), Field("show_particles", Bool, Usual(1)), Field("show_icon", Bool, Usual(1)), Field("hidden_effect", Nbt, Marked)]);
const EXPLOSION: Shape = Fields(&[Field("shape", Word(&["small_ball", "large_ball", "star", "creeper", "burst"]), Never), Field("colors", List(&Int), Empty), Field("fade_colors", List(&Int), Empty), Field("has_trail", Bool, Usual(0)), Field("has_twinkle", Bool, Usual(0))]);
const SLOT_GROUPS: Shape = Word(&["any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor", "body", "saddle"]);

/// How a kind of data is written, if Titan knows.
fn shape(kind: &str) -> Option<&'static Shape> {
    Some(match kind {
        "custom_data" | "container_loot" | "lock" | "recipes" | "debug_stick_state" | "bucket_entity_data" | "custom_name" | "item_name" => &Nbt,
        "max_stack_size" | "max_damage" | "damage" | "repair_cost" | "map_id" | "ominous_bottle_amplifier" => &Var,
        "unbreakable" | "glider" | "intangible_projectile" => &Unit,
        "item_model" | "note_block_sound" | "tooltip_style" => &Str,
        "lore" => &List(&Nbt),
        "rarity" => &Word(&["common", "uncommon", "rare", "epic"]),
        "enchantments" | "stored_enchantments" => &Levels,
        "attribute_modifiers" => &List(&Fields(&[Field("type", Name(&attributes), Never), Field("id", Str, Never), Field("amount", Double, Never), Field("operation", Word(&["add_value", "add_multiplied_base", "add_multiplied_total"]), Never), Field("slot", SLOT_GROUPS, Usual(0)), Field("display", Nbt, Marked)])),
        "custom_model_data" => &Fields(&[Field("floats", List(&Float), Empty), Field("flags", List(&Bool), Empty), Field("strings", List(&Str), Empty), Field("colors", List(&Int), Empty)]),
        "tooltip_display" => &Fields(&[Field("split_lines", Bool, Usual(1)), Field("hide_tooltip", Bool, Usual(0)), Field("hidden_components", List(&Name(&kinds)), Empty)]),
        "enchantment_glint_override" => &Bool,
        "dyed_color" => &Int,
        "charged_projectiles" | "bundle_contents" => &List(&Item),
        "potion_contents" => &Fields(&[Field("potion", Name(&potions), Marked), Field("custom_color", Int, Marked), Field("custom_effects", List(&EFFECT), Empty), Field("custom_name", Str, Marked)]),
        "potion_duration_scale" => &Float,
        "suspicious_stew_effects" => &List(&Fields(&[Field("id", Name(&effects), Never), Field("duration", Var, Usual(160))])),
        "writable_book_content" => &Fields(&[Field("pages", List(&Filtered(&Str)), Empty)]),
        "written_book_content" => &Fields(&[Field("title", Filtered(&Str), Never), Field("author", Str, Never), Field("generation", Var, Usual(0)), Field("pages", List(&Filtered(&Nbt)), Empty), Field("resolved", Bool, Usual(0))]),
        "trim" => &Fields(&[Field("material", Holder("trim_material"), Never), Field("pattern", Holder("trim_pattern"), Never)]),
        "entity_data" => &Entity,
        "instrument" => &Holder("instrument"),
        "lodestone_tracker" => &Fields(&[Field("target", Fields(&[Field("dimension", Str, Never), Field("pos", Place, Never)]), Marked), Field("tracked", Bool, Usual(1))]),
        "firework_explosion" => &EXPLOSION,
        "fireworks" => &Fields(&[Field("flight_duration", Small, Usual(0)), Field("explosions", List(&EXPLOSION), Empty)]),
        "profile" => &Profile,
        "banner_patterns" => &List(&Fields(&[Field("pattern", Holder("banner_pattern"), Never), Field("color", COLOURS, Never)])),
        "base_color" | "dye" | "wolf/collar" | "cat/collar" | "sheep/color" | "shulker/color" => &COLOURS,
        "pot_decorations" => &Fields(&[Field("back", Item, Marked), Field("left", Item, Marked), Field("right", Item, Marked), Field("front", Item, Marked)]),
        "container" => &Slots,
        "axolotl/variant" => &Word(&["lucy", "wild", "gold", "cyan", "blue"]),
        "salmon/size" => &Word(&["small", "medium", "large"]),
        "parrot/variant" => &Word(&["red_blue", "blue", "green", "yellow_blue", "gray"]),
        "fox/variant" => &Word(&["red", "snow"]),
        "mooshroom/variant" => &Word(&["red", "brown"]),
        "horse/variant" => &Word(&["white", "creamy", "chestnut", "brown", "black", "gray", "dark_brown"]),
        "llama/variant" => &Word(&["creamy", "white", "brown", "gray"]),
        "tropical_fish/base_color" | "tropical_fish/pattern_color" => &COLOURS,
        "tropical_fish/pattern" => &Coded(&FISH_PATTERNS),
        "block_state" => &Words,
        _ => return None,
    })
}

struct In<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl In<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let part = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn var(&mut self) -> Option<i32> {
        let mut value = 0u32;
        for i in 0..5 {
            let b = self.byte()?;
            value |= u32::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                return Some(value as i32);
            }
        }
        None
    }

    /// How many there are of something, each at least a byte long.
    fn count(&mut self) -> Option<usize> {
        usize::try_from(self.var()?).ok().filter(|n| *n <= self.bytes.len() - self.at)
    }

    fn int(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn str(&mut self) -> Option<String> {
        let n = self.count()?;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }

    fn nbt(&mut self) -> Option<Tag> {
        let (tag, used) = crate::nbt::read_network(self.bytes.get(self.at..)?)?;
        self.at += used;
        Some(tag)
    }
}

fn put_var(out: &mut Vec<u8>, v: i32) {
    let mut v = v as u32;
    while v >= 0x80 {
        out.push((v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_var(out, s.len() as i32);
    out.extend_from_slice(s.as_bytes());
}

fn whole(tag: &Tag) -> Option<i32> {
    crate::script::snbt::number(tag).map(|n| n as i32)
}

fn flag(tag: &Tag) -> Option<u8> {
    whole(tag).map(|n| u8::from(n != 0))
}

fn listed(list: &str, id: i32) -> Option<String> {
    crate::config_data::registry_entry_name(list, id).map(|n| if n.contains(':') { n } else { format!("minecraft:{n}") })
}

fn place_of(list: &str, name: &str) -> Option<i32> {
    crate::config_data::registry_entry_id(list, name).or_else(|| crate::config_data::registry_entry_id(list, name.trim_start_matches("minecraft:")))
}

/// Where a name is in a list of the game's names, given with or without `minecraft:`.
fn index(list: &[String], name: &str) -> Option<i32> {
    list.iter().position(|n| n == name || n.strip_prefix("minecraft:") == Some(name)).map(|i| i as i32)
}

impl Shape {
    /// Reads the bytes into NBT.
    fn read(&self, r: &mut In<'_>) -> Option<Tag> {
        Some(match self {
            Unit => Tag::Compound(Vec::new()),
            Var => Tag::Int(r.var()?),
            Int => Tag::Int(r.int()?),
            Small => Tag::Byte(r.var()? as i8),
            Bool => Tag::Byte(i8::from(r.byte()? != 0)),
            Float => Tag::Float(f32::from_be_bytes(r.take(4)?.try_into().ok()?)),
            Double => Tag::Double(f64::from_be_bytes(r.take(8)?.try_into().ok()?)),
            Str => Tag::String(r.str()?),
            Nbt => r.nbt()?,
            Name(list) => Tag::String(list().get(usize::try_from(r.var()?).ok()?)?.clone()),
            Coded(list) => {
                let number = r.var()?;
                Tag::String(list.iter().find(|w| w.1 == number)?.0.to_owned())
            }
            Word(list) => Tag::String((*list.get(usize::try_from(r.var()?).ok()?)?).to_owned()),
            Holder(list) => Tag::String(listed(list, r.var()?.checked_sub(1).filter(|i| *i >= 0)?)?),
            List(of) => {
                let n = r.count()?;
                Tag::List((0..n).map(|_| of.read(r)).collect::<Option<_>>()?)
            }
            Levels => {
                let n = r.count()?;
                Tag::Compound((0..n).map(|_| Some((listed("enchantment", r.var()?)?, Tag::Int(r.var()?)))).collect::<Option<_>>()?)
            }
            Words => {
                let n = r.count()?;
                Tag::Compound((0..n).map(|_| Some((r.str()?, Tag::String(r.str()?)))).collect::<Option<_>>()?)
            }
            Filtered(of) => {
                let raw = of.read(r)?;
                let mut fields = vec![("raw".to_owned(), raw)];
                if r.byte()? != 0 {
                    fields.push(("filtered".to_owned(), of.read(r)?));
                }
                Tag::Compound(fields)
            }
            Item => read_item(r)?,
            Slots => {
                let n = r.count()?;
                let mut out = Vec::new();
                for slot in 0..n {
                    if r.byte()? != 0 {
                        out.push(crate::nbt::compound([("slot", Tag::Int(slot as i32)), ("item", read_item(r)?)]));
                    }
                }
                Tag::List(out)
            }
            Fields(fields) => {
                let mut out = Vec::new();
                for Field(name, of, missing) in *fields {
                    if matches!(missing, Marked) && r.byte()? == 0 {
                        continue;
                    }
                    let value = of.read(r)?;
                    let left_out = match (missing, &value) {
                        (Usual(usual), Tag::String(_)) => value == Word(&["any"]).read(&mut In { bytes: &[*usual as u8], at: 0 })?,
                        (Usual(usual), v) => whole(v) == Some(*usual),
                        (Empty, v) => crate::script::snbt::entries(v).is_empty(),
                        _ => false,
                    };
                    if !left_out {
                        out.push(((*name).to_owned(), value));
                    }
                }
                Tag::Compound(out)
            }
            Profile => {
                let all = r.byte()? != 0;
                let mut out = Vec::new();
                let mut id = None;
                if all {
                    id = Some((0..4).map(|_| r.int()).collect::<Option<Vec<i32>>>()?);
                    out.push(("name".to_owned(), Tag::String(r.str()?)));
                } else {
                    if r.byte()? != 0 {
                        out.push(("name".to_owned(), Tag::String(r.str()?)));
                    }
                    if r.byte()? != 0 {
                        id = Some((0..4).map(|_| r.int()).collect::<Option<Vec<i32>>>()?);
                    }
                }
                out.extend(id.map(|i| ("id".to_owned(), Tag::IntArray(i))));
                let n = r.count()?;
                let mut list = Vec::new();
                for _ in 0..n {
                    let mut p = vec![("name".to_owned(), Tag::String(r.str()?)), ("value".to_owned(), Tag::String(r.str()?))];
                    if r.byte()? != 0 {
                        p.push(("signature".to_owned(), Tag::String(r.str()?)));
                    }
                    list.push(Tag::Compound(p));
                }
                if !list.is_empty() {
                    out.push(("properties".to_owned(), Tag::List(list)));
                }
                // A skin put over theirs, which hardly any has.
                if r.take(4)? != [0; 4] {
                    return None;
                }
                Tag::Compound(out)
            }
            Entity => {
                let kind = crate::mobs::entity_name_of(r.var()?)?;
                let Tag::Compound(mut fields) = r.nbt()? else { return None };
                fields.push(("id".to_owned(), Tag::String(format!("minecraft:{kind}"))));
                Tag::Compound(fields)
            }
            Place => {
                let (x, y, z) = titan_protocol::packets::play::unpack_position(i64::from_be_bytes(r.take(8)?.try_into().ok()?));
                Tag::IntArray(vec![x, y, z])
            }
        })
    }

    /// Writes the bytes from NBT.
    fn write(&self, tag: &Tag, out: &mut Vec<u8>) -> Option<()> {
        match self {
            Unit => {}
            Var | Small => put_var(out, whole(tag)?),
            Int => out.extend_from_slice(&whole(tag)?.to_be_bytes()),
            Bool => out.push(flag(tag)?),
            Float => out.extend_from_slice(&(crate::script::snbt::number(tag)? as f32).to_be_bytes()),
            Double => out.extend_from_slice(&crate::script::snbt::number(tag)?.to_be_bytes()),
            Str => put_str(out, tag.as_str()?),
            Nbt => out.extend(crate::nbt::write_network(tag)),
            Name(list) => put_var(out, index(list(), tag.as_str()?)?),
            Coded(list) => put_var(out, list.iter().find(|w| Some(w.0) == tag.as_str())?.1),
            Word(list) => put_var(out, list.iter().position(|w| Some(*w) == tag.as_str())? as i32),
            Holder(list) => put_var(out, place_of(list, tag.as_str()?)? + 1),
            List(of) => {
                // (An array of numbers does as well.)
                if !matches!(tag, Tag::List(_) | Tag::IntArray(_) | Tag::ByteArray(_) | Tag::LongArray(_)) {
                    return None;
                }
                let all = crate::script::snbt::entries(tag);
                put_var(out, all.len() as i32);
                for t in &all {
                    of.write(t, out)?;
                }
            }
            Levels => {
                let Tag::Compound(all) = tag else { return None };
                // (Before 1.21.5 the list was a level further in.)
                let all = if let Some(Tag::Compound(inner)) = tag.get("levels") { inner } else { all };
                let known: Vec<(i32, i32)> = all.iter().filter_map(|(n, l)| Some((place_of("enchantment", n)?, whole(l)?))).collect();
                put_var(out, known.len() as i32);
                for (id, level) in known {
                    put_var(out, id);
                    put_var(out, level);
                }
            }
            Words => {
                let Tag::Compound(all) = tag else { return None };
                put_var(out, all.len() as i32);
                for (k, v) in all {
                    put_str(out, k);
                    put_str(out, v.as_str()?);
                }
            }
            Filtered(of) => {
                let raw = if matches!(tag, Tag::Compound(_)) { tag.get("raw") } else { None };
                of.write(raw.unwrap_or(tag), out)?;
                match raw.and_then(|_| tag.get("filtered")) {
                    Some(tame) => {
                        out.push(1);
                        of.write(tame, out)?;
                    }
                    None => out.push(0),
                }
            }
            Item => write_item(tag, out)?,
            Slots => {
                let Tag::List(all) = tag else { return None };
                let slot = |t: &Tag| t.get("slot").and_then(whole).and_then(|s| usize::try_from(s).ok()).filter(|s| *s < 256);
                let n = all.iter().filter_map(slot).max().map_or(0, |m| m + 1);
                put_var(out, n as i32);
                for i in 0..n {
                    match all.iter().find(|t| slot(t) == Some(i)).and_then(|t| t.get("item")) {
                        Some(item) => {
                            out.push(1);
                            write_item(item, out)?;
                        }
                        None => out.push(0),
                    }
                }
            }
            Fields(fields) => {
                // A potion by its name alone, say.
                let short;
                let tag = if let (Tag::String(_), [Field(first, ..), ..]) = (tag, fields) {
                    short = Tag::Compound(vec![((*first).to_owned(), tag.clone())]);
                    &short
                } else {
                    tag
                };
                for Field(name, of, missing) in *fields {
                    match (tag.get(name), missing) {
                        (Some(v), Marked) => {
                            out.push(1);
                            of.write(v, out)?;
                        }
                        (Some(v), _) => of.write(v, out)?,
                        (None, Never) => return None,
                        (None, Marked | Empty) => out.push(0),
                        // An effect's icon shows as its particles do.
                        (None, Usual(_)) if *name == "show_icon" => out.push(tag.get("show_particles").and_then(flag).unwrap_or(1)),
                        (None, Usual(usual)) => put_var(out, *usual),
                    }
                }
            }
            Profile => {
                let short;
                let tag = if let Tag::String(name) = tag {
                    short = crate::nbt::compound([("name", Tag::String(name.clone()))]);
                    &short
                } else {
                    tag
                };
                let name = tag.get("name").and_then(Tag::as_str);
                let id = match tag.get("id") {
                    Some(Tag::IntArray(i)) if i.len() == 4 => Some(i),
                    _ => None,
                };
                let put_id = |out: &mut Vec<u8>, id: &[i32]| id.iter().for_each(|i| out.extend_from_slice(&i.to_be_bytes()));
                if let (Some(name), Some(id)) = (name, id) {
                    out.push(1);
                    put_id(out, id);
                    put_str(out, name);
                } else {
                    out.push(0);
                    out.push(u8::from(name.is_some()));
                    if let Some(name) = name {
                        put_str(out, name);
                    }
                    out.push(u8::from(id.is_some()));
                    if let Some(id) = id {
                        put_id(out, id);
                    }
                }
                let list = tag.get("properties").and_then(Tag::as_list).unwrap_or(&[]);
                put_var(out, list.len() as i32);
                for p in list {
                    put_str(out, p.get("name")?.as_str()?);
                    put_str(out, p.get("value")?.as_str()?);
                    let signed = p.get("signature").and_then(Tag::as_str);
                    out.push(u8::from(signed.is_some()));
                    if let Some(s) = signed {
                        put_str(out, s);
                    }
                }
                out.extend_from_slice(&[0; 4]);
            }
            Entity => {
                let Tag::Compound(fields) = tag else { return None };
                put_var(out, crate::mobs::entity_type_of(tag.get("id")?.as_str()?.trim_start_matches("minecraft:"))?);
                Nbt.write(&Tag::Compound(fields.iter().filter(|(k, _)| k != "id").cloned().collect()), out)?;
            }
            Place => {
                let at = crate::script::snbt::entries(tag);
                let [x, y, z] = &at[..] else { return None };
                out.extend_from_slice(&titan_protocol::packets::play::pack_position(whole(x)?, whole(y)?, whole(z)?).to_be_bytes());
            }
        }
        Some(())
    }
}

/// An item within another: what it is, how many, and its data.
fn read_item(r: &mut In<'_>) -> Option<Tag> {
    let name = crate::drops::item_name(r.var()?)?;
    let count = r.var()?;
    let (data, whole) = read_patch(r);
    whole?;
    let mut fields = vec![("id".to_owned(), Tag::String(format!("minecraft:{name}")))];
    if count != 1 {
        fields.push(("count".to_owned(), Tag::Int(count)));
    }
    if !data.is_empty() {
        fields.push(("components".to_owned(), Tag::Compound(data)));
    }
    Some(Tag::Compound(fields))
}

fn write_item(tag: &Tag, out: &mut Vec<u8>) -> Option<()> {
    let name = tag.as_str().or_else(|| tag.get("id").and_then(Tag::as_str))?;
    put_var(out, crate::drops::item_named(name.trim_start_matches("minecraft:"))?);
    put_var(out, tag.get("count").and_then(whole).unwrap_or(1).max(1));
    out.extend(from_nbt(tag.get("components")));
    Some(())
}

/// The data at the start of the bytes as NBT; the second says whether all of it was known.
fn read_patch(r: &mut In<'_>) -> (Vec<(String, Tag)>, Option<()>) {
    let mut out = Vec::new();
    let done = (|| {
        let (added, removed) = (r.count()?, r.count()?);
        for _ in 0..added {
            let name = names().get(usize::try_from(r.var()?).ok()?)?;
            let value = shape(name)?.read(r)?;
            out.push((format!("minecraft:{name}"), value));
        }
        for _ in 0..removed {
            let name = names().get(usize::try_from(r.var()?).ok()?)?;
            out.push((format!("!minecraft:{name}"), Tag::Compound(Vec::new())));
        }
        Some(())
    })();
    (out, done)
}

/// A stack's data as NBT: what of it Titan knows.
pub fn to_nbt(data: &[u8]) -> Vec<(String, Tag)> {
    read_patch(&mut In { bytes: data, at: 0 }).0
}

/// A stack's data from NBT, what Titan does not know left out.
pub fn from_nbt(components: Option<&Tag>) -> Vec<u8> {
    let (mut added, mut removed) = (Vec::new(), Vec::new());
    if let Some(Tag::Compound(all)) = components {
        for (key, value) in all {
            let (gone, name) = key.strip_prefix('!').map_or((false, key.as_str()), |k| (true, k));
            let Some(kind) = names().iter().position(|n| *n == name.trim_start_matches("minecraft:")) else { continue };
            if gone {
                removed.push(kind);
                continue;
            }
            let mut raw = Vec::new();
            if shape(names()[kind]).and_then(|s| s.write(value, &mut raw)).is_some() {
                added.push((kind, raw));
            }
        }
    }
    let mut out = Vec::new();
    put_var(&mut out, added.len() as i32);
    put_var(&mut out, removed.len() as i32);
    for (kind, raw) in added {
        put_var(&mut out, kind as i32);
        out.extend(raw);
    }
    for kind in removed {
        put_var(&mut out, kind as i32);
    }
    out
}

/// The data a stack has other than its kind of item always does: what is added, and what is taken away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Patch {
    pub added: Vec<(u32, Vec<u8>)>,
    pub removed: Vec<u32>,
}

impl Patch {
    /// `None` if there is something in it Titan does not know.
    pub fn of(data: &[u8]) -> Option<Self> {
        let mut out = Self::default();
        if data.is_empty() {
            return Some(out);
        }
        let mut r = In { bytes: data, at: 0 };
        let (added, removed) = (r.count()?, r.count()?);
        for _ in 0..added {
            let kind = r.var()? as u32;
            let start = r.at;
            r.at += length(kind, data.get(start..)?)?;
            out.added.push((kind, data.get(start..r.at)?.to_vec()));
        }
        for _ in 0..removed {
            out.removed.push(r.var()? as u32);
        }
        (r.at == data.len()).then_some(out)
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    pub fn has(&self, kind: u32) -> bool {
        self.added.iter().any(|a| a.0 == kind)
    }

    pub fn set(&mut self, kind: u32, value: Vec<u8>) {
        self.removed.retain(|k| *k != kind);
        match self.added.iter_mut().find(|a| a.0 == kind) {
            Some(a) => a.1 = value,
            None => self.added.push((kind, value)),
        }
    }

    pub fn take(&mut self, kind: u32) -> Option<Vec<u8>> {
        let i = self.added.iter().position(|a| a.0 == kind)?;
        Some(self.added.remove(i).1)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_var(&mut out, self.added.len() as i32);
        put_var(&mut out, self.removed.len() as i32);
        for (kind, value) in &self.added {
            put_var(&mut out, *kind as i32);
            out.extend_from_slice(value);
        }
        self.removed.iter().for_each(|k| put_var(&mut out, *k as i32));
        out
    }
}

/// The number of a kind of data.
fn number_of(name: &str) -> Option<u32> {
    names().iter().position(|n| *n == name).map(|i| i as u32)
}

/// What a crossbow is loaded with, each with whether it is really there (rather than made by
/// an enchantment), and the crossbow without them.
pub fn charged(bow: &crate::menu::Stack) -> (Vec<(crate::menu::Stack, bool)>, crate::menu::Stack) {
    let nothing = || (Vec::new(), bow.clone());
    let (Some(mut patch), Some(kind), Some(ghost)) = (Patch::of(&bow.data), number_of("charged_projectiles"), number_of("intangible_projectile")) else { return nothing() };
    let Some(bytes) = patch.take(kind) else { return nothing() };
    let mut r = In { bytes: &bytes, at: 0 };
    let mut out = Vec::new();
    for _ in 0..r.count().unwrap_or(0) {
        let (Some(item), Some(count)) = (r.var(), r.var()) else { break };
        let Some(long) = patch_length(&bytes[r.at..]) else { break };
        let data = bytes[r.at..r.at + long].to_vec();
        r.at += long;
        let mut own = Patch::of(&data).unwrap_or_default();
        let real = own.take(ghost).is_none();
        out.push((crate::menu::Stack { item, count, data: own.to_bytes() }, real));
    }
    (out, crate::menu::Stack { data: patch.to_bytes(), ..bow.clone() })
}

/// A crossbow loaded with these.
pub fn charge(bow: &crate::menu::Stack, with: &[(crate::menu::Stack, bool)]) -> crate::menu::Stack {
    let (Some(mut patch), Some(kind), Some(ghost)) = (Patch::of(&bow.data), number_of("charged_projectiles"), number_of("intangible_projectile")) else { return bow.clone() };
    let mut bytes = Vec::new();
    put_var(&mut bytes, with.len() as i32);
    for (stack, real) in with {
        put_var(&mut bytes, stack.item);
        put_var(&mut bytes, stack.count);
        let mut own = Patch::of(&stack.data).unwrap_or_default();
        if !real {
            own.set(ghost, Vec::new());
        }
        bytes.extend(own.to_bytes());
    }
    patch.set(kind, bytes);
    crate::menu::Stack { data: patch.to_bytes(), ..bow.clone() }
}

/// How long a rocket's fuse is (the number `Flight` has), and how many stars it carries.
pub fn fireworks(rocket: &crate::menu::Stack) -> (i32, i32) {
    let bytes = Patch::of(&rocket.data).zip(number_of("fireworks")).and_then(|(mut p, kind)| p.take(kind));
    let Some(bytes) = bytes else { return (1, 0) };
    let mut r = In { bytes: &bytes, at: 0 };
    (r.var().unwrap_or(1), r.var().unwrap_or(0))
}

/// How many bytes a value of a kind of data takes, if Titan knows it.
pub fn length(kind: u32, bytes: &[u8]) -> Option<usize> {
    let mut r = In { bytes, at: 0 };
    let name = *names().get(kind as usize)?;
    // (Only on a map just made, until it is taken: it is never saved, so it has no shape.)
    if name == "map_post_processing" {
        r.var()?;
        return Some(r.at);
    }
    shape(name)?.read(&mut r)?;
    Some(r.at)
}

/// How many bytes all of a stack's data at the start of `bytes` takes, if Titan knows it.
pub fn patch_length(bytes: &[u8]) -> Option<usize> {
    let mut r = In { bytes, at: 0 };
    read_patch(&mut r).1?;
    Some(r.at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::snbt;

    /// Fields in any order are the same.
    fn sorted(tag: &Tag) -> Tag {
        match tag {
            Tag::Compound(f) => {
                let mut f: Vec<(String, Tag)> = f.iter().map(|(k, v)| (k.clone(), sorted(v))).collect();
                f.sort_by(|a, b| a.0.cmp(&b.0));
                Tag::Compound(f)
            }
            Tag::List(l) => Tag::List(l.iter().map(sorted).collect()),
            t => t.clone(),
        }
    }

    #[test]
    fn item_data_is_written_both_ways_as_the_game_writes_it() {
        let mut unknown = 0;
        for line in include_str!("../tests/item_data.txt").lines() {
            let (hex, saved) = line.split_once(' ').unwrap();
            let raw: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let saved = snbt::parse(saved).unwrap();
            let want = saved.get("components").unwrap();
            // Two the game has that Titan passes over: bees in a nest, and a block's own data.
            if want.get("minecraft:bees").is_some() || want.get("minecraft:block_entity_data").is_some() {
                unknown += 1;
                continue;
            }
            let stack = crate::menu::Stack::from_raw(&raw);
            assert_eq!(snbt::print(&sorted(&Tag::Compound(to_nbt(&stack.data)))), snbt::print(&sorted(want)), "read from {hex}");
            assert_eq!(patch_length(&stack.data), Some(stack.data.len()), "all of {hex}");
            // Written from the NBT it reads the same (the order of the kinds does not matter).
            let again = from_nbt(Some(want));
            assert_eq!(again.len(), stack.data.len(), "{line}");
            assert_eq!(snbt::print(&sorted(&Tag::Compound(to_nbt(&again)))), snbt::print(&sorted(want)), "written for {hex}");
            // And over a save without Titan's own copy.
            let Some(Tag::Compound(mut tag)) = crate::playerdata::item_tag(0, &raw) else { panic!("{hex}") };
            tag.retain(|(k, _)| k != "titan_stack");
            let back = crate::playerdata::item_from_tag(&Tag::Compound(tag)).unwrap();
            assert_eq!(back.len(), raw.len(), "{line}");
        }
        assert_eq!(unknown, 2);
    }

    #[test]
    fn broken_data_is_refused() {
        for hex in ["", "01", "0100", "010036", "0100ff7f", "01000bffffffff07", "0100360163"] {
            let raw: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            assert_eq!(patch_length(&raw), None, "{hex}");
        }
    }
}
