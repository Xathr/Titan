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
    /// One of a registry, by its number.
    Entry(&'static str),
    /// Some of a registry: a tag of it, or those listed (NBT has one alone without the list).
    Set(&'static str),
    /// A sound of the game's, or one by its name with how far off it is heard.
    Sound,
    /// This many of something, not counted in the bytes.
    Lines(usize, &'static Shape),
    /// A list whose NBT leaves the list off around one alone.
    Compact(&'static Shape),
    /// A value, or the name of a provider of it.
    Given(&'static Shape),
    /// What eating something does: one of the kinds of that, then its fields.
    Consumed,
    /// What a block's property must be: a value, or no less and no more than two.
    Matches,
    /// What else a block must have, which Titan knows only where it is nothing.
    NoMore,
    /// NBT that NBT keeps written out as a command would.
    Written,
    /// A block entity's kind, then its NBT without that.
    BlockEntity,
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
    /// It is always written, and this where a command leaves it out.
    Always(&'static str),
    /// It has this value (as commands write it), which NBT leaves out.
    Else(&'static str),
}

use Missing::{Always, Else, Empty, Marked, Never, Usual};
use Shape::{Written, BlockEntity, Compact, Consumed, Entry, Given, Lines, Matches, NoMore, Set, Sound, Coded, Bool, Double, Entity, Fields, Filtered, Float, Holder, Int, Item, Levels, List, Name, Nbt, Place, Profile, Slots, Small, Str, Unit, Var, Word, Words};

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
const EFFECT: Shape = Fields(&[Field("id", Name(&effects), Never), Field("amplifier", Small, Usual(0)), Field("duration", Var, Usual(0)), Field("ambient", Bool, Usual(0)), Field("show_particles", Bool, Usual(1)), Field("show_icon", Bool, Always("1b")), Field("hidden_effect", Nbt, Marked)]);
const EXPLOSION: Shape = Fields(&[Field("shape", Word(&["small_ball", "large_ball", "star", "creeper", "burst"]), Never), Field("colors", List(&Int), Empty), Field("fade_colors", List(&Int), Empty), Field("has_trail", Bool, Usual(0)), Field("has_twinkle", Bool, Usual(0))]);
const SLOT_GROUPS: Shape = Word(&["any", "mainhand", "offhand", "hand", "feet", "legs", "chest", "head", "armor", "body", "saddle"]);

const EFFECTS: Shape = List(&EFFECT);
const DAMAGE: Shape = Set("damage_type");
const RULE: Shape = Fields(&[Field("blocks", Set("block"), Never), Field("speed", Float, Marked), Field("correct_for_drops", Bool, Marked)]);
const REACH: Shape = Fields(&[Field("max_duration_ticks", Var, Never), Field("min_speed", Float, Else("0.0f")), Field("min_relative_speed", Float, Else("0.0f"))]);
const REDUCTION: Shape = Fields(&[Field("horizontal_blocking_angle", Float, Else("90.0f")), Field("type", DAMAGE, Marked), Field("base", Float, Never), Field("factor", Float, Never)]);
const WEARS: Shape = Fields(&[Field("threshold", Float, Never), Field("base", Float, Never), Field("factor", Float, Never)]);
const SWING: Shape = Fields(&[Field("type", Word(&["none", "whack", "stab"]), Else("\"whack\"")), Field("duration", Var, Usual(6))]);
const BLOCKS: Shape = Fields(&[Field("blocks", Set("block"), Marked), Field("state", Matches, Marked), Field("nbt", Written, Marked), Field("components", NoMore, Empty)]);
const SIGN: Shape = Fields(&[Field("messages", Lines(4, &Nbt), Never), Field("filtered_messages", Lines(4, &Nbt), Marked), Field("color", COLOURS, Always("\"black\"")), Field("has_glowing_text", Bool, Always("0b"))]);

/// What each thing eating can do has to it.
fn consumed(kind: &str) -> Option<&'static Shape> {
    Some(match kind {
        "apply_effects" => &Fields(&[Field("effects", EFFECTS, Never), Field("probability", Float, Else("1.0f"))]),
        "remove_effects" => &Fields(&[Field("effects", Set("mob_effect"), Never)]),
        "clear_all_effects" => &Unit,
        "teleport_randomly" => &Fields(&[Field("diameter", Float, Else("16.0f")), Field("directional_particles", Bool, Usual(1))]),
        "play_sound" => &Fields(&[Field("sound", Sound, Never)]),
        _ => return None,
    })
}
const CONSUMED: [&str; 5] = ["apply_effects", "remove_effects", "clear_all_effects", "teleport_randomly", "play_sound"];

/// The name an entry of a registry has by its number, as NBT has it, and the other way.
fn entry(list: &str, id: i32) -> Option<String> {
    let at = usize::try_from(id).ok()?;
    let name = match list {
        "block" => blocks().get(at)?.clone(),
        "item" => crate::drops::item_name(id)?.to_owned(),
        "entity_type" => crate::mobs::entity_name_of(id)?.to_owned(),
        "mob_effect" => (*crate::effects::EFFECTS.get(at)?).to_owned(),
        "sound_event" => crate::sounds::name(id)?.to_owned(),
        "villager_type" => (*crate::trades::KINDS.get(at)?).to_owned(),
        _ => return listed(list, id),
    };
    Some(if name.contains(':') { name } else { format!("minecraft:{name}") })
}

fn entry_id(list: &str, name: &str) -> Option<i32> {
    let bare = name.trim_start_matches("minecraft:");
    match list {
        "block" => blocks().iter().position(|b| b == bare).map(|i| i as i32),
        "item" => crate::drops::item_named(bare),
        "entity_type" => crate::mobs::entity_type_of(bare),
        "mob_effect" => crate::effects::effect_id(bare).map(i32::from),
        "sound_event" => crate::sounds::id(bare),
        "villager_type" => crate::trades::KINDS.iter().position(|k| *k == bare).map(|i| i as i32),
        _ => place_of(list, name),
    }
}

/// Every block's name, by number.
fn blocks() -> &'static [String] {
    static LIST: OnceLock<Vec<String>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut all: Vec<(u32, &str)> = include_str!("../data/block_states.txt").lines().filter_map(|l| {
            let mut words = l.split(' ').skip(1);
            let name = words.next()?;
            Some((words.next()?.parse().ok()?, name))
        }).collect();
        all.sort_unstable();
        all.into_iter().map(|(_, name)| name.to_owned()).collect()
    })
}

/// How a kind of data is written, if Titan knows.
fn shape(kind: &str) -> Option<&'static Shape> {
    Some(match kind {
        "map_decorations" | "dispense_behavior" | "intangible_projectile" | "custom_data" | "container_loot" | "lock" | "recipes" | "debug_stick_state" | "bucket_entity_data" | "custom_name" | "item_name" => &Nbt,
        "max_stack_size" | "max_damage" | "damage" | "repair_cost" | "map_id" | "ominous_bottle_amplifier" => &Var,
        "waxed" | "unbreakable" | "glider" => &Unit,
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
        "cushion/color" | "base_color" | "dye" | "wolf/collar" | "cat/collar" | "sheep/color" | "shulker/color" => &COLOURS,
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
        "food" => &Fields(&[Field("nutrition", Var, Never), Field("saturation", Float, Never), Field("can_always_eat", Bool, Usual(0))]),
        "consumable" => &Fields(&[
            Field("consume_seconds", Float, Else("1.6f")),
            Field("animation", Word(&["none", "eat", "drink", "block", "bow", "trident", "crossbow", "spyglass", "toot_horn", "brush", "bundle", "spear"]), Else("\"eat\"")),
            Field("sound", Sound, Marked),
            Field("has_consume_particles", Bool, Usual(1)),
            Field("on_consume_effects", List(&Consumed), Empty),
        ]),
        "use_remainder" | "sulfur_cube_content" => &Item,
        "use_cooldown" => &Fields(&[Field("seconds", Float, Never), Field("cooldown_group", Str, Marked)]),
        "use_effects" => &Fields(&[Field("can_sprint", Bool, Usual(0)), Field("interact_vibrations", Bool, Usual(1)), Field("speed_multiplier", Float, Else("0.2f"))]),
        "tool" => &Fields(&[Field("rules", List(&RULE), Never), Field("default_mining_speed", Float, Else("1.0f")), Field("damage_per_block", Var, Usual(1)), Field("can_destroy_blocks_in_creative", Bool, Usual(1))]),
        "weapon" => &Fields(&[Field("item_damage_per_attack", Var, Usual(1)), Field("disable_blocking_for_seconds", Float, Else("0.0f"))]),
        "attack_range" => &Fields(&[
            Field("min_reach", Float, Else("0.0f")),
            Field("max_reach", Float, Else("3.0f")),
            Field("min_creative_reach", Float, Else("0.0f")),
            Field("max_creative_reach", Float, Else("5.0f")),
            Field("hitbox_margin", Float, Else("0.3f")),
            Field("mob_factor", Float, Else("1.0f")),
        ]),
        "equippable" => &Fields(&[
            Field("slot", Word(&["mainhand", "feet", "legs", "chest", "head", "offhand", "body", "saddle"]), Never),
            Field("equip_sound", Sound, Marked),
            Field("asset_id", Str, Marked),
            Field("camera_overlay", Str, Marked),
            Field("allowed_entities", Set("entity_type"), Marked),
            Field("dispensable", Bool, Usual(1)),
            Field("swappable", Bool, Usual(1)),
            Field("damage_on_hurt", Bool, Usual(1)),
            Field("equip_on_interact", Bool, Usual(0)),
            Field("can_be_sheared", Bool, Usual(0)),
            Field("shearing_sound", Sound, Marked),
        ]),
        "blocks_attacks" => &Fields(&[
            Field("block_delay_seconds", Float, Else("0.0f")),
            Field("disable_cooldown_scale", Float, Else("1.0f")),
            Field("damage_reductions", List(&REDUCTION), Else("[{base:0.0f,factor:1.0f}]")),
            Field("item_damage", WEARS, Else("{threshold:1.0f,base:0.0f,factor:1.0f}")),
            Field("bypassed_by", DAMAGE, Marked),
            Field("block_sound", Sound, Marked),
            Field("disabled_sound", Sound, Marked),
        ]),
        "piercing_weapon" => &Fields(&[Field("deals_knockback", Bool, Usual(1)), Field("dismounts", Bool, Usual(0)), Field("sound", Sound, Marked), Field("hit_sound", Sound, Marked)]),
        "kinetic_weapon" => &Fields(&[
            Field("contact_cooldown_ticks", Var, Usual(10)),
            Field("delay_ticks", Var, Usual(0)),
            Field("dismount_conditions", REACH, Marked),
            Field("knockback_conditions", REACH, Marked),
            Field("damage_conditions", REACH, Marked),
            Field("forward_movement", Float, Else("0.0f")),
            Field("damage_multiplier", Float, Else("1.0f")),
            Field("sound", Sound, Marked),
            Field("hit_sound", Sound, Marked),
        ]),
        "attack_animation" | "interact_animation" => &SWING,
        "death_protection" => &Fields(&[Field("death_effects", List(&Consumed), Empty)]),
        "damage_resistant" => &Fields(&[Field("types", DAMAGE, Never)]),
        "repairable" => &Fields(&[Field("items", Set("item"), Never)]),
        "enchantable" => &Fields(&[Field("value", Var, Never)]),
        "minimum_attack_charge" => &Float,
        "damage_type" => &Entry("damage_type"),
        "break_sound" => &Sound,
        "can_break" | "can_place_on" => &Compact(&BLOCKS),
        "compostable" => &Fields(&[Field("layers", Given(&Int), Never)]),
        "cooking_fuel" => &Fields(&[Field("burn_time", Given(&Int), Never), Field("speed_multiplier", Given(&Float), Never)]),
        "brewing_fuel" => &Fields(&[Field("uses", Given(&Int), Never), Field("speed_multiplier", Given(&Float), Never)]),
        "mob_visibility" => &Fields(&[Field("targeting_entity_types", Set("entity_type"), Never), Field("visibility", Float, Never)]),
        "villager_food" => &Fields(&[Field("nutrition", Var, Never)]),
        "jukebox_playable" => &Holder("jukebox_song"),
        "provides_trim_material" => &Holder("trim_material"),
        "provides_banner_patterns" => &Set("banner_pattern"),
        "provides_pottery_pattern" => &Entry("decorated_pot_pattern"),
        "block_transformer" => &Entry("block_transformer"),
        "painting/variant" => &Holder("painting_variant"),
        "sign_text_front" | "sign_text_back" => &SIGN,
        "bees" => &List(&Fields(&[Field("entity_data", Entity, Never), Field("ticks_in_hive", Var, Never), Field("min_ticks_in_hive", Var, Never)])),
        "block_entity_data" => &BlockEntity,
        "rabbit/variant" => &Coded(&[("brown", 0), ("white", 1), ("black", 2), ("white_splotched", 3), ("gold", 4), ("salt", 5), ("evil", 99)]),
        "villager/variant" => &Entry("villager_type"),
        "wolf/variant" => &Entry("wolf_variant"),
        "wolf/sound_variant" => &Entry("wolf_sound_variant"),
        "pig/variant" => &Entry("pig_variant"),
        "pig/sound_variant" => &Entry("pig_sound_variant"),
        "cow/variant" => &Entry("cow_variant"),
        "cow/sound_variant" => &Entry("cow_sound_variant"),
        "chicken/variant" => &Entry("chicken_variant"),
        "chicken/sound_variant" => &Entry("chicken_sound_variant"),
        "zombie_nautilus/variant" => &Entry("zombie_nautilus_variant"),
        "frog/variant" => &Entry("frog_variant"),
        "cat/variant" => &Entry("cat_variant"),
        "cat/sound_variant" => &Entry("cat_sound_variant"),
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
                        (Else(usual), v) => crate::script::snbt::parse(usual).ok().as_ref() == Some(v),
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
            Entry(list) => Tag::String(entry(list, r.var()?)?),
            Set(list) => {
                let n = usize::try_from(r.var()?).ok().filter(|n| *n <= r.bytes.len() - r.at + 1)?;
                if n == 0 {
                    return Some(Tag::String(format!("#{}", r.str()?)));
                }
                let mut all = (1..n).map(|_| Some(Tag::String(entry(list, r.var()?)?))).collect::<Option<Vec<_>>>()?;
                if all.len() == 1 { all.remove(0) } else { Tag::List(all) }
            }
            Sound => match r.var()? {
                0 => {
                    let mut own = vec![("sound_id".to_owned(), Tag::String(r.str()?))];
                    if r.byte()? != 0 {
                        own.push(("range".to_owned(), Float.read(r)?));
                    }
                    Tag::Compound(own)
                }
                n => Tag::String(entry("sound_event", n - 1)?),
            },
            Lines(n, of) => Tag::List((0..*n).map(|_| of.read(r)).collect::<Option<_>>()?),
            Compact(of) => {
                let n = r.count()?;
                let mut all = (0..n).map(|_| of.read(r)).collect::<Option<Vec<_>>>()?;
                if n == 1 { all.remove(0) } else { Tag::List(all) }
            }
            Given(of) => if r.byte()? != 0 { of.read(r)? } else { Tag::String(r.str()?) },
            Consumed => {
                let kind = *CONSUMED.get(usize::try_from(r.var()?).ok()?)?;
                let Tag::Compound(mut fields) = consumed(kind)?.read(r)? else { return None };
                fields.push(("type".to_owned(), Tag::String(format!("minecraft:{kind}"))));
                Tag::Compound(fields)
            }
            Matches => {
                let n = r.count()?;
                let mut all = Vec::new();
                for _ in 0..n {
                    let name = r.str()?;
                    let value = if r.byte()? != 0 {
                        Tag::String(r.str()?)
                    } else {
                        Fields(&[Field("min", Str, Marked), Field("max", Str, Marked)]).read(r)?
                    };
                    all.push((name, value));
                }
                Tag::Compound(all)
            }
            Written => Tag::String(crate::script::snbt::print(&r.nbt()?)),
            NoMore => {
                if r.take(2)? != [0, 0] {
                    return None;
                }
                Tag::List(Vec::new())
            }
            BlockEntity => {
                let kind = crate::blockentity::kind_name(usize::try_from(r.var()?).ok()?)?;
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
                        (None, Empty) if matches!(of, NoMore) => out.extend_from_slice(&[0, 0]),
                        (None, Marked | Empty) => out.push(0),
                        (None, Else(usual) | Always(usual)) => of.write(&crate::script::snbt::parse(usual).ok()?, out)?,
                        // An effect's icon shows as its particles do.
                        (None, _) if *name == "show_icon" => out.push(tag.get("show_particles").and_then(flag).unwrap_or(1)),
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
            Entry(list) => put_var(out, entry_id(list, tag.as_str()?)?),
            Set(list) => {
                if let Some(name) = tag.as_str().and_then(|s| s.strip_prefix('#')) {
                    out.push(0);
                    put_str(out, &if name.contains(':') { name.to_owned() } else { format!("minecraft:{name}") });
                    return Some(());
                }
                let one = [tag.clone()];
                let all = if let Tag::List(all) = tag { &all[..] } else { &one };
                let ids = all.iter().map(|t| entry_id(list, t.as_str()?)).collect::<Option<Vec<i32>>>()?;
                put_var(out, ids.len() as i32 + 1);
                ids.into_iter().for_each(|i| put_var(out, i));
            }
            Sound => {
                let name = tag.as_str();
                match name.and_then(|n| entry_id("sound_event", n)) {
                    Some(id) => put_var(out, id + 1),
                    None => {
                        out.push(0);
                        put_str(out, name.or_else(|| tag.get("sound_id")?.as_str())?);
                        let range = tag.get("range").filter(|_| name.is_none());
                        out.push(u8::from(range.is_some()));
                        if let Some(range) = range {
                            Float.write(range, out)?;
                        }
                    }
                }
            }
            Lines(n, of) => {
                let all = tag.as_list().filter(|l| l.len() == *n)?;
                for t in all {
                    of.write(t, out)?;
                }
            }
            Compact(of) => {
                let one = [tag.clone()];
                let all = if let Tag::List(all) = tag { &all[..] } else { &one };
                put_var(out, all.len() as i32);
                for t in all {
                    of.write(t, out)?;
                }
            }
            Given(of) => {
                out.push(u8::from(tag.as_str().is_none()));
                if tag.as_str().is_none() { of.write(tag, out)? } else { Str.write(tag, out)? }
            }
            Consumed => {
                let kind = tag.get("type")?.as_str()?.trim_start_matches("minecraft:");
                put_var(out, CONSUMED.iter().position(|k| *k == kind)? as i32);
                consumed(kind)?.write(tag, out)?;
            }
            Matches => {
                let Tag::Compound(all) = tag else { return None };
                put_var(out, all.len() as i32);
                for (name, value) in all {
                    put_str(out, name);
                    out.push(u8::from(value.as_str().is_some()));
                    if value.as_str().is_some() {
                        Str.write(value, out)?;
                    } else {
                        Fields(&[Field("min", Str, Marked), Field("max", Str, Marked)]).write(value, out)?;
                    }
                }
            }
            Written => match tag.as_str() {
                Some(text) => Nbt.write(&crate::script::snbt::parse(text).ok()?, out)?,
                None => Nbt.write(tag, out)?,
            },
            NoMore => return None,
            BlockEntity => {
                let Tag::Compound(fields) = tag else { return None };
                put_var(out, crate::blockentity::kind_number(tag.get("id")?.as_str()?.trim_start_matches("minecraft:"))? as i32);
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

/// A profile (`{name, id, properties}`, or only a name) as it is sent.
pub fn profile(tag: &Tag) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    Shape::Profile.write(tag, &mut out).map(|()| out)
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

/// What a stack's data has of one kind: `None` where it says nothing of it, `Some(None)` where
/// it has it taken away.
pub fn own(data: &[u8], what: &str) -> Option<Option<Tag>> {
    if data.is_empty() || data == [0, 0] {
        return None;
    }
    let kind = number_of(what)?;
    let mut r = In { bytes: data, at: 0 };
    let (added, removed) = (r.count()?, r.count()?);
    for _ in 0..added {
        let one = r.var()? as u32;
        if one == kind {
            return Some(shape(what)?.read(&mut r));
        }
        r.at += length(one, data.get(r.at..)?)?;
    }
    (0..removed).map_while(|_| r.var()).any(|k| k as u32 == kind).then_some(None)
}

/// What a stack has of its own of a component, and the stack without it.
pub fn without(stack: &crate::menu::Stack, what: &str) -> (Option<Tag>, crate::menu::Stack) {
    let Some(Some(had)) = own(&stack.data, what) else { return (None, stack.clone()) };
    let name = format!("minecraft:{what}");
    let left: Vec<(String, Tag)> = to_nbt(&stack.data).into_iter().filter(|(k, _)| *k != name).collect();
    (Some(had), crate::menu::Stack { data: from_nbt(Some(&Tag::Compound(left))), ..stack.clone() })
}

/// The number of a kind of data.
pub fn number_of(name: &str) -> Option<u32> {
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
        // (What first, then how many: the game's `ItemStackTemplate`, which is not how a whole stack goes.)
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
            // (The game has no short form for this one: it goes as a tag, an empty one.)
            own.set(ghost, vec![0x0A, 0x00]);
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
        for line in include_str!("../tests/item_data.txt").lines() {
            let (hex, saved) = line.split_once(' ').unwrap();
            let raw: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            let saved = snbt::parse(saved).unwrap();
            let want = saved.get("components").unwrap();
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
    }

    #[test]
    fn broken_data_is_refused() {
        for hex in ["", "01", "0100", "010036", "0100ff7f", "01000bffffffff07", "0100360163"] {
            let raw: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
            assert_eq!(patch_length(&raw), None, "{hex}");
        }
    }
}
