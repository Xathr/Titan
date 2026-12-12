//! The few built-in chat commands.

use crate::players::Players;
use crate::world::World;

/// What a command may look at.
pub struct Context<'a> {
    pub players: &'a Players,
    pub world: &'a World,
    /// Where the player who ran the command is standing.
    pub position: (f64, f64, f64),
}

/// The commands announced to clients; keep in sync with [`run`].
pub const NAMES: [&str; 3] = ["help", "list", "light"];

/// Runs `/command` (given without the slash) and returns the reply lines.
pub fn run(command: &str, ctx: &Context<'_>) -> Vec<String> {
    let name = command.split_whitespace().next().unwrap_or_default();
    match name {
        "help" | "?" => vec!["Available commands: /help, /list, /light".to_owned()],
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
        "" => vec!["Type /help for a list of commands.".to_owned()],
        other => vec![format!("Unknown command: /{other}. Type /help for a list of commands.")],
    }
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
        let ctx = Context { players: &players, world: &world, position: (0.5, -60.0, 0.5) };
        let a = players.reserve(Uuid::from_u128(1), "Zed", 1).unwrap();
        let b = players.reserve(Uuid::from_u128(2), "Amy", 2).unwrap();
        let _rx = players.subscribe();
        a.announce();
        b.announce();
        assert_eq!(run("list", &ctx), ["There are 2 of a max of 8 players online: Amy, Zed"]);
        assert!(run("help", &ctx)[0].contains("/list"));
        assert!(run("fly now", &ctx)[0].starts_with("Unknown command: /fly"));
        assert!(run("", &ctx)[0].contains("/help"));
        for name in NAMES {
            assert!(!run(name, &ctx)[0].starts_with("Unknown"), "/{name} is announced but unknown");
        }
    }

    #[test]
    fn light_reports_the_light_at_the_players_feet() {
        let players = Players::new(8);
        let world = World::new(0, WorldBlocks::load());
        let at = |position| Context { players: &players, world: &world, position };
        let outside = run("light", &at((0.5, -60.0, 0.5)));
        assert!(outside[0].contains("-60") && outside[0].contains("sky 15, block 0"), "{outside:?}");
        let buried = run("light", &at((0.5, -62.5, 0.5)));
        assert!(buried[0].contains("sky 0"), "{buried:?}");
        assert!(run("light", &at((0.5, 900.0, 0.5)))[0].contains("outside the world"));
    }
}
