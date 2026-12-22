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

/// How far a weapon has recovered (0 to 1) `since` seconds after the last swing, at this
/// attack speed (`Player.getAttackStrengthScale`).
pub fn recovered(since: f32, speed: f32) -> f32 {
    ((since * 20.0 + 0.5) / (20.0 / speed)).clamp(0.0, 1.0)
}

/// How much of its damage a hit keeps, made with the weapon that far recovered.
pub fn charge(recovered: f32) -> f32 {
    0.2 + recovered * recovered * 0.8
}

/// The share of a blow that armour keeps off (`CombatRules.getDamageAfterAbsorb`).
pub fn armour_keeps(damage: f32, points: f32, toughness: f32) -> f32 {
    (points - 4.0 * damage / (toughness + 8.0)).max(points / 5.0).clamp(0.0, 20.0) / 25.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapons_hit_as_hard_as_in_the_game() {
        assert_eq!((attack_damage(None), attack_damage(Some("diamond_sword")), attack_damage(Some("stone_axe")), attack_damage(Some("iron_pickaxe"))), (1.0, 7.0, 9.0, 4.0));
        assert_eq!(attack_damage(Some("dirt")), 1.0);
    }

    #[test]
    fn a_hit_made_too_soon_is_weak() {
        // A sword swings 1.6 times a second: 12.5 ticks to recover.
        assert!((charge(recovered(0.0, 1.6)) - 0.2).abs() < 0.01);
        assert!((recovered(0.6, 1.6) - 1.0).abs() < 1e-6 && recovered(0.55, 1.6) < 1.0);
        assert_eq!(charge(recovered(5.0, 1.6)), 1.0);
    }

    #[test]
    fn armour_reduces_damage_by_the_games_formula() {
        let after_armour = |damage: f32, points: f32, toughness: f32| damage * (1.0 - armour_keeps(damage, points, toughness));
        // Full iron against a zombie's 3: defence 13.5, so 46% gets through.
        assert!((after_armour(3.0, 15.0, 0.0) - 1.38).abs() < 0.01);
        assert!((after_armour(10.0, 20.0, 8.0) - 3.0).abs() < 0.01);
        assert_eq!(after_armour(5.0, 0.0, 0.0), 5.0);
    }
}
