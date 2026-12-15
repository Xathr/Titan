//! Everything else 26.4 → 26.3: particles, sounds, explosions, screens, commands, recipes,
//! advancements.

use std::cell::Cell;

use super::data_26_3 as d;
use super::items::{Items, Reg};
use crate::proto::buf::{DecodeError, Reader, Result, Writer};

fn err(msg: &str) -> DecodeError {
    DecodeError::Other(msg.to_string())
}

/// 26.4's jukebox screen (26.3 has none: it is shown as a chest).
const JUKEBOX_MENU: i32 = 8;

#[derive(Default)]
pub struct Misc {
    /// Container id of the open jukebox screen, if any: its data slots mean nothing to 26.3.
    jukebox: Cell<i32>,
}

impl Misc {
    pub fn new() -> Self {
        Self { jukebox: Cell::new(-1) }
    }

    // ---- particles -------------------------------------------------------------------------

    /// One particle (id + data).
    pub fn particle(&self, items: &Items, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let id = r.varint()?;
        let name = d::NEW_PARTICLE_NAMES.get(id as usize).copied().unwrap_or("");
        w.varint(items.particle(id));
        match name {
            "block" | "block_marker" | "falling_dust" | "dust_pillar" | "block_crumble" => {
                w.varint(items.block_state(r.varint()?));
            }
            "item" => items.item_template(r, w)?,
            "dust" => Items::copy_bytes(r, w, 8)?,
            "dust_color_transition" => Items::copy_bytes(r, w, 12)?,
            "vibration" => {
                let source = Items::copy_varint(r, w)?;
                match source {
                    0 => Items::copy_bytes(r, w, 8)?,
                    1 => {
                        Items::copy_varint(r, w)?;
                        Items::copy_bytes(r, w, 4)?;
                    }
                    _ => return Err(err("unknown vibration source")),
                }
                Items::copy_varint(r, w)?;
            }
            "sculk_charge" | "dragon_breath" => Items::copy_bytes(r, w, 4)?,
            "shriek" => {
                Items::copy_varint(r, w)?;
            }
            "entity_effect" | "tinted_leaves" | "flash" | "geyser" | "geyser_plume" => Items::copy_bytes(r, w, 4)?,
            "effect" | "instant_effect" | "geyser_base" | "geyser_poof" => Items::copy_bytes(r, w, 8)?,
            "trail" => {
                Items::copy_bytes(r, w, 28)?;
                Items::copy_varint(r, w)?;
            }
            // 26.4 gave these a size; 26.3 has none
            "current_down" | "bubble_column_up" => {
                r.f32()?;
            }
            _ => {}
        }
        Ok(())
    }

    /// LEVEL_PARTICLES: the particle comes first; the rest is the same in both.
    pub fn level_particles(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        self.particle(items, &mut r, &mut w)?;
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    // ---- sounds ----------------------------------------------------------------------------

    pub fn sound(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        items.sound_event(&mut r, &mut w)?;
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// EXPLODE: 26.4 sends the player's knockback as its own packet, and may leave out the
    /// explosion's particle and sound, which 26.3 always has (an invisible and a silent one
    /// stand in), with a flag at the end saying whether to play the sound.
    pub fn explode(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len() + 32);
        w.raw(r.bytes(24)?); // centre
        w.raw(r.bytes(8)?); // power, block count
        w.bool(false); // knockback: now its own packet
        if r.bool()? {
            self.particle(items, &mut r, &mut w)?;
        } else {
            Self::air_particle(&mut w);
        }
        let sound = r.bool()?;
        if sound {
            items.sound_event(&mut r, &mut w)?;
        } else {
            Self::silent_sound(&mut w);
        }
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            self.particle(items, &mut r, &mut w)?;
            w.raw(r.bytes(8)?); // scaling, speed
            Items::copy_varint(&mut r, &mut w)?; // weight
        }
        w.bool(sound);
        Ok(w.into_inner())
    }

