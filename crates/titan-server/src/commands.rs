//! The few built-in chat commands.

use crate::players::Players;
use crate::world::World;

/// One block change: where, and the new state.
pub type Edit = ((i32, i32, i32), u16);

/// Applies block changes and returns how many changed.
pub type Editor<'a> = dyn Fn(&[Edit]) -> usize + 'a;

/// What a command may look at.
pub struct Context<'a> {
    pub players: &'a Players,
    pub world: &'a World,
    /// Where the player who ran the command is standing.
    pub position: (f64, f64, f64),
    /// Changes blocks (and tells everyone); returns how many changed.
    pub edit: Option<&'a Editor<'a>>,
}

/// The most blocks one `/fill` may change.
const FILL_LIMIT: i64 = 32_768;

/// The commands announced to clients; keep in sync with [`run`].
pub const NAMES: [&str; 6] = ["help", "list", "light", "seed", "setblock", "fill"];

/// What `/help` prints. A leading `# ` marks a heading and `! ` an error;
/// the chat code colours them.
const HELP: [&str; 9] = [
    "# Titan commands",
    "/help - show this list",
    "/list - who is online",
    "/light - the light level where you stand",
    "/seed - the number this world was generated from",
    "/setblock <x> <y> <z> <block> - change one block",
    "/fill <x1> <y1> <z1> <x2> <y2> <z2> <block> - fill a box (up to 32768 blocks)",
    "Coordinates can be relative: ~ is here, ~5 is five blocks away.",
    "Blocks take properties: oak_stairs[facing=east,half=top]",
];

/// Runs `/command` (given without the slash) and returns the reply lines.
pub fn run(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let name = command.split_whitespace().next().unwrap_or_default();
    match name {
        "help" | "?" => HELP.iter().map(|l| (*l).to_owned()).collect(),
        "list" => {
            let names = ctx.players.names();
            vec![format!(
                "There are {} of a max of {} players online: {}",
                names.len(),
                ctx.players.max(),
                names.join(", ")
            )]
        }
        "light" => {
            let (x, y, z) = (
                ctx.position.0.floor() as i32,
                ctx.position.1.floor() as i32,
                ctx.position.2.floor() as i32,
            );
            match ctx.world.light_at(x, y, z) {
                Some((sky, block)) => vec![format!(
                    "Light at {x} {y} {z} as the server computed it: sky {sky}, block {block}. \
                     Compare with Client Light on the F3 screen."
                )],
                None => vec!["You are outside the world.".to_owned()],
            }
        }
        "seed" => vec![format!("Seed: {} ({} world)", ctx.world.seed() as i64, ctx.world.kind().name())],
        "setblock" | "fill" => build(command, ctx),
        "" => vec!["Type /help for a list of commands.".to_owned()],
        other => vec![format!("! Unknown command: /{other}. Type /help for a list of commands.")],
    }
}

/// One coordinate: a number, or `~` / `~n` relative to where the player stands.
fn coordinate(text: &str, here: f64) -> Result<i32, String> {
    let bad = || format!("Not a coordinate: {text}");
    match text.strip_prefix('~') {
        Some("") => Ok(here.floor() as i32),
        Some(offset) => Ok(here.floor() as i32 + offset.parse::<i32>().map_err(|_| bad())?),
        None => text.parse().map_err(|_| bad()),
    }
}

fn corner(args: &[&str], at: (f64, f64, f64)) -> Result<(i32, i32, i32), String> {
    Ok((coordinate(args[0], at.0)?, coordinate(args[1], at.1)?, coordinate(args[2], at.2)?))
}

