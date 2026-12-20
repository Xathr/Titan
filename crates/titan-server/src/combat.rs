//! Combat numbers, as the game has them: how hard each weapon hits and how
//! fast it recovers, how a hit made too soon is weakened, and how armour
//! takes the edge off.

/// The first word of an item name: its material.
fn material(name: &str) -> &str {
    name.split('_').next().unwrap_or("")
}

fn tier(name: &str, values: [f32; 7]) -> f32 {
    match material(name) {
        "wooden" => values[0],
        "stone" => values[1],
        "copper" => values[2],
        "iron" => values[3],
        "golden" => values[4],
        "diamond" => values[5],
        "netherite" => values[6],
        _ => 1.0,
    }
}

/// Damage of a fully charged hit with the item in hand (`None` is a bare hand).
pub fn attack_damage(item: Option<&str>) -> f32 {
    let Some(name) = item else { return 1.0 };
    if name.ends_with("_sword") {
        tier(name, [4.0, 5.0, 5.0, 6.0, 4.0, 7.0, 8.0])
    } else if name.ends_with("_axe") && !name.ends_with("pickaxe") {
        tier(name, [7.0, 9.0, 9.0, 9.0, 7.0, 9.0, 10.0])
    } else if name.ends_with("_pickaxe") {
        tier(name, [2.0, 3.0, 3.0, 4.0, 2.0, 5.0, 6.0])
    } else if name.ends_with("_shovel") {
        tier(name, [2.5, 3.5, 3.5, 4.5, 2.5, 5.5, 6.5])
    } else if name == "trident" {
        9.0
    } else if name == "mace" {
        6.0
    } else {
        1.0
    }
}

/// Damage of a hit with the item in hand by 1.8's rules, which counted the hand's one point
/// on top of the weapon's and made axes, pickaxes and shovels a little better than a hand.
pub fn old_attack_damage(item: Option<&str>) -> f32 {
    let Some(name) = item else { return 1.0 };
    // Wood, stone, copper, iron, gold, diamond, netherite (copper as stone, netherite one past diamond).
    if name.ends_with("_sword") {
        tier(name, [5.0, 6.0, 6.0, 7.0, 5.0, 8.0, 9.0])
    } else if name.ends_with("_axe") && !name.ends_with("pickaxe") {
        tier(name, [4.0, 5.0, 5.0, 6.0, 4.0, 7.0, 8.0])
    } else if name.ends_with("_pickaxe") {
        tier(name, [3.0, 4.0, 4.0, 5.0, 3.0, 6.0, 7.0])
    } else if name.ends_with("_shovel") {
        tier(name, [2.0, 3.0, 3.0, 4.0, 2.0, 5.0, 6.0])
    } else {
        attack_damage(item)
    }
}

/// Seconds until a swing is back at full strength.
pub fn attack_cooldown(item: Option<&str>) -> f32 {
    let Some(name) = item else { return 0.25 };
    let speed = if name.ends_with("_sword") {
        1.6
    } else if name.ends_with("_axe") && !name.ends_with("pickaxe") {
        tier(name, [0.8, 0.8, 0.8, 0.9, 1.0, 1.0, 1.0])
    } else if name.ends_with("_pickaxe") {
        1.2
    } else if name.ends_with("_shovel") {
        1.0
    } else if name.ends_with("_hoe") {
        tier(name, [1.0, 2.0, 2.0, 3.0, 1.0, 4.0, 4.0])
    } else if name == "trident" {
        1.1
    } else if name == "mace" {
        0.6
    } else {
        4.0
    };
    1.0 / speed
}

/// How much of its damage a hit keeps when made `since` seconds after the last one.
pub fn charge(since: f32, cooldown: f32) -> f32 {
    let progress = (since / cooldown).clamp(0.0, 1.0);
    0.2 + progress * progress * 0.8
}

/// Armour points and toughness of one piece, by its name.
fn piece(name: &str) -> (f32, f32) {
    let slot = if name.ends_with("_helmet") {
        0
    } else if name.ends_with("_chestplate") {
        1
    } else if name.ends_with("_leggings") {
        2
    } else if name.ends_with("_boots") {
        3
    } else {
        return (0.0, 0.0);
    };
    let (points, toughness): ([f32; 4], f32) = match material(name) {
        "leather" => ([1.0, 3.0, 2.0, 1.0], 0.0),
        "copper" => ([2.0, 4.0, 3.0, 1.0], 0.0),
        "chainmail" => ([2.0, 5.0, 4.0, 1.0], 0.0),
        "iron" => ([2.0, 6.0, 5.0, 2.0], 0.0),
        "golden" => ([2.0, 5.0, 3.0, 1.0], 0.0),
        "diamond" => ([3.0, 8.0, 6.0, 3.0], 2.0),
        "netherite" => ([3.0, 8.0, 6.0, 3.0], 3.0),
        "turtle" => ([2.0, 0.0, 0.0, 0.0], 0.0),
        _ => return (0.0, 0.0),
    };
    (points[slot], toughness)
}

/// Total armour points and toughness of what a player wears (item names).
pub fn armour<'a>(worn: impl Iterator<Item = &'a str>) -> (f32, f32) {
    worn.map(piece).fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1))
}

/// Damage left after armour, by the game's formula.
pub fn after_armour(damage: f32, points: f32, toughness: f32) -> f32 {
    let defence = (points - 4.0 * damage / (toughness + 8.0)).max(points / 5.0).clamp(0.0, 20.0);
    damage * (1.0 - defence / 25.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapons_hit_as_hard_and_recover_as_fast_as_in_the_game() {
        assert_eq!((attack_damage(None), attack_damage(Some("diamond_sword")), attack_damage(Some("stone_axe")), attack_damage(Some("iron_pickaxe"))), (1.0, 7.0, 9.0, 4.0));
        assert_eq!(attack_damage(Some("dirt")), 1.0);
        assert!((attack_cooldown(Some("iron_sword")) - 0.625).abs() < 1e-6);
        assert!((attack_cooldown(Some("diamond_axe")) - 1.0).abs() < 1e-6);
        assert_eq!(attack_cooldown(None), 0.25);
    }

    #[test]
    fn a_hit_made_too_soon_is_weak() {
        assert!((charge(0.0, 0.625) - 0.2).abs() < 1e-6);
        assert!((charge(0.3125, 0.625) - 0.4).abs() < 1e-6);
        assert_eq!(charge(5.0, 0.625), 1.0);
    }

    #[test]
    fn armour_reduces_damage_by_the_games_formula() {
        let iron = ["iron_helmet", "iron_chestplate", "iron_leggings", "iron_boots"];
        assert_eq!(armour(iron.into_iter()), (15.0, 0.0));
        // Full iron against a zombie's 3: defence 13.5, so 46% gets through.
        assert!((after_armour(3.0, 15.0, 0.0) - 1.38).abs() < 0.01);
        let diamond = ["diamond_helmet", "diamond_chestplate", "diamond_leggings", "diamond_boots"];
        assert_eq!(armour(diamond.into_iter()), (20.0, 8.0));
        assert!((after_armour(10.0, 20.0, 8.0) - 3.0).abs() < 0.01);
        assert_eq!(after_armour(5.0, 0.0, 0.0), 5.0);
    }
}