    /// ADD_ENTITY_MOTION (26.4 only) for the player itself: a push, which 26.3 is given as the
    /// knockback of an explosion too far away to see or hear.
    pub fn knockback(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        r.varint()?; // entity
        let (x, y, z) = Self::low_precision_vector(&mut r)?;
        let mut w = Writer::new();
        w.f64(0.0).f64(20_000.0).f64(0.0); // centre, out of sight
        w.f32(0.0).i32(0); // power, block count
        w.bool(true).f64(x).f64(y).f64(z);
        Self::air_particle(&mut w);
        Self::silent_sound(&mut w);
        w.varint(0); // block particles
        w.bool(false); // play sound
        Ok(w.into_inner())
    }

    /// The entity a 26.4 ADD_ENTITY_MOTION is for.
    pub fn knockback_entity(payload: &[u8]) -> Result<i32> {
        Reader::new(payload).varint()
    }

    /// A low-precision vector (1.21.9+), as velocity in blocks per tick.
    fn low_precision_vector(r: &mut Reader) -> Result<(f64, f64, f64)> {
        let first = r.u8()?;
        if first == 0 {
            return Ok((0.0, 0.0, 0.0));
        }
        let rest = r.bytes(5)?;
        let packed = u64::from(first) | u64::from(rest[0]) << 8 | u64::from(u32::from_be_bytes([rest[1], rest[2], rest[3], rest[4]])) << 16;
        let mut scale = packed & 3;
        if packed & 4 != 0 {
            scale |= (r.varint()? as u32 as u64) << 2;
        }
        let unpack = |shift: u32| ((packed >> shift & 0x7fff) as f64).min(32766.0) * 2.0 / 32766.0 - 1.0;
        let scale = scale as f64;
        Ok((unpack(3) * scale, unpack(18) * scale, unpack(33) * scale))
    }

    /// A block particle of air: nothing to see.
    fn air_particle(w: &mut Writer) {
        let block = d::OLD_PARTICLE_NAMES.iter().position(|n| *n == "block").unwrap_or(0) as i32;
        w.varint(block).varint(0);
    }

    /// The sound that plays nothing.
    fn silent_sound(w: &mut Writer) {
        w.varint(0).string("minecraft:intentionally_empty").bool(false);
    }

    // ---- containers ------------------------------------------------------------------------

    /// OPEN_SCREEN: the screen's kind renumbered (a jukebox shows as a chest).
    pub fn open_screen(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let container = Items::copy_varint(&mut r, &mut w)?;
        let menu = r.varint()?;
        self.jukebox.set(if menu == JUKEBOX_MENU { container } else { -1 });
        w.varint(usize::try_from(menu).ok().and_then(|m| d::MENUS.get(m)).map_or(menu, |m| *m as i32));
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// CONTAINER_SET_DATA: `None` for a jukebox screen's data.
    pub fn container_set_data(&self, payload: &[u8]) -> Result<Option<Vec<u8>>> {
        let container = Reader::new(payload).varint()?;
        Ok((container != self.jukebox.get()).then(|| payload.to_vec()))
    }
    pub fn container_set_content(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        w.varint(r.varint()?);
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            items.item_stack(&mut r, &mut w)?;
        }
        items.item_stack(&mut r, &mut w)?; // carried
        Ok(w.into_inner())
    }

    pub fn container_set_slot(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        w.varint(r.varint()?);
        w.i16(r.i16()?);
        items.item_stack(&mut r, &mut w)?;
        Ok(w.into_inner())
    }

