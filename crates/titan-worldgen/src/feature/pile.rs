//! Piles: the loose heaps of hay, melons, pumpkins, snow or ice that lie
//! about villages.

use serde_json::Value;

use super::{Ctx, MIN_Y, Region, Wg, bare, state_spec};
use crate::surface::{AIR, Palette};

enum Blocks {
    One(u16),
    /// A block lying any of the three ways: along y, z and x.
    AnyWay([u16; 3]),
    Weighted(Vec<(u16, i32)>, i32),
}

pub(super) struct Pile {
    blocks: Blocks,
}

pub(super) fn parse(config: &Value, palette: &mut Palette) -> Option<Pile> {
    let provider = &config["state_provider"];
    let id = |palette: &mut Palette, state: &Value| match state {
        Value::String(name) => Some(palette.id(bare(name))),
        state => Some(palette.id(&state_spec(state)?)),
    };
    let blocks = match provider.get("type").and_then(Value::as_str).map(bare) {
        None | Some("simple_state_provider") => Blocks::One(id(palette, provider.get("state").unwrap_or(provider))?),
        Some("rotated") if provider.get("direction").is_none() => {
            let spec = state_spec(&provider["state"])?;
            if !spec.contains("axis=y") {
                return None;
            }
            Blocks::AnyWay(["y", "z", "x"].map(|axis| palette.id(&spec.replace("axis=y", &format!("axis={axis}")))))
        }
        Some("weighted") => {
            let entries = provider["entries"].as_array()?.iter().map(|e| Some((id(palette, &e["data"])?, e["weight"].as_i64()? as i32))).collect::<Option<Vec<_>>>()?;
            let total = entries.iter().map(|e| e.1).sum();
            Blocks::Weighted(entries, total)
        }
        _ => return None,
    };
    Some(Pile { blocks })
}

pub(super) fn place(pile: &Pile, region: &mut Region, random: &mut Wg, origin: (i32, i32, i32), ctx: &Ctx) -> bool {
    if origin.1 < MIN_Y + 5 {
        return false;
    }
    let x_reach = 2 + random.next_int_bounded(2);
    let z_reach = 2 + random.next_int_bounded(2);
    for z in origin.2 - z_reach..=origin.2 + z_reach {
        for y in origin.1..=origin.1 + 1 {
            for x in origin.0 - x_reach..=origin.0 + x_reach {
                let (dx, dz) = (origin.0 - x, origin.2 - z);
                // Thick near the middle, with the odd block further out.
                let near = (dx * dx + dz * dz) as f32 <= random.next_float() * 10.0 - random.next_float() * 6.0;
                if !near && f64::from(random.next_float()) >= 0.031 {
                    continue;
                }
                if region.get(x, y, z) != AIR {
                    continue;
                }
                let below = region.get(x, y - 1, z);
                let holds = if ctx.name(below) == "dirt_path" { random.next_boolean() } else { ctx.sturdy(below) };
                if !holds {
                    continue;
                }
                let block = match &pile.blocks {
                    Blocks::One(id) => *id,
                    // One of the six directions; two for each way of lying.
                    Blocks::AnyWay(ways) => ways[(random.next_int_bounded(6) / 2) as usize],
                    Blocks::Weighted(entries, total) => {
                        let mut pick = random.next_int_bounded(*total);
                        entries.iter().find(|e| { pick -= e.1; pick < 0 }).map_or(entries[0].0, |e| e.0)
                    }
                };
                region.set(x, y, z, block);
            }
        }
    }
    true
}