/// `/setblock x y z block` and `/fill x1 y1 z1 x2 y2 z2 block`.
fn build(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let words: Vec<&str> = command.split_whitespace().collect();
    let fill = words[0] == "fill";
    let (usage, count) = if fill {
        ("Usage: /fill <x1> <y1> <z1> <x2> <y2> <z2> <block>", 8)
    } else {
        ("Usage: /setblock <x> <y> <z> <block>", 5)
    };
    if words.len() != count {
        return vec![format!("! {usage}")];
    }
    let Some(edit) = ctx.edit else { return vec!["! Building commands are not available here.".to_owned()] };
    let run = || -> Result<String, String> {
        let from = corner(&words[1..4], ctx.position)?;
        let to = if fill { corner(&words[4..7], ctx.position)? } else { from };
        let state = ctx.world.blocks().parse_state(words[count - 1])?;
        let span = |a: i32, b: i32| (a.min(b), a.max(b));
        let ((x0, x1), (y0, y1), (z0, z1)) = (span(from.0, to.0), span(from.1, to.1), span(from.2, to.2));
        let volume = i64::from(x1 - x0 + 1) * i64::from(y1 - y0 + 1) * i64::from(z1 - z0 + 1);
        if volume > FILL_LIMIT {
            return Err(format!("That is {volume} blocks; the limit is {FILL_LIMIT}."));
        }
        let mut cells = Vec::with_capacity(volume as usize);
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    cells.push(((x, y, z), state));
                }
            }
        }
        let changed = edit(&cells);
        Ok(if changed == 0 { "Nothing changed: those blocks already match.".to_owned() } else { format!("Changed {changed} blocks.") })
    };
    vec![run().unwrap_or_else(|e| format!("! {e}"))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldBlocks;
    use uuid::Uuid;

    #[test]
    fn list_and_help_and_unknown() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let ctx = Context { players: &players, world: &world, position: (0.5, -60.0, 0.5), edit: None };
        let a = players.reserve(Uuid::from_u128(1), "Zed", 1).unwrap();
        let b = players.reserve(Uuid::from_u128(2), "Amy", 2).unwrap();
        let _rx = players.subscribe();
        a.announce();
        b.announce();
        assert_eq!(run("list", &ctx), ["There are 2 of a max of 8 players online: Amy, Zed"]);
        assert!(run("help", &ctx)[0].contains("commands") && run("help", &ctx).len() > 4);
        assert!(run("fly now", &ctx)[0].starts_with("! Unknown command: /fly"));
        assert!(run("", &ctx)[0].contains("/help"));
        for name in NAMES {
            assert!(!run(name, &ctx)[0].contains("Unknown command"), "/{name} is announced but unknown");
            assert!(HELP.iter().any(|l| l.starts_with(&format!("/{name} "))), "/{name} is missing from /help");
        }
    }

    #[test]
    fn light_reports_the_light_at_the_players_feet() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let at = |position| Context { players: &players, world: &world, position, edit: None };
        let outside = run("light", &at((0.5, -60.0, 0.5)));
        assert!(outside[0].contains("-60") && outside[0].contains("sky 15, block 0"), "{outside:?}");
        let buried = run("light", &at((0.5, -62.5, 0.5)));
        assert!(buried[0].contains("sky 0"), "{buried:?}");
        assert!(run("light", &at((0.5, 900.0, 0.5)))[0].contains("outside the world"));
    }

    #[test]
    fn setblock_and_fill_parse_and_limit() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let log = std::cell::RefCell::new(Vec::new());
        let edit = |cells: &[((i32, i32, i32), u16)]| {
            log.borrow_mut().extend_from_slice(cells);
            cells.len()
        };
        let ctx = Context { players: &players, world: &world, position: (10.5, -60.0, 20.5), edit: Some(&edit) };
        assert_eq!(run("setblock ~ ~1 ~-2 stone", &ctx), ["Changed 1 blocks."]);
        assert_eq!(log.borrow().as_slice(), [((10, -59, 18), 1)]);
        log.borrow_mut().clear();
        assert_eq!(run("fill 0 0 0 1 1 1 minecraft:stone", &ctx), ["Changed 8 blocks."]);
        assert!(run("fill 0 0 0 100 100 100 stone", &ctx)[0].contains("limit"));
        assert!(run("setblock 0 0 0 nonsense", &ctx)[0].contains("Unknown block"));
        assert!(run("setblock 0 0 x stone", &ctx)[0].contains("Not a coordinate"));
        assert!(run("fill 1 2", &ctx)[0].starts_with("! Usage"));
        let stairs = run("setblock 0 0 0 oak_stairs[facing=east,half=top]", &ctx);
        assert_eq!(stairs, ["Changed 1 blocks."]);
        let state = log.borrow().last().unwrap().1;
        let b = world.blocks();
        assert_eq!(b.def_of(state).unwrap().get(state, "facing"), Some("east"));
        assert!(run("setblock 0 0 0 oak_stairs[facing=up]", &ctx)[0].contains("can be"));
        assert!(run("setblock 0 0 0 stone[a=b]", &ctx)[0].contains("no properties"));
    }
}