    pub fn single_item(&self, items: &Items, payload: &[u8], leading_varints: usize) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        for _ in 0..leading_varints {
            w.varint(r.varint()?);
        }
        items.item_stack(&mut r, &mut w)?;
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    pub fn merchant_offers(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            items.item_cost(&mut r, &mut w)?;
            items.item_stack(&mut r, &mut w)?;
            items.opt_item_cost(&mut r, &mut w)?;
            w.raw(r.bytes(1 + 4 + 4 + 4 + 4 + 4 + 4)?); // disabled, uses, max uses, xp, special price, multiplier, demand
        }
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    /// Serverbound SET_CREATIVE_MODE_SLOT: i16 slot + full stack (26.2 → 26.3).
    pub fn set_creative_slot(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.i16(r.i16()?);
        items.length_prefixed_stack(&mut r, &mut w)?;
        Ok(w.into_inner())
    }

    /// Serverbound CONTAINER_CLICK with hashed stacks (26.2 → 26.3).
    pub fn container_click(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?); // container
        w.varint(r.varint()?); // state
        w.i16(r.i16()?); // slot
        w.i8(r.i8()?); // button
        w.varint(r.varint()?); // mode
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            w.i16(r.i16()?);
            items.hashed_stack(&mut r, &mut w)?;
        }
        items.hashed_stack(&mut r, &mut w)?;
        Ok(w.into_inner())
    }

    // ---- commands --------------------------------------------------------------------------

    /// COMMANDS: 26.4 renamed and split several argument types and changed how a few are set
    /// up; suggestions are named by number where 26.3 names them by identifier.
    pub fn commands(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            let flags = r.u8()?;
            w.u8(flags);
            let children = r.list(|r| r.varint())?;
            w.varint(children.len() as i32);
            for c in children {
                w.varint(c);
            }
            if flags & 0x08 != 0 {
                w.varint(r.varint()?);
            }
            let node_type = flags & 0x03;
            if node_type == 1 || node_type == 2 {
                w.string(r.string()?);
            }
            if node_type == 2 {
                let parser = r.varint()?;
                let name = d::NEW_ARGUMENT_TYPE_NAMES.get(parser as usize).copied().ok_or_else(|| err(&format!("unknown argument type {parser}")))?;
                Self::argument(name, &mut r, &mut w)?;
            }
            if flags & 0x10 != 0 {
                let kind = r.varint()?;
                if kind == 4 {
                    r.list(|r| r.string().map(|_| ()))?; // fixed suggestions: asked of the server instead
                }
                w.string(match kind {
                    1 => "minecraft:available_sounds",
                    2 => "minecraft:summonable_entities",
                    3 => "minecraft:post_effects",
                    _ => "minecraft:ask_server",
                });
            }
        }
        w.varint(r.varint()?); // root index
        Ok(w.into_inner())
    }

    fn old_argument(name: &str) -> i32 {
        d::OLD_ARGUMENT_TYPE_NAMES.iter().position(|n| *n == name).map_or(0, |p| p as i32)
    }

    /// One argument node's type and settings, as 26.3 has them.
    fn argument(name: &str, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let bounds = |r: &mut Reader, w: &mut Writer, size: usize| -> Result<()> {
            let flags = r.u8()?;
            w.u8(flags);
            for bit in [1, 2] {
                if flags & bit != 0 {
                    w.raw(r.bytes(size)?);
                }
            }
            Ok(())
        };
        match name {
            "integer" | "float" | "double" | "long" | "bool" => {
                w.varint(Self::old_argument(&format!("brigadier:{name}")));
                match name {
                    "integer" | "float" => bounds(r, w, 4)?,
                    "double" | "long" => bounds(r, w, 8)?,
                    _ => {}
                }
            }
            // one string type with a setting in 26.3
            "word" | "quoted_string" | "greedy_string" => {
                w.varint(Self::old_argument("brigadier:string"));
                w.varint(match name {
                    "word" => 0,
                    "quoted_string" => 1,
                    _ => 2,
                });
            }
            "pattern" => {
                r.string()?; // the pattern
                Items::copy_opt_nbt(r, &mut Writer::new())?; // its error message
                w.varint(Self::old_argument("brigadier:string")).varint(1);
            }
            "time" => {
                // 26.3: just the least
                let flags = r.u8()?;
                let least = if flags & 1 != 0 { r.i32()? } else { i32::MIN };
                if flags & 2 != 0 {
                    r.i32()?;
                }
                w.varint(Self::old_argument("time")).i32(least);
            }
            "vec2" | "vec3" => {
                r.bool()?; // centre on the block
                w.varint(Self::old_argument(name));
            }
            "loot_table" | "loot_predicate" | "loot_modifier" | "context_float_provider" | "context_int_provider" | "slot_source" => {
                r.varint()?; // which context it is read in
                w.varint(Self::old_argument(name));
            }
            "resource" | "resource_or_tag" => {
                w.varint(Self::old_argument(&format!("{name}_key")));
                w.string(r.string()?); // registry
            }
            "resource_selector" => {
                w.varint(Self::old_argument(name));
                w.string(r.string()?);
            }
            "entity" | "score_holder" => {
                w.varint(Self::old_argument(name));
                w.u8(r.u8()?);
            }
            other => {
                w.varint(Self::old_argument(other));
            }
        }
        Ok(())
    }

    // ---- recipes ---------------------------------------------------------------------------

    fn slot_display(&self, items: &Items, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let ty = r.varint()?;
        let name = d::NEW_SLOT_DISPLAY_NAMES.get(ty as usize).copied().unwrap_or("");
        match name {
            "tag" => {
                w.varint(ty);
                items.holder_set(r, w, Reg::Item)?;
                return Ok(());
            }
            _ => {
                w.varint(ty);
            }
        }
        match name {
            "empty" | "any_fuel" => {}
            "with_any_potion" => self.slot_display(items, r, w)?,
            "only_with_component" => {
                self.slot_display(items, r, w)?;
                let c = r.varint()?;
                w.varint(items.component_type(c).unwrap_or(0));
            }
            "item" => {
                w.varint(items.item(r.varint()?));
            }
            "item_stack" => items.item_template(r, w)?,
            "dyed" | "with_remainder" => {
                self.slot_display(items, r, w)?;
                self.slot_display(items, r, w)?;
            }
            "smithing_trim" => {
                self.slot_display(items, r, w)?; // base
                self.slot_display(items, r, w)?; // material
                // the pattern: a registry entry, or one written out (asset, description, decal)
                items.holder(r, w, Reg::Same, |_, r, w| {
                    Items::copy_string(r, w)?;
                    Items::copy_nbt(r, w)?;
                    Items::copy_bool(r, w)?;
                    Ok(())
                })?;
            }
            "composite" => {
                let n = Items::copy_varint(r, w)?;
                for _ in 0..n.max(0) {
                    self.slot_display(items, r, w)?;
                }
            }
            other => return Err(err(&format!("unknown slot display {other}"))),
        }
        Ok(())
    }

    fn recipe_display(&self, items: &Items, r: &mut Reader, w: &mut Writer) -> Result<()> {
        let ty = Items::copy_varint(r, w)?;
        let slots = match ty {
            0 => {
                let n = Items::copy_varint(r, w)?;
                for _ in 0..n.max(0) {
                    self.slot_display(items, r, w)?;
                }
                2
            }
            1 => {
                Items::copy_varint(r, w)?;
                Items::copy_varint(r, w)?;
                let n = Items::copy_varint(r, w)?;
                for _ in 0..n.max(0) {
                    self.slot_display(items, r, w)?;
                }
                2
            }
            2 => 4,
            3 => 3,
            4 => 5,
            other => return Err(err(&format!("unknown recipe display {other}"))),
        };
        for _ in 0..slots {
            self.slot_display(items, r, w)?;
        }
        if ty == 2 {
            Items::copy_varint(r, w)?; // duration
            Items::copy_bytes(r, w, 4)?; // experience
        }
        Ok(())
    }

    pub fn recipe_book_add(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            Items::copy_varint(&mut r, &mut w)?; // display id
            self.recipe_display(items, &mut r, &mut w)?;
            Items::copy_varint(&mut r, &mut w)?; // optional group
            Items::copy_varint(&mut r, &mut w)?; // category
            if Items::copy_bool(&mut r, &mut w)? {
                let m = Items::copy_varint(&mut r, &mut w)?;
                for _ in 0..m.max(0) {
                    items.holder_set(&mut r, &mut w, Reg::Item)?;
                }
            }
            w.u8(r.u8()?); // flags
        }
        w.raw(r.remaining());
        Ok(w.into_inner())
    }

    pub fn place_ghost_recipe(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.varint(r.varint()?);
        self.recipe_display(items, &mut r, &mut w)?;
        Ok(w.into_inner())
    }

    pub fn update_recipes(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            w.string(r.string()?);
            let ids = r.list(|r| r.varint())?;
            w.varint(ids.len() as i32);
            for id in ids {
                w.varint(items.item(id));
            }
        }
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            items.holder_set(&mut r, &mut w, Reg::Item)?;
            self.slot_display(items, &mut r, &mut w)?;
        }
        Ok(w.into_inner())
    }

    // ---- advancements ----------------------------------------------------------------------

    /// UPDATE_ADVANCEMENTS: the icon of each advancement shown in the tree is an item.
    pub fn update_advancements(&self, items: &Items, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::with_capacity(payload.len());
        w.bool(r.bool()?);
        let n = Items::copy_varint(&mut r, &mut w)?;
        for _ in 0..n.max(0) {
            w.string(r.string()?);
            Items::copy_opt_string(&mut r, &mut w)?;
            if Items::copy_bool(&mut r, &mut w)? {
                Items::copy_nbt(&mut r, &mut w)?; // title
                Items::copy_nbt(&mut r, &mut w)?; // description
                items.item_template(&mut r, &mut w)?; // icon
                Items::copy_varint(&mut r, &mut w)?; // frame
                let flags = r.i32()?;
                w.i32(flags);
                if flags & 1 != 0 {
                    w.string(r.string()?);
                }
            }
            let reqs = Items::copy_varint(&mut r, &mut w)?;
            for _ in 0..reqs.max(0) {
                let m = Items::copy_varint(&mut r, &mut w)?;
                for _ in 0..m.max(0) {
                    w.string(r.string()?);
                }
            }
            w.raw(r.bytes(1 + 8)?); // telemetry, position in the tree
        }
        w.raw(r.remaining()); // removed, progress
        Ok(w.into_inner())
    }

    /// TRANSFER: 26.4 adds properties to pass on; 26.3 takes the host and port only.
    pub fn transfer(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(payload);
        let mut w = Writer::new();
        w.string(r.string()?);
        w.varint(r.varint()?);
        Ok(w.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::items::Dir;

    fn argument(name: &str) -> i32 {
        d::NEW_ARGUMENT_TYPE_NAMES.iter().position(|n| *n == name).unwrap() as i32
    }

    #[test]
    fn an_explosion_gets_back_its_particle_sound_and_knockback_flag() {
        let items = Items::new(Dir::ToClient);
        let misc = Misc::new();
        // no particle, no sound, no block particles
        let mut w = Writer::new();
        w.f64(1.0).f64(2.0).f64(3.0).f32(4.0).i32(0).bool(false).bool(false).varint(0);
        let out = misc.explode(&items, &w.buf).unwrap();
        let mut want = Writer::new();
        want.f64(1.0).f64(2.0).f64(3.0).f32(4.0).i32(0).bool(false);
        Misc::air_particle(&mut want);
        Misc::silent_sound(&mut want);
        want.varint(0).bool(false);
        assert_eq!(out, want.buf);
    }

    #[test]
    fn a_push_on_the_player_becomes_an_explosions_knockback() {
        let misc = Misc::new();
        let mut w = Writer::new();
        w.varint(42).u8(0); // no movement
        assert_eq!(Misc::knockback_entity(&w.buf).unwrap(), 42);
        let out = misc.knockback(&w.buf).unwrap();
        let mut r = Reader::new(&out);
        assert_eq!((r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()), (0.0, 20_000.0, 0.0));
        assert_eq!((r.f32().unwrap(), r.i32().unwrap(), r.bool().unwrap()), (0.0, 0, true));
        assert_eq!((r.f64().unwrap(), r.f64().unwrap(), r.f64().unwrap()), (0.0, 0.0, 0.0));
        // a push upwards (scale 1, y at the top of its range)
        let packed: u64 = 1 | (16383 << 3) | (32766 << 18) | (16383 << 33);
        let mut w = Writer::new();
        w.u8(packed as u8).u8((packed >> 8) as u8).i32((packed >> 16) as u32 as i32);
        let (x, y, z) = Misc::low_precision_vector(&mut Reader::new(&w.buf)).unwrap();
        assert!(x.abs() < 0.001 && (y - 1.0).abs() < 0.001 && z.abs() < 0.001, "{x} {y} {z}");
    }

    #[test]
    fn a_jukebox_screen_is_a_chest_and_its_data_is_dropped() {
        let misc = Misc::new();
        let out = misc.open_screen(&[3, JUKEBOX_MENU as u8, 10, 0]).unwrap();
        assert_eq!(out, [3, d::MENUS[JUKEBOX_MENU as usize] as u8, 10, 0]);
        assert_eq!(misc.container_set_data(&[3, 0, 0, 0, 5]).unwrap(), None);
        assert!(misc.container_set_data(&[4, 0, 0, 0, 5]).unwrap().is_some());
    }

    #[test]
    fn command_arguments_take_their_26_3_form() {
        let misc = Misc::new();
        let old = |name: &str| Misc::old_argument(name);
        // root with five arguments: word, integer (min 1), time (min 0, max 5), vec3, resource
        let mut w = Writer::new();
        w.varint(6);
        w.u8(0).varint(5).varint(1).varint(2).varint(3).varint(4).varint(5);
        w.u8(2).varint(0).string("a").varint(argument("word"));
        w.u8(2 | 0x10).varint(0).string("b").varint(argument("integer")).u8(1).i32(1).varint(1);
        w.u8(2).varint(0).string("c").varint(argument("time")).u8(3).i32(0).i32(5);
        w.u8(2).varint(0).string("d").varint(argument("vec3")).bool(true);
        w.u8(2 | 0x10).varint(0).string("e").varint(argument("resource")).string("minecraft:item").varint(4).varint(1).string("x");
        w.varint(0);
        let mut want = Writer::new();
        want.varint(6);
        want.u8(0).varint(5).varint(1).varint(2).varint(3).varint(4).varint(5);
        want.u8(2).varint(0).string("a").varint(old("brigadier:string")).varint(0);
        want.u8(2 | 0x10).varint(0).string("b").varint(old("brigadier:integer")).u8(1).i32(1).string("minecraft:available_sounds");
        want.u8(2).varint(0).string("c").varint(old("time")).i32(0);
        want.u8(2).varint(0).string("d").varint(old("vec3"));
        want.u8(2 | 0x10).varint(0).string("e").varint(old("resource_key")).string("minecraft:item").string("minecraft:ask_server");
        want.varint(0);
        assert_eq!(misc.commands(&w.buf).unwrap(), want.buf);
    }

    #[test]
    fn a_transfer_keeps_host_and_port() {
        let misc = Misc::new();
        let mut w = Writer::new();
        w.string("play.example.net").varint(25565).varint(1).string("k").string("v");
        let mut want = Writer::new();
        want.string("play.example.net").varint(25565);
        assert_eq!(misc.transfer(&w.buf).unwrap(), want.buf);
    }
}
