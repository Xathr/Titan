//! Crafting recipes: what a grid of items makes.
//!
//! The shaped and shapeless recipes come from the game's own data
//! (`recipes.txt`). Special recipes (banners, fireworks, repairing, dyeing
//! leather) are not included.

use std::sync::OnceLock;

#[derive(Clone)]
pub struct Recipe {
    /// Width and height for a shaped recipe; `None` when the order does not matter.
    pub shape: Option<(usize, usize)>,
    pub count: u32,
    pub result: i32,
    /// The item ids each cell accepts; empty for a cell that must stay empty.
    pub cells: Vec<Vec<i32>>,
}

fn recipes() -> &'static [Recipe] {
    static RECIPES: OnceLock<Vec<Recipe>> = OnceLock::new();
    RECIPES.get_or_init(|| include_str!("../data/recipes.txt").lines().filter_map(parse).collect())
}

/// The recipes of data packs, tried before the game's.
static PACK: std::sync::RwLock<Vec<Recipe>> = std::sync::RwLock::new(Vec::new());

pub fn set_pack_recipes(list: Vec<Recipe>) {
    // Most worlds have none, and leave this as it is.
    if !list.is_empty() || !PACK.read().unwrap_or_else(|e| e.into_inner()).is_empty() {
        *PACK.write().unwrap_or_else(|e| e.into_inner()) = list;
    }
}

fn parse(line: &str) -> Option<Recipe> {
    let (head, cells) = line.split_once(" | ")?;
    let head: Vec<&str> = head.split(' ').collect();
    let cells: Vec<Vec<i32>> = cells
        .split(' ')
        .map(|c| if c == "_" { Vec::new() } else { c.split(',').filter_map(|n| n.parse().ok()).collect() })
        .collect();
    match head.as_slice() {
        ["S", w, h, count, result] => {
            let (w, h): (usize, usize) = (w.parse().ok()?, h.parse().ok()?);
            (cells.len() == w * h).then_some(Recipe { shape: Some((w, h)), count: count.parse().ok()?, result: result.parse().ok()?, cells })
        }
        ["L", count, result] => Some(Recipe { shape: None, count: count.parse().ok()?, result: result.parse().ok()?, cells }),
        _ => None,
    }
}

/// Whether the items can be matched one to one with the ingredients' choices.
fn assign(items: &[i32], cells: &[Vec<i32>], used: &mut Vec<bool>, at: usize) -> bool {
    if at == items.len() {
        return true;
    }
    for (i, cell) in cells.iter().enumerate() {
        if !used[i] && cell.contains(&items[at]) {
            used[i] = true;
            if assign(items, cells, used, at + 1) {
                return true;
            }
            used[i] = false;
        }
    }
    false
}

/// What a `width` by `height` grid (row by row; `None` for an empty cell) makes.
pub fn craft(grid: &[Option<i32>], width: usize, height: usize) -> Option<(i32, u32)> {
    let filled: Vec<(usize, usize, i32)> = (0..grid.len()).filter_map(|i| Some((i % width, i / width, grid[i]?))).collect();
    if filled.is_empty() {
        return None;
    }
    let (min_x, max_x) = (filled.iter().map(|f| f.0).min()?, filled.iter().map(|f| f.0).max()?);
    let (min_y, max_y) = (filled.iter().map(|f| f.1).min()?, filled.iter().map(|f| f.1).max()?);
    let (w, h) = (max_x - min_x + 1, max_y - min_y + 1);
    let items: Vec<i32> = filled.iter().map(|f| f.2).collect();
    let cell = |x: usize, y: usize| grid[(min_y + y) * width + min_x + x];
    let _ = height;
    let pack = PACK.read().unwrap_or_else(|e| e.into_inner());
    pack.iter().chain(recipes()).find_map(|r| {
        let hit = match r.shape {
            Some((rw, rh)) => rw == w && rh == h && [false, true].iter().any(|mirror| {
                (0..h).all(|y| {
                    (0..w).all(|x| {
                        let want = &r.cells[y * w + if *mirror { w - 1 - x } else { x }];
                        match cell(x, y) {
                            None => want.is_empty(),
                            Some(item) => want.contains(&item),
                        }
                    })
                })
            }),
            None => r.cells.len() == items.len() && assign(&items, &r.cells, &mut vec![false; r.cells.len()], 0),
        };
        hit.then_some((r.result, r.count))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str) -> i32 {
        include_str!("../data/items.txt").lines().position(|n| n == name).unwrap_or_else(|| panic!("no item {name}")) as i32
    }

    #[test]
    fn two_planks_in_a_column_make_four_sticks_wherever_they_sit() {
        let planks = Some(id("oak_planks"));
        let mut grid = [None; 9];
        grid[1] = planks;
        grid[4] = planks;
        assert_eq!(craft(&grid, 3, 3), Some((id("stick"), 4)));
        let mut small = [None; 4];
        small[2] = planks;
        small[0] = planks;
        assert_eq!(craft(&small, 2, 2), Some((id("stick"), 4)));
        small[1] = planks;
        assert_ne!(craft(&small, 2, 2), Some((id("stick"), 4)), "an extra plank changes the shape");
    }

    #[test]
    fn a_log_makes_planks_and_the_order_of_shapeless_items_does_not_matter() {
        let mut grid = [None; 4];
        grid[3] = Some(id("birch_log"));
        assert_eq!(craft(&grid, 2, 2), Some((id("birch_planks"), 4)));
        let mut a = [None; 4];
        a[0] = Some(id("iron_ingot"));
        a[3] = Some(id("flint"));
        let mut b = [None; 4];
        b[1] = Some(id("flint"));
        b[2] = Some(id("iron_ingot"));
        assert_eq!(craft(&a, 2, 2), Some((id("flint_and_steel"), 1)));
        assert_eq!(craft(&b, 2, 2), Some((id("flint_and_steel"), 1)));
    }

    #[test]
    fn a_pickaxe_needs_its_shape_and_can_be_mirrored() {
        let (c, s) = (Some(id("cobblestone")), Some(id("stick")));
        let grid = [c, c, c, None, s, None, None, s, None];
        assert_eq!(craft(&grid, 3, 3), Some((id("stone_pickaxe"), 1)));
        let wrong = [c, None, None, None, s, None, None, s, None];
        assert_eq!(craft(&wrong, 3, 3), None);
        assert_eq!(craft(&[None; 9], 3, 3), None);
    }
}
