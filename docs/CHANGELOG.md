# Changelog

## December 2026: older clients fixed, more settings, new logo
- **More for plugins: creatures, inventories, boss bars and dimensions.** New calls: `spawn_entity` (returning the creature's id), `remove_entity` and `nearby_entities`; `get_inventory` and `set_inventory_slot`; `bossbar_set` and `bossbar_remove` for bars of the plugin's own; and `teleport_dimension` to send a player to another dimension. All in `docs/PLUGINS.md`.
- **Happy ghasts carry four, and ghastlings hatch.** A harnessed happy ghast takes four riders; the first steers, and when they get off the next takes over. A dried ghast placed in water soaks up over twenty minutes, in four steps you can see, then a ghastling comes out, which grows into a happy ghast in twenty minutes more (snowballs hurry it along). Dried ghasts soaking are kept over restarts.
- **Villagers work.** In working hours a farmer finds the ripe wheat, carrots, potatoes and beetroots within eight blocks, harvests them and sows them again, keeping the food; villagers with food to spare share it with those close by who are short (which lets them breed). Villagers now restock their trades by working at their workstation, at most twice a day as in the game, with their trade's working sound, instead of every villager restocking twice a day wherever it was.
- **Zombie villagers can be cured.** A zombie villager splashed with weakness and given a golden apple shakes for three to five minutes, then is a villager again, with the job and trades it had before a zombie got it. Whoever cured it gets the game's curing discount on every trade (the reputation of 125 times each trade's discount), the others pay as usual, and the curer earns the "Zombie Doctor" advancement.
- **More is kept when chunks unload and over restarts.** Creatures that belong to a place now keep their villager's bed and workstation, what they wear and hold (a happy ghast's harness colour, a captain's banner), what a copper golem carries and how far a baby has grown, instead of starting over. A raid under way is kept in `raid.txt` and carries on after a restart: the wave that was on comes again, as its raiders were not kept.
- **Experience comes as orbs.** Killing creatures, mining ores, trading, fishing, bottles o' enchanting and the dragon used to hand experience straight to a player. It now drops as the game's experience orbs, split into its sizes: they scatter, fall and bounce, drift toward the nearest player within eight blocks (faster the nearer), are taken one every two ticks (mending gear first), and go after five minutes. Ores give the game's ranges (coal 0 to 2, diamond 3 to 7 and so on) and nothing with silk touch, and sculk gives its own.
- **Ten more of the game's commands.** `/summon <creature> [x y z]`; `/clear [player] [item] [most]` (with `0` it only counts); `/enchant <player> <enchantment> [level]`, which checks the item can take it, its highest level and what it clashes with; `/title` (title, subtitle, actionbar, clear, reset, times) and `/tellraw`, both taking plain text with `&` codes or the game's JSON text; `/spawnpoint [player] [x y z]`, a spot to come back to with no bed needed (kept with the player's data); `/setworldspawn [x y z]`, written to `level.dat`; `/locate <structure>` (village, stronghold, monument, mansion, trial_chambers and the rest), worked out away from the game so the server does not stall; `/worldborder` (get, set and add with an optional number of seconds, center, damage amount and buffer, warning distance and time), with harm beyond it as in the game and kept in `worldborder.txt`; and `/bossbar` (add, remove, list, get and set name, color, style, value, max, visible and players), kept in `bossbars.txt`. Commands that take a player also take `@a`, `@p`, `@s` and `@r`.
- **Plugins can use the network, and have more events and calls.** A plugin the server's owner allows (`plugin_network = ["name"]` in `titan.toml`, or `["*"]`) may connect out over TCP, listen for connections, send and receive UDP, and make HTTP and HTTPS requests: for a Discord bridge, a web panel, a link to another server. Nothing waits on the network: each connection runs on its own, and what arrives reaches the plugin on the next tick (and while the server is empty) as `on_socket_open`, `on_socket_data`, `on_socket_close`, `on_socket_accept`, `on_udp` and `on_http`. Other plugins are refused, and the console says how to allow them. New events: `on_damage` (which can spare the player), `on_attack`, `on_kill`, `on_item_use`, `on_drop`, `on_world_change` and `on_advancement`. New calls: a player's dimension, UUID, rotation, game mode, health and food; sounds, titles and particles; the real time and random numbers; and a settings file of the plugin's own (`plugins/<name>.toml`). All in `docs/PLUGINS.md`.
- **The test bot sends several commands.** `titan-bot --chat "/sethome;/home"` sends each, two seconds apart; it shows what the server says to it and goes where the server moves it.
- **Happy ghasts can be harnessed and ridden, and copper golems sort.** A harness of any colour put on a grown happy ghast shows on it and lets a player get on and fly it (one rider for now; the game allows four). A copper golem takes up to sixteen of something from a copper chest near it and carries them to a chest or barrel within sixteen blocks that already holds that item, or failing one to an empty one, holding them as it goes, and comes back for more; killed, it drops what it carried.
- **Villagers keep the game's day.** From 2000 to 9000 a villager with a job goes to its workstation; from 9000 to 11000 villagers gather round the village bell; from nightfall each makes for a free bed and sleeps in it (lying down, the bed taken) until morning, waking if hurt or frightened. Striking a bell, or powering it, makes it swing and ring: villagers within 32 blocks run home to hide for twenty-five seconds and raiders within 48 glow for three. Villagers pick up bread, carrots, potatoes and beetroots lying where they walk; two with enough food (twelve points: three loaves) and a free bed near have a baby. Three grown villagers together with no iron golem within sixteen blocks call one up, at most once in half a minute.
- **Anvils, stalactites and stalagmites hurt.** A falling anvil hurts players and creatures it lands on, two points for every block it fell past the first (at most 40), lands with its clang, and now and then is chipped, then damaged, then breaks. Pointed dripstone hanging from nothing falls, and the stalactites below it with it: six points for every block past the first, shattering where it lands. Landing on the point of a stalagmite hurts twice as much as a fall, and from lower down.
- **Shields block.** A shield raised (in either hand) for a quarter of a second takes any blow, arrow or blast from in front entirely, with the game's sound; it wears by one more than the blow's damage when that was 3 or more, and breaks when worn out. An axe (a player's, a vindicator's or a piglin brute's) knocks a raised shield aside for five seconds, shown on the hotbar. Others see the shield held up.
- **Raids begin and run as in the game.** Bringing the bad omen into a village now turns it into the raid omen, and the raid comes thirty seconds later where it was brought in (milk drunk in between calls it off). A stronger omen (from an ominous bottle of a higher level) brings a bonus wave and a stronger Hero of the Village. Before each wave the red, ten-part raid bar fills over fifteen seconds; with two or fewer raiders left it says how many; victory comes two seconds after the last falls and the bar shows the outcome for thirty seconds. A raid left unfinished for two and a half days is called off.
- **Snowballs, eggs, ender pearls and bottles o' enchanting can be thrown.** They fly at the game's speeds and fall as they do there. A snowball or egg knocks back whatever it hits (a snowball stings a blaze for 3); one egg in eight hatches a chick, and one of those in thirty-two four of them. An ender pearl carries its thrower to where it lands, keeping the way they look, for five points of harm, with a second's wait before the next (shown on the hotbar); one time in twenty an endermite comes out where they stood. A bottle o' enchanting gives 3 to 11 experience to the nearest player. `/tp` also keeps the way the player looks now, as in the game.
- **Every kind of harm counts as its own.** Fire, lava and burning were dealt as if by `/kill`, so nothing lessened them and they made the plain hurt sound. Each harm now has the game's cause, with armour and enchantments working as they do there: armour stops fire, lava, cactus and the like but not burning, falls, drowning or freezing; protection lessens all of them, fire protection fire, feather falling falls and blast protection explosions. For half a second after being hurt only a harder hit lands, for every kind of harm (it was only for creatures' blows), so fire and cactus no longer hurt and shake the camera more often than in the game. Burning on after leaving the fire is a point a second.
  - **New ways to get hurt.** Cactus pricks whoever touches it, a magma block burns those standing on it (not sneaking ones, nor those with frost walker), a lit campfire burns, a grown sweet berry bush scratches whoever pushes through it, and powder snow freezes those who stay in it for seven seconds (not those wearing leather), a point every two seconds after that, with the frost shown to others. The `freeze_damage` game rule turns freezing off.
- **Falls and hits feel as they do in the game.** Fall damage was rounded up where the game rounds down, so a fall of three and a half blocks hurt and most landings cost a point too much; up to a block past the safe three is now free, as in the game. A hard landing throws up dust from the block landed on and others nearby hear the thud. The player's own hurt sound was being sent to them on top of the one their game makes, so every hit sounded twice; and a hit from a creature now tilts the camera away from where it came from instead of always the same way. Drowning, burning, freezing and berry bushes have their own cries.
- **Creatures move, sense and get hurt as they do in the game.** A pass over every creature, replacing rules they all shared with the game's own figures for each (taken from its tables into `data/mob_attributes.txt`).
  - **Speed.** Every creature used to stroll, chase and flee at the same three speeds. Each now goes at its own: a zombie closes in at 2.3 blocks a second and a baby zombie at 5.1, a spider at 3.9, an enderman after someone at 8.7; a cow ambles at 1.7 and bolts at 6.9 when hit; villagers, golems, illagers, horses and the rest each walk at the pace the game gives them.
  - **Noticing players.** Monsters used to sense any player within 24 blocks, walls or no walls. They now have the game's ranges (16 blocks for most, 35 for zombies, 48 for blazes, 64 for endermen), must be able to see you, notice a sneaking player from four fifths as far, and give up three seconds after losing sight of you. Spiders leave you alone in the light unless you hurt them.
  - **Sunlight.** Zombies, skeletons and the other undead used to vanish at dawn. They now catch fire and burn down, dropping what they drop; water and rain put them out, and something worn on the head shades them.
  - **Fire, lava and falls.** Creatures burn in fire and lava (not the nether's own, which are fireproof), are hurt by magma blocks, and take a point of harm for every block fallen past three (chickens, cats, golems and fliers land safely).
  - **Animals have minds of their own.** They follow a player holding their food and stand looking at it up close; two animals in love walk to each other; the young keep by a grown one of their kind. Wild wolves hunt sheep, rabbits, foxes and skeletons, foxes hunt chickens and rabbits, ocelots chickens, stray cats rabbits, polar bears foxes, axolotls fish and drowned, and frogs eat the smallest slimes. Rabbits, foxes, ocelots and stray cats run from players (a fox not from a sneaking one), creepers run from cats and ocelots, skeletons from wolves, villagers and wandering traders from zombies and illagers.
  - **Eggs, milk and mushrooms.** Hens lay an egg every five to ten minutes and flap down from heights unhurt. An empty bucket on a cow, mooshroom or goat gives milk, a bowl on a mooshroom gives mushroom stew, and shearing a mooshroom leaves a cow and five mushrooms. Pufferfish poison swimmers who touch them and dolphins give nearby swimmers Dolphin's Grace.
  - **Monsters fight back and keep to their nature.** A monster turns on whoever hurts it, even unseen. Zombies, skeletons, piglins and illagers raise their arms while after someone. Zombies and zoglins go for villagers, iron golems and wandering traders when no player is about, and a villager a zombie kills rises as a zombie villager (always on hard, half the time on normal). A zombie under water for half a minute becomes a drowned, and a husk a zombie.
  - **Endermen.** Looking one in the face from up to 64 blocks, with nothing between, sets it on you (a carved pumpkin on your head hides your stare); it opens its jaw, runs at you half as fast again and is suddenly beside you if you are far off. Arrows never reach it, water and rain hurt it and send it elsewhere, and by day it does not stay out in the sun.
  - **Spiders and witches.** Spiders spring at their prey from a few blocks off and climb walls in their way. Witches throw the potion that suits: slowness at someone far off, then poison, weakness up close, harm otherwise. Piglins leave players wearing gold alone until hurt.
  - **Health, size and reach.** Health comes from the game for every kind (a pillager has 24, a witch 26, an evoker 24). Hit boxes are each creature's real height, and a wide creature such as a spider or ravager reaches further with its blows than a zombie. Heavy creatures (iron golems, wardens, ravagers, hoglins) are knocked back less or not at all.
- **A logo for Titan Proxy.** The same block and ring as Titan's with the colours swapped (a blue block in an orange ring) and three small blocks on the ring for the servers behind it. It is in `docs/logo/titan-proxy.svg` and `.png`.
- **Twelve more creatures, patrols and the wandering trader.** Piglin brutes (in bastions, with their golden axes), endermites, zoglins, snow golems, copper golems, tadpoles, sniffers, happy ghasts, camel husks, giants, the wandering trader and its llamas are all in, with the game's health, drops and sounds, and can be summoned or made with spawn eggs.
  - **Wandering trader.** Once a day one may arrive near a player with two llamas (one chance in four at first, likelier each day none comes), stay two days and vanish. It sells the game's own wares: two things it buys, five common ones and two rarer ones. The `spawn_wandering_traders` game rule turns it off.
  - **Pillager patrols.** Every ten minutes or so by day a patrol may set out a little way from a player who is not near a village: a few pillagers, more on harder difficulties, led by a captain with a banner on its head who drops an ominous bottle. The `spawn_patrols` rule turns them off. The captain wears the illagers' ominous banner and drops it when killed.
  - **Structures bring their own monsters.** Guardians come back in the water of an ocean monument, witches in a witch's hut and pillagers at an outpost, as in the game, instead of each being there only once.
  - **Changes of kind.** Piglins, brutes and hoglins taken out of the nether turn into zombified piglins and zoglins after fifteen seconds. Frogs that breed have two to five tadpoles, which grow into frogs in a day. One husk in ten comes riding a camel husk with a spear, a parched behind it.
  - **Built golems.** A carved pumpkin on two snow blocks makes a snow golem, which leaves snow where it walks, throws snowballs at monsters and melts in hot places. A carved pumpkin on a block of copper makes a copper golem, and the copper becomes its chest.
  - **Sniffers** dig up a torchflower seed or a pitcher pod every eight minutes or so on grass, dirt, moss or mud.
  - **Wandering off.** A monster out of sight now only wanders off once it has been left alone for half a minute, as in the game, rather than at any moment.
- **Baby zombies and jockeys.** One zombie in twenty (husks, drowned, zombie villagers and zombified piglins too) is a baby: small, half as fast again, and a baby for good. One spider in a hundred comes with a skeleton on its back, and one baby zombie in twenty rides a chicken; the rider goes where its mount goes, and gets down when the mount dies.
- **Creatures come in their varieties.** Sheep are no longer all white: they come in the game's natural colours at its odds (mostly white, some black, grey, light grey and brown, the odd pink), can be dyed with any dye, and give wool of their colour when shorn or killed; a lamb takes after one of its parents. Cats have their ten coats; wolves, cows, pigs, chickens and frogs are the kind their biome has (a rusty wolf in the jungle, cold cows in the taiga); horses have their coats and markings, and parrots, llamas, axolotls (blue one in 1200), rabbits, foxes (white in the snow), tropical fish and pandas theirs. A creature keeps its variety when its chunk is put away and brought back. The advancements that go by variety (a cat of every kind, a wolf of every kind) are now earned.
- **No more "too far behind the server" kicks after dying.** A connection was dropped once 256 updates were waiting for it. That was plenty when the world was nearly empty, but with creatures now appearing at the game's rate there are thousands of small updates a second, and a player whose chunks were being sent afresh (after dying, or through a portal) fell that far behind in a moment. The allowance is now 8192, several seconds' worth. It is also why most of 200 players joining at once used to be kicked; now none are.
- **Creatures appear as they do in the game.** The spawner now follows the game's own method (the one Paper uses too) instead of an approximation of it. Every tick, each kind of creature with room left gets one try in every chunk within 128 blocks of a player, at any height from the bottom of the world to just over the ground; most tries land in rock or air and come to nothing, which is where the game's rates come from. Before, monsters had eight tries a tick in all, so caves and nights filled many times more slowly than they should. What else now matches:
  - **Limits** are counted over the chunks round each player, as the game counts them: 70 monsters, 10 animals, 15 bats, 5 squid and dolphins, 20 fish, 5 glow squid and 5 axolotls for one player's surroundings, shared when players are together. (The animal limit's default was 12 and is now 10; a `titan.toml` that sets it keeps its number.)
  - **Darkness** is judged as the game judges it: the more of the sky's light reaches a place the less likely a monster is, no light from torches or lava at all, and darker the deeper into night, in rain and most of all in thunder.
  - **Each creature's own rules**: animals on grass in light (rabbits also on sand and snow, goats on stone, and so on); fish, squid and dolphins near the sea's surface; glow squid deep in the dark; axolotls over clay; bats on stone underground; drowned rarely, in rivers more than seas; slimes in their chunks below y 40 whatever the light (so a flat world has them by day, as the game's does) and on swamps by the moon; husks and strays under open sky; ghasts one try in twenty; striders in lava. The nether and the end use the same method with their own lists.
  - Animals are tried for once every 400 ticks, everything else every tick, as in the game.
  - To make this affordable, each chunk's light and biomes are worked out once and kept in a compact form (about 12 KB a chunk, forgotten a minute after anyone was last near, and redone when a block changes) rather than worked out again for every question, which took milliseconds. Settled, the spawner costs about a quarter of a millisecond a tick.
- **Proxy: CPU and RAM in the console.** Once a minute the proxy says how much of a CPU core it used over that minute, how much RAM it holds and how many players are on; `stats` shows the same at any time. `usage_report_seconds` sets how often (0 = never).
- **Proxy: admins on 26.4 are no longer disconnected on joining.** The admin commands the proxy adds to the game's list (`/find`, `/alert`, `/send`) take something typed freely, and 26.4 renumbered how that is described; the proxy used the older number for every version, so a 26.4 game could not read the list and dropped the connection ("Failed to decode packet 'clientbound/minecraft:commands'"). Each version now gets its own, and the result is checked against the game's own reading of it.
- **Colours, hex colours and several lines in messages.** Text in `lang.toml`, the server's `motd`, and reasons typed with `/kick` can now use `&` codes: `&c` and the other fifteen colours, `&#ff8800` for any colour by its hex number, `&l` bold, `&o` italic, `&n` underlined, `&m` struck through, `&k` scrambled, `&r` back to plain, and `\n` for a new line. Disconnect screens (kicks, bans, "server is full", the whitelist) now show those colours and lines instead of plain white text, as do death messages; `motd` can also show `{online}` and `{max}`. Only the files' own text is read for codes, never the player names put into it. The older `§` codes still work.
- **Proxy: every message can be reworded.** A new `[messages]` section in `titan-proxy.toml` holds what the proxy says to players (maintenance, moving between servers, a server going away, kicks, alerts and the rest), with the same colour codes, hex colours and new lines, and `{player}`, `{server}`, `{online}` and `{max}` filled in. Its disconnect screens and server list message are coloured and can run to several lines.
- **Proxy: maintenance mode.** `maintenance on` in the console closes the network to everyone but admins and says so in the server list (with `kick`, it also sends off the players who are on); `maintenance off` opens it again. Bans and whitelists stay with each server, which is told every player's real UUID and address.
- **Proxy: groups of servers, and knowing which are up.** Several servers can share a name under `[groups]`; a player sent to the group goes to whichever is up and has the fewest players. The proxy asks each server every ten seconds whether it is up: one that is not is passed over at once instead of being waited for, and shows as offline in `/server` and `list`.
- **Proxy: a log file and a fuller server list entry.** The console is also kept in `logs/latest.log` with dates, older logs packed away as the server's are. The server list can show a `server-icon.png`, the names of who is online when the mouse is over the count, and a different message for each address players connect by.
- **Published versions.** Making a release on GitHub (or pushing a tag such as `v0.80.0`) now builds the server and the proxy for Windows and Linux and attaches them to the release as one download each, so they can be run without building anything.
- **Proxy: switch off commands and plugin requests.** `disabled_commands` turns off any of the proxy's in-game commands one by one (a command that is off goes to the server instead, so a plugin's own `/hub` works, and it leaves Tab's suggestions), and `disabled_plugin_requests` turns off things plugins on a server may ask of the proxy, such as `KickPlayer` or `Connect`, or all of them with `"*"`. A name the proxy does not know is reported when the settings are read.
- **Proxy: admins, limits and `reload`.** Players listed under `admins` get `/glist`, `/find <player>`, `/send <player|all> <server>` and `/alert <message>` in game, completed with Tab like the rest; `restricted_servers` keeps servers (a staff server, say) for them alone. Each address is limited in how many connections it may hold (10) and open in ten seconds (30), so a flood of bots from one place is dropped at the door. And `reload` at the console reads `titan-proxy.toml` again, new servers included, without disconnecting anyone; a mistake in the file changes nothing and is named.
- **The proxy's commands complete with Tab.** `/server`, `/hub` and `/lobby` now show up in the game's suggestions and are no longer marked as unknown, and after `/server` the game offers each server's name. The proxy adds them to the list of commands every server sends, so it works the same on Titan, Paper and the rest.
- **The proxy's console looks like Titan's.** It starts with the same logo, and its lines carry the time since start and a level, in colour: where it listens, each server behind it, where players are put first, and "Done" with how long start-up took. Joins, leaves and moves between servers are marked as the server marks them.
- **Titan Proxy.** A new program, `titan-proxy`, puts one address in front of several servers. Players log in once at the proxy, land on the first server in its list, and move between servers with `/server <name>` (or `/hub`) without disconnecting; if a server stops or kicks them they are moved to the next one instead of being dropped. The servers behind it can be Titan, Paper, Folia, Purpur and other Paper forks (told who each player is with Velocity's signed "modern" forwarding), Spigot-style servers (the older BungeeCord forwarding, or BungeeGuard) or anything else. It takes Minecraft 1.20.2 to 26.4.1, checks accounts with Mojang in each version's own way, answers the BungeeCord plugin channel that lobby plugins use, and can sit behind HAProxy. It passes packets on without decoding or recompressing them and holds no buffers for idle players: about 5 MB with nobody on, 17 MB with 500 players standing about. Setup is in `docs/PROXY.md`.
- **Titan behind a proxy.** A new `forwarding_secret` setting lets a Titan server sit behind Titan Proxy or Velocity: it then takes players only through the proxy, with the UUID, skin and address the proxy vouches for, on every version it supports.
- **Advancements.** The Advancements screen now shows the game's tree, laid out as the game lays it out, with each player's progress. Earned so far: picking things up (the whole "Minecraft" tab of firsts: stone, iron, diamonds, armour and so on), getting to the nether and the end, finding fortresses, bastions, strongholds, end cities and trial chambers, every biome for Adventuring Time, killing each kind of monster, eating and drinking, sleeping in a bed, trading, breeding and taming animals, building iron golems and the wither, and winning a raid. Advancements needing something the server doesn't watch yet (a cat of each variant, a captain's banner, a shot from far off) aren't given at all rather than given wrongly. Progress is kept in `advancements/<uuid>.json` in the world folder.
- **Portals stay paired.** A nether portal now remembers where it led, and the portal at the other end where it came from, so going back always comes out of the portal that was gone in by, even when that one is further from the matching spot than the game's search reaches (which could build a second portal).
- **Statistics.** The Statistics screen of the game's menu now shows each player's: time played and since their last death, distances walked, sprinted, swum, flown and fallen, jumps, damage dealt and taken, deaths, creatures killed (each kind) and what killed them, blocks mined (each kind), cake eaten, nights in bed and games left. They are kept as the game keeps them, in `stats/<uuid>.json` in the world folder.
- **Chest and hopper minecarts.** Chest and hopper minecarts go on rails like the plain one; right-click opens what they hold (27 slots, or a hopper's 5). A hopper under the rail empties a chest minecart standing over it, and a hopper minecart takes in from the container above it and the items lying where it is. Broken, they drop the cart, the chest or hopper and what they held. Mineshafts now have their chest minecarts, full of the game's mineshaft loot. What carts hold is kept with the world.
- **Composters, cauldrons, cake, respawn anchors, and comparators reading them.** A composter takes plants and food (each raising it by the game's chance), and when full gives bone meal. A cauldron takes and gives water, lava and powder snow by the bucket, and water by the bottle. Cake is eaten a slice at a time when hungry (two food each). A respawn anchor is charged with glowstone, and blows up if used outside the nether. A comparator reads a composter's level, a cauldron's fill, what is left of a cake, an end portal frame's eye, a nest's or hive's honey and an anchor's charges, as well as containers. (The block table gained these blocks' properties, so chunks kept in `generated.bin` are made once more.)
- **Raids, ravagers, vexes, illusioners and the creaking.** Coming into a village with the bad omen starts a raid: waves of illagers come at the village from outside it (three on easy, five on normal, seven on hard), each wave as the game's table has it (pillagers, vindicators, evokers, witches and ravagers), with a raid bar that empties as they fall. Raiders go for villagers and iron golems when no player is near. Beat every wave and the players near have the hero of the village; with no villager left, the raid is lost. Evokers call up three vexes every third spell; vexes fly through walls and fade after a while. Ravagers (100 health, hit for 12) and illusioners are in. In the pale garden, at night, a creaking heart with a player near calls up its creaking: nothing hurts it, it cannot move while a player looks at it, and it goes when its heart is broken or day comes.
- **Armour trims.** A smithing table puts a trim on a piece of armour: a trim template, the armour, and a material (an ingot of iron, copper, gold or netherite, a diamond, emerald, lapis, quartz, redstone, amethyst shard or resin brick) give the piece with that pattern in that material, and the table lets those go in its slots.
- **Bees.** Each bee nest the land comes with has two or three bees, which fly to the flowers near it, stay a while, and bring the nectar home: each trip fills the nest a step, up to full. Shears on a full nest or beehive give three honeycomb, a glass bottle a honey bottle; unless a lit campfire below smokes them out, the bees go for you, and a sting poisons (ten seconds on normal, eighteen on hard) and costs the bee its life within a minute.
- **Endermen carry blocks.** With mob griefing on, an enderman now and then picks up a block near it (grass, dirt, sand, gravel, clay, flowers, mushrooms, pumpkins, melons, cactus, TNT and the nether's nylium and fungi, as the game's list has it), carries it for all to see, and later puts it down somewhere; killed, it drops it.
- **Villagers use doors.** A villager finds its way through wooden doors, opens one in its way and shuts it behind it. Open doors and fence gates no longer stop creatures.
- **Iron golems guard, and wolves and cats can be tamed.** An iron golem goes for the monsters near it (not creepers), hitting for 7.5 to 22.5 and throwing them up; one built by a player stays where it was built. Give a wild wolf a bone or a cat raw cod or salmon: one time in three it is tamed (hearts) and sits. Right-click your own to make it sit or stand. A tamed wolf or cat follows you, and comes to your side if left far behind; a tamed wolf goes for whatever you hit and whatever hits you. Tamed animals are kept with their owner in `creatures.txt`. Creatures can now hurt each other, and one killed by another drops what it drops.
- **No more stalls while exploring.** Working out the structures of new chunks (to put their villagers, spawners and the like there) is done in the background instead of in the middle of a tick, which stalled the world for up to half a second at a time while players explored. Measured with 20 real players (the test bot was fixed; see `docs/PERFORMANCE.md`): about 4% of one core and 76 MB walking about.
- **Slime crash fixed, and creatures spread out.** Slimes and magma cubes sent their size in the wrong place in their entity data (the game moved it when it gave them babies), which threw players out with "Invalid entity data item type for field 17"; every index Titan sends has now been checked against the game itself. Creatures now spawn as the game's packs do: up to three packs from each spot, each wandering a few blocks a step and taking its own creature of the biome, so they come spread out and mixed instead of in tight clumps of one kind; animals, sea creatures and bats likewise.
- **Spawning, falls and damage as in the game.** Monsters now spawn as the game picks places: anywhere in the chunks within eight of a player, from the bottom of the world to the top of the ground (so mostly in caves), 24 to 128 blocks away, with eight tries every tick, up to 70 a player (the new default of `monsters_per_player`; set it in `titan.toml` if your file still says 5); those more than 128 blocks from everyone go at once. Animals mostly come with their chunks, as in the game (one chunk in ten has a group of its biome's animals the first time players are near) and stay there; more come only every twenty seconds. The chunks round a player stay in memory, so creatures move and spawn in all of them. Falls: climbing down ladders, vines and scaffolding, cobwebs, powder snow, slow falling and levitation no longer count as falling; hay bales and honey take four fifths of a fall, beds half and slime all of it (unless sneaking); jump boost raises the safe height a block a level. Damage: blows that land together count as the strongest one, and for half a second after a blow only a harder one hurts, by as much as it is harder; a vindicator's axe, a piglin's or zombified piglin's gold sword, a wither skeleton's stone sword and a zombie's sword or shovel add to their blows as the game's do (13, 8, 8 on normal); skeleton arrows hit for 4; magma cubes by size.
- **Quicker start.** A world made before reads its spawn point back from `level.dat` instead of working it out again, so the terrain generator is not built until a chunk has to be made: the server is ready in a hundredth of a second instead of more than half a second, using about 12 MB instead of 20 until someone joins.
- **Phantoms remember.** How long each player has gone without sleep is kept in `creatures.txt`, so a restart, or leaving and coming back, no longer resets it.
- **Maps, and anvils that wear.** Using an empty map makes a filled map of the 128 by 128 blocks round you, lined up on the game's grid of maps. Held in either hand it draws the land near you a strip at a time, each block in the game's own map colour, shaded by how the ground rises and water by its depth, with an arrow where you stand. Maps are kept in `maps/` in the world folder. Using an anvil now and then wears it (chipped, then damaged, then gone), as in the game, and the anvil, grindstone and smithing table make their sounds.
- **Axes, shovels and shears.** An axe strips logs, wood, stems and bamboo blocks, scrapes a step of rust off copper, and takes the wax off waxed copper; a shovel makes grass and dirt into a path; shears carve a pumpkin (four seeds fall out) and shear a sheep (one to three wool; the wool grows back once it eats grass). Each use wears the tool, as does a carrot on a stick (seven uses a boost) or warped fungus on a stick.
- **Bows.** Players can shoot: draw a bow (with arrows in the inventory, the off hand first) and let go. The longer the draw the faster and harder the arrow flies, a full draw is a critical hit, power adds to it, and infinity (or creative) uses no arrows. Arrows hit creatures and (with pvp on) other players, and one that lands can be picked up again. The bow wears with each shot.
- **Crafters, droppers and hoppers in machines.** A crafter powered by redstone crafts what its grid holds (one of each thing used up, buckets given back empty) and puts the result out of its front, into a container there if there is one; it faces the player when put down. A dropper facing a chest, barrel or other container puts its items into it. A hopper given a redstone signal is locked, as in the game.
- **Sculk shriekers and the warden.** The sculk sensors and shriekers of ancient cities are found as players come near. A shrieker shrieks when a player steps on it or sets off a sculk sensor near it; an ancient city's shriekers also warn: each warning darkens the sight of everyone near and the ground answers closer and closer, and the fourth calls up the warden beside the shrieker (unless one is about already; never on peaceful). The warden has 500 health, hits for 30, roars a sonic boom at those out of its reach, darkens the sight of those near it, and goes back underground after a minute left alone. It drops a sculk catalyst.
- **The wither, and iron golems built by hand.** Build a T of soul sand or soul soil and put three wither skeleton skulls on top: the blocks go and the wither appears, glowing blue as it gathers its strength for eleven seconds (it cannot be hurt meanwhile), then bursts out with a great blast heard all over the world. It flies, shoots wither skulls that blow up and wither you (ten seconds on normal, forty on hard), heals slowly, shows a boss bar, never wanders off, and drops a nether star. A T of iron blocks with a carved pumpkin (or jack o'lantern) on top makes an iron golem.
- **Breezes and ominous trials.** Trial chambers' breeze spawners now make breezes, which hop about and shoot wind charges that burst and throw you back; they drop breeze rods. Trial spawners follow the game's own settings for each creature (how many, how many at once, how many more for each player, and their rewards). Drinking an ominous bottle gives the bad omen; bring it near a trial spawner and it becomes the trial omen, and the spawners round you turn ominous: more creatures, ominous keys among the rewards (for the ominous vaults), and potions and arrows falling on you while the trial lasts.
- **Riding.** Put a saddle on a pig, strider or camel and right-click to get on; sneak to get off. Horses, donkeys, mules and skeleton and zombie horses are tamed by riding them: a wild one throws you off at first, and takes to you a little more each time (hearts when it does), after which it takes a saddle. Your game steers horses and camels, and a pig or strider while you hold a carrot or warped fungus on a stick; using the stick gives it a burst of speed. A saddled or tamed animal is kept where you leave it (in `creatures.txt`), like a village's.
- **Armed and armoured monsters.** Skeletons and their kin carry bows, pillagers crossbows, vindicators axes, piglins gold swords or crossbows, wither skeletons stone swords, and now and then a drowned a trident. Zombies and skeletons may wear armour, leather to diamond, more often the harder the game (about one in seven on hard), which takes some of your hits as it does in the game, and zombies sometimes carry an iron sword or shovel. What they hold or wear drops now and then for a player's kill. On hard, a zombie after you beats down a wooden door in its way in twelve seconds.
- **Every biome's creatures.** Creatures now come by the game's own spawn lists for each biome (read from its data): husks and parched in deserts, strays and frostbite in the snow, bogged and slimes in swamps, drowned in rivers and oceans, zombie villagers, endermen and witches everywhere, and slimes deep under their own chunks (the same chunks the game picks from the seed). Animals by biome too: rabbits, wolves, foxes, goats, llamas, horses, donkeys, polar bears, pandas, parrots, ocelots, frogs, turtles, mooshrooms, camels and armadillos, under trees as well as in the open. In the water squid, glow squid deep down, cod, salmon, tropical fish, pufferfish, dolphins, nautili and axolotls swim about (fish flop and dry up on land), and bats flit in caves. Slimes and magma cubes come in three sizes, hop, and split when killed. Strays' arrows slow you, bogged arrows poison, parched arrows weaken, and husks make you hungry.
- **Drops from the game's loot tables.** What every creature drops now comes from the game's own tables: the rare iron, carrots and potatoes from zombies and the wither skeleton's skull only for a player's kill, looting raising the counts and the chances, and slime balls only from the smallest slimes.
- **Lighter creatures.** Creatures look at the blocks round them through a table worked out once per block, and chunks are found with a quicker hash: with thirty monsters about at night the server used a quarter of the CPU it did.
- **Difficulty, fixed.** `titan.toml` has a `difficulty` setting ("peaceful", "easy", "normal" or "hard"). It, and `pvp`, `fall_damage`, `spawn_animals` and `spawn_monsters`, now reach a world that already exists: a value changed in `titan.toml` is taken on at the next start (before, only a new world read them); `/difficulty` still changes it straight away and is kept. Operators can also use the difficulty button and lock on the game's options screen. Creeper and ghast explosions, skeleton arrows and shulker bullets now hurt by the difficulty as other monster hits do; cave spiders poison on normal (7 seconds) and hard (15), and wither skeletons wither.
- **Monsters in the dark, fixed.** Monsters now find caves and dark rooms: each try looks at every floor in a column near your height (not one random height), they come in small groups, there are twice as many tries, and monsters out of sight more than 32 blocks away wander off now and then (as in the game) so they no longer use up the room for new ones. New `titan.toml` files allow 20 monsters a player (was 5); an existing file keeps its number. Endermen and witches now come in the overworld's dark too, at the game's rates.
- **Spawners start sooner.** A spawner makes its first creatures a second after you come near (it could take up to forty seconds), and places them the way the game does, a level up or down included.
- **Ghast and blaze fireballs.** Ghasts open their mouths and shoot fireballs you can see; they blow up and set fires where they land, and hitting one sends it back (a ghast hit by its own fireball dies). Blazes shoot volleys of three small fireballs that burn.
- **Shulkers** sit in end cities, open up when a player comes near and shoot bullets that follow you and make you float. They drop shulker shells.
- **Phantoms.** After three days without sleep, phantoms come at night when you are under the open sky: they circle high and swoop down. They burn by day and drop membranes. The `spawn_phantoms` game rule turns them off.
- **Striders** walk on the nether's lava seas and drop string.
- **More redstone.** Tripwire hooks with string between them give a signal when something walks through. Target blocks give a signal for an arrow, stronger the nearer the middle. Sculk sensors hear steps and blocks changing within eight blocks and give a signal by how near. Pistons move slime and honey blocks with everything stuck to them (up to twelve blocks; slime and honey do not stick to each other).
- **Dragon respawning.** End crystals can be put on obsidian or bedrock (and blow up when hit). Four on the rim of the exit portal, one each side, after the dragon has been beaten, call it back: ten seconds later they go, the way home shuts, and a new dragon rises with new crystals on the spikes.
- **Vaults.** A trial chamber vault opens to a trial key (an ominous vault to an ominous key) and throws out a reward from the game's own tables; each vault rewards each player once (kept in `vaults.txt`).
- **Brushing.** A brush held on suspicious sand or gravel dusts it off in four strokes, then it gives up what was buried in it, from the archaeology table of the structure it is in, and turns back to plain sand or gravel.
- **Elytra.** Gliding works: jump with an elytra on and glide; landing ends it, and gliding is no fall. The elytra wears a point a second and stops one short of breaking. A firework rocket used while gliding pulls you along. Each end city's ship has its elytra in an item frame.
- **Item frames** (and glow item frames): put one against a block, right-click to put in what you hold and again to turn it, hit it to knock the item out and again to take the frame down. They are kept in `frames.txt`.
- **Eyes of ender fly.** Thrown into the air in the overworld, an eye of ender flies off towards the nearest stronghold (the same one the game would pick, from its rings), rising as it goes, and after four seconds drops to be picked up again, or (one time in five) breaks.
- **Piglin bartering.** Hand a piglin a gold ingot: it takes it, looks it over for six seconds, and throws out something from the game's own bartering table.
- **Faster and lighter.** Chunks the world generator makes are now kept on disk (`generated.bin`, about 6.5 KB a chunk, limited by the new `generated_cache_mb` setting, 256 by default) instead of being made again every time they drop out of memory, so players joining an area already made cost about a sixth of the CPU they did. The nether's and the end's generators are built only when someone goes there, and all of them are let go of while nobody is online. Memory with nobody online is down from 44 MB to 19 MB, after players leave from 61 MB to 25 MB, and the highest it reaches from 143 MB to 93 MB. See `docs/PERFORMANCE.md`.
- **Fishing.** Cast with a fishing rod; in water the bobber floats, and after 5 to 30 seconds (less with lure) a fish bites with a splash. Reel in then to land a catch from the game's own fishing loot (mostly fish, sometimes junk or treasure, more treasure with luck of the sea), flung to you with a little experience. The rod wears with each reel-in; the line snaps if you go too far or put the rod away.
- **Drowning.** Under water players run out of breath (the bubbles show), then drown two points at a time; respiration makes breath last longer and water breathing (or conduit power) stops it. The `drowning_damage` rule turns it off.
- **Potions and effects.** Players now have status effects, as in the game: regeneration heals, poison hurts (never past half a heart), wither and harming can kill, hunger and saturation work on food, resistance softens hits, strength and weakness change how hard you hit, fire resistance keeps fire and lava off, haste and mining fatigue change how fast blocks break, absorption gives golden hearts that take hits first, and speed, slowness and the rest are sent to the player's game as it expects. Effects show with their icons and run out on time.
  - **Brewing stands** brew as the game does, with all 292 of its recipes (read from its own data): blaze powder for fuel (twenty brews each), twenty seconds a brew, bottles shown in the stand and the progress in its window.
  - **Potions** can be drunk (by creative players too) and leave the bottle; **splash and lingering potions** are thrown and break on what they hit, giving their effects to players within four blocks (weaker further off) and hurting or healing creatures (the undead the other way round). Glass bottles fill from water.
  - **Food:** golden apples (and enchanted ones), rotten flesh, raw chicken, spider eyes, poisonous potatoes and pufferfish give their effects; honey cures poison; milk takes every effect away.
  - **`/effect give <player> <effect> [seconds] [level]`** and **`/effect clear <player> [effect]`**.
  - Not yet: effects on creatures (other than instant ones from splashes), lingering clouds, tipped arrows, beacons and conduits.
- **Minecarts and boats.** Put a minecart on a rail, or a boat or bamboo raft on water (or on land), right-click to get in and sneak to get out; hit one to break it and it drops itself (at once in creative). Minecarts run along the track as the game's do: down slopes and round bends, sped up by powered rails and stopped by unpowered ones, slowing as they go (much faster with nobody in them), and a rider walking forward sets a stopped cart off. Boats are steered by their rider, with their paddles shown to others. They are kept in `vehicles.txt`. Not yet: chest, hopper, TNT and furnace minecarts, chest boats, detector and activator rails working with carts, and creatures riding.
- **Sleeping.** Lying down in a bed at night (or in a thunderstorm) now shows: the player lies in it, the bed is taken, and others see them asleep. Once enough players have slept for five seconds (the `players_sleeping_percentage` rule, all of them to start with), morning comes, the weather clears and everyone gets up; the leave-bed button gets a player up early. Before, a click on a bed jumped straight to morning.
- **Monsters in the dark.** Monsters now come wherever it is dark as the game decides it: no light from blocks, and dark enough under the sky (outside only at night), at any height near the player, so caves and unlit rooms fill up. They appear 24 to 44 blocks away, and they come whatever the players' game mode (they did not come at all while everyone was in creative).
- **Trial spawners.** They now run trials as in the game: when players come within 14 blocks they wake, make 6 creatures (2 more for each further player), at most 2 at a time, one every two seconds; when all are beaten they throw out a reward for each player who took part (a trial key or useful things, from the game's loot tables) and rest for thirty minutes. They show the creature turning inside them.
- **Barrels, shulker boxes and ender chests** open and close with their animation and sound; trapped chests open with their own lid.
- **Vines and glow lichen** cling to the face that was clicked, instead of being placed as a floating block.
- **Minecraft 26.4.1.** Titan now speaks 26.4.1 (protocol 779), and saves worlds with its world version (5141). It is a bug-fix release: the game's blocks, items, registries, data and the packets the server sends are the same as in 26.4 (checked against the generated reports and the game's code), so worlds made with 26.4 are kept as they are, and 26.4 clients can still join through the version translator.
- **Game rules and difficulty.** `/gamerule` lists every rule of the game with its value, and shows or sets one (`/gamerule keep_inventory true`); `/difficulty` shows or sets peaceful, easy, normal or hard. They are kept in `gamerules.txt` in the world folder and are the same in every dimension; a new world takes `pvp`, `fall_damage`, `spawn_mobs` and `spawn_monsters` from `titan.toml`. Rules Titan acts on: advance_time, allow_entering_nether_using_portals, block_drops, fall_damage, fire_damage, immediate_respawn, keep_inventory, lava_source_conversion, max_block_modifications, mob_drops, mob_griefing, natural_health_regeneration, the two nether portal delays, pvp, random_tick_speed, reduced_debug_info, show_death_messages, spawner_blocks_work, spawn_mobs, spawn_monsters, tnt_explodes and water_source_conversion; the rest are kept for when Titan has what they control. Difficulty works as in the game: peaceful sends monsters away, stops hunger and heals; monsters hit for half plus one on easy and half as hard again on hard; starving stops at five hearts on easy, half a heart on normal, and kills on hard.
- **Dying drops what you carry.** Without `keep_inventory`, a player's items fall where they died and their experience is lost (before, everything was always kept).
- **Redstone dust and string can be placed** (their items are named differently from their blocks).
- **Grass under a block turns to dirt about once a minute, as in the game,** and all the slow changes of blocks near players (grass spreading, farmland drying, saplings) now run at the game's speed and follow `random_tick_speed`.
- **Redstone.** Power works as in the game: levers, buttons, pressure plates (the weighted ones count what stands on them), redstone torches, redstone blocks, daylight detectors (right-click for night mode) and observers give it; dust carries it fifteen blocks, joins up and climbs blocks the way the game shapes it (right-click a lone dot or cross to switch), and solid blocks pass strong power on. Repeaters wait their delay (right-click to change it) and lock from the side; comparators compare or subtract (right-click) and read how full a chest, barrel, hopper, dispenser or furnace is. Power opens doors, trapdoors and fence gates (iron ones too), lights lamps and copper bulbs, plays note blocks (right-click to tune; the block below picks the instrument), lights TNT, rings bells, powers rails, stops hoppers, and sets off dispensers (arrows, TNT, buckets, fire, spawn eggs, bone meal; anything else is thrown out) and droppers. Pistons push up to twelve blocks, break plants and other small things in the way, cannot move obsidian, bedrock or blocks that hold items, and sticky pistons pull back. Not yet: tripwire, target blocks, sculk sensors, the crafter, slime and honey blocks moving together, and minecarts.
- **Spawners.** Spawners now show the creature turning inside them, with their flames and smoke, and puff when they make something. Dungeons' spawners work too (only the ones in structures did before). A spawn egg used on a spawner changes what it makes, and used on the ground it makes its creature. Breaking a spawner gives 15 to 43 experience.
- **Particles.** Critical hits throw sparks (blue ones from an enchanted weapon), hard hits show dark hearts, creatures leave a puff of smoke when they die, villagers shake their heads or sparkle green, eyes of ender smoke as they go into a frame, and the dragon breaks up in bursts of light. `/particle` shows any of the game's particles, with a block, an item, or a colour and size for the ones that take them.
- **Logs folder.** Everything the server prints is also kept in `logs/latest.log`, with the date and time, where in the server it came from, extra detail the console leaves out, and any crash. The last run's log is packed into `logs/<date>-<n>.log.gz`; the newest 30 are kept.
- **The ender dragon.** When a player first comes to the End the dragon rises over the main island with its boss bar, and the crystals sit on top of the spikes. It circles the island, swoops at players and knocks them away, and lands on the exit portal now and then; a crystal near it heals it, and a hit crystal blows up. The head takes a hit in full, the rest of its body a quarter and a point. When it dies the exit portal opens, the dragon egg is left on top (the first time), everyone in the End gets its experience (12,000 the first time, 500 after), and an end gateway forms at the next of the twenty places round the island, in the game's own order for the world's seed. Step into a gateway to be taken a thousand blocks out to the outer islands, and from there back again. Whether the dragon is beaten is kept in `DIM1/dragon.txt`.
- **End cities.** The towers, bridges, fat towers and ships of the outer islands, laid out piece by piece as the game lays them out, with their chests of end city loot. Checked against the game's own code: the full list of pieces of five cities (44 to 89 each, all identical) and every block of five chunks through them. Not yet: shulkers.
- **The End.** Fill the twelve end portal frames of a stronghold's portal room with eyes of ender and the portal opens; step in and you stand on the obsidian platform the game makes at (100, 49, 0). The End's land is the game's own, checked block for block against it: the main island, the outer islands from its island noise, and its five biomes, with the obsidian spikes (the caged ones too) and their crystals' bedrock and fire, the arrival platform, the small floating islands, chorus plants and the gateways' frames. Endermen roam it. The way home is the exit portal on the main island, which takes you to your bed or the world's spawn; it stays shut until the dragon is beaten. The End is kept in `DIM1` of the world folder. 
- **Nether fortresses.** The bridges of nether brick, their crossings, stair rooms and broken-off ends, the blaze spawner's throne, and inside the castle the corridors, turns with their chests of the game's fortress loot, the balconies, the stair halls and the nether wart garden, laid out piece by piece as the game lays them out and set between heights 48 and 70. Inside a fortress its own monsters appear: blazes, wither skeletons, zombified piglins, skeletons and magma cubes. Checked against the game's own code: every piece of four fortresses (35 to 147 each, all identical) and every block of sixteen chunks through them.
- **Bastion remnants.** The ruined blackstone strongholds of the piglins, in all four layouts (treasure rooms, hoglin stables, housing units and bridges), assembled from the game's pools and worn by its processors, with their chests of bastion loot and their piglins and hoglins. Checked against the game's own code: the full list of pieces of five bastions (83 to 180 each, all identical) and every block of eleven chunks.
- **Nether fossils and the nether's ruined portals.** The bone fossils of the soul sand valleys (with the dried ghast the game leaves by half of them), and ruined portals of blackstone set in the nether's caves and over its lava sea. Checked block for block against the game's own code.
- **Structures follow the game more closely.** Pieces of assembled structures that wear away by their distance from the structure's start now do (the bastions' upper walls), pool pieces whose wear is written out in the pool itself are worn, and structures that cannot stand in a world's biomes are no longer looked for there, which makes chunks quicker to make.
- **The nether's creatures.** Groups appear near players in the nether as its biomes have them: zombified piglins, ghasts, magma cubes, piglins and endermen in the wastes, hoglins and piglins in crimson forests, endermen in warped forests, skeletons and ghasts in soul sand valleys, magma cubes and ghasts in basalt deltas. Zombified piglins and endermen leave you alone until hurt (and a zombified piglin's friends join in); ghasts and blazes float and strike from afar. Blazes and wither skeletons are ready for the fortresses. Not yet: piglins sparing players in gold, bartering, striders, and ghasts' fireballs as things you can see and hit back.
- **The nether's features.** Glowstone hanging from the roof, quartz, gold, ancient debris and the other ores, lava springs, fire and soul fire, mushrooms, crimson and warped forests with their huge fungi, roots, sprouts and weeping and twisting vines, and the basalt deltas with their columns, pillars, pools of lava rimmed with magma and blobs of basalt and blackstone. Checked against the game's own code: every block, with its properties, of 16 chunks of many seeds and all five biomes. Making them showed that springs were placed as falling fluid; they are now the source blocks the game makes, in the overworld too.
- **The nether.** Light a frame of obsidian (2 to 21 wide, 3 to 21 tall, as in the game) with flint and steel or a fire charge and it opens; stand in it (four seconds, or at once in creative) to cross over. The nether's land is the game's own, checked block for block against it (every block of 32 chunks of many seeds exact, all five biomes): netherrack hills and roof, the lava sea at y 31, its wide caves, soul sand valleys, crimson and warped forests and basalt deltas with their ground, and bedrock floor and roof. A trip goes to x and z divided by 8 (multiplied coming back) and comes out of the nearest portal the server knows within 16 blocks in the nether or 128 in the overworld; otherwise a portal is built there, on open ground if there is room, else on a platform of obsidian. Breaking a frame puts its portal out. Players in each world see only each other, chat and the player list cover both, and where you are is saved. The nether is kept in `DIM-1` of the world folder. Water poured there boils away, and lava runs faster and further there, as in the game. Dying there brings you back to the overworld.
- **Ancient cities.** Deep in the deep dark: the great central portal frame of reinforced deepslate, the walls, towers, halls, camps and ice boxes, worn and cracked as the game wears them, with sculk creeping over them, their shriekers and catalysts, and their chests of the game's ancient city loot. Checked against the game's own code: the full list of pieces of three cities (79 to 101 each, all identical) and every block of the chunks checked, except where the creeping sculk crosses into a chunk from the one next to it.
- **Skulls, banners and signs in structures face the right way** when their template is turned or flipped.
- **Trial chambers.** Deep under the ground, the copper and tuff halls with their corridors, chambers, stairs, intersections, vaults and supply chests, assembled from the game's pools with the start height and mob kinds the game picks for each. The land is hollowed round them as the game does it. Checked against the game's own code: the full list of pieces of three chambers (222 to 236 each, all identical) and every block of ten chunks. Their trial spawners make their mobs (strays, bogged and husks come as skeletons and zombies for now; breezes and slimes not yet); vaults do not open yet.
- **Assembled structures can start at a range of heights, by a named connector, and with pools that stand for others**, as the game's jigsaw does, ready for the ancient cities.
- **Trail ruins.** Buried in taiga, birch and jungle forests and old growth: the tower and the houses and roads round it, of terracotta, mud bricks and gravel, sunk fifteen blocks below the ground as the game sinks them, with the few blocks of suspicious gravel the game picks in each building. Checked block for block against the game's own code (14 of 16 chunks of two ruins exact; the other two differ in which few gravel blocks are suspicious). Brushing the suspicious gravel for its finds is not done yet.
- **Assembled structures place their air.** The newer kind of template piece the game uses clears the space it stands in, as the game's does (villages, which use the older kind, are unchanged).
- **Burning and mending.** Fire and lava set players alight: the flames show for everyone, and they keep burning (fifteen seconds after lava, eight after fire) until it runs out or water puts it out. Mending gear in hand, in the off hand or worn takes experience first, two uses mended a point.
- **Banners and wall hanging signs.** Banners stand on the ground, turned the way you face, or hang on a wall, and are kept with the world. Hanging signs can now hang from the side of a block too, across the wall as in the game.
- **Enchanting tables work.** Put in an item and lapis: the three offers, their level costs and the hinted enchantment are worked out as the game does it, with bookshelves round the table (up to fifteen) raising the best offer to 30 levels. Choosing one takes the lapis and levels, enchants the item (a book becomes an enchanted book), and the next offers change.
- **Enchantments work.** Sharpness, smite and bane of arthropods hit harder, knockback throws further and looting brings more drops; protection and feather falling take damage off; efficiency digs faster; unbreaking makes tools last; silk touch keeps ore, glass, grass, ice and the like whole; fortune gets more from ore. Enchanted and named tools now wear out as plain ones do.
- **Anvils and grindstones know enchantments.** An anvil puts the enchantments of a second item or an enchanted book onto the first (two of the same level make the next, ones that cannot go together are refused), with the game's prices and its rising cost for items worked again and again; renaming and repairing keep what is on the item. A grindstone takes everything but curses off, and an enchanted book with nothing left becomes a book.
- **Enchanted loot and trades.** Chests now hold enchanted books and enchanted gear where the game's loot tables enchant them (dungeons, temples, strongholds, mansions, end-game chests and the rest), chosen as the game chooses them from its own enchantment data. Librarians sell enchanted books, priced by how good the enchantment is, and armourers, toolsmiths, weaponsmiths, fletchers and fishermen sell enchanted gear at their higher levels.
- **Buried treasure.** On beaches, as rare as in the game (one chunk in a hundred where the biome allows): a chest of the game's buried treasure loot, down at the first stone below the sand, walled in where it would be open. Checked against the game's own code.
- **Loot in dungeon chests.** The chests of monster rooms now hold the game's dungeon loot, and their spawners make zombies, skeletons or spiders as the game picks.
- **Off-hand swings are shown.** Other players now see the off-hand arm swing when someone places or uses what they hold there.
- **Villagers trade.** A village's villagers take the job of a workstation near them (a composter makes a farmer, a lectern a librarian, and so on for all thirteen) and look the part, in their village's clothes. Right-click one to trade: the offers come from the game's own trade lists, picking a trade fills in the price from your inventory, each offer runs out after its uses and comes back twice a day, and trading brings the villager up through its five levels with new offers at each, and gives you a little experience. Villagers without a job shake their heads. Trades that need enchantments, maps or potions are left out for now. Jobs, levels and offers are saved with the villagers.
- **Structures are guarded.** Woodland mansions have their vindicators and evokers (and allays), ocean monuments their three elder guardians with guardians round them, swamp huts their witch and black cat, pillager outposts their pillagers, and ocean ruins their drowned. Vindicators swing hard, pillagers shoot, evokers, witches and guardians strike from a distance. They drop what the game's do (an evoker its totem of undying, an elder guardian a wet sponge).
- **Spawners work.** The spawners of monster rooms (zombies, skeletons or spiders), mineshafts (cave spiders) and strongholds (silverfish) make one to four of their creature every 10 to 40 seconds while a player is within 16 blocks, unless six are about already. A broken spawner makes no more.
- **Creatures of structures are kept.** Villagers, golems, cats, a mansion's evokers and the rest no longer vanish when players walk away or come back fresh: they wait where they were, hurt or not, and are saved with the world (`creatures.txt`), so they last across restarts. One that is killed stays dead.
- **Compression on by default, where it helps.** Players over the internet now get compressed packets (`compression_threshold = 256`), which cuts what they download to about a quarter. Players on the same machine or the local network are still sent plain, since there it only costs CPU (`compress_local = true` compresses them too). Chunks sent to several players are compressed once and shared, and the link the server keeps for players on older versions is never compressed twice. An existing `titan.toml` keeps its own setting.
- **Fixed: clients on other versions were turned away** with "Your client does not have the data for Minecraft 26.4". A client that does not have 26.4's built-in data is now sent every registry in full (biomes, dimensions, damage types and the rest), which is what older clients need. Checked with a 1.21.4 login that goes through configuration and receives chunks.
- New settings in `titan.toml`: `default_gamemode`, `hunger`, `fall_damage`, `item_despawn_seconds`, `spawn_animals`, `spawn_monsters`, `animals_per_player`, `monsters_per_player`. An existing file keeps working; delete it (or add the lines) to see them.
- **Clear disconnect reasons.** When the server drops a player it now tells them why on their screen and prints the same in the console, instead of a bare "Disconnected". For players on other versions, a packet that cannot be translated is skipped and reported with its number rather than costing them the connection.
- **Woodland mansions.** In dark forests, as rare as in the game: the three-floor house laid out on the game's grid, with corridors winding from the entrance, rooms of one, two and four cells chosen from the game's sixty-odd room templates (bedrooms, libraries, the chess room, the spider room, the secret rooms and the rest), the walls and windows round the outside, the stair up to the smaller third floor and the roofs. Chests hold the mansion's loot, and the house stands on cobblestone down to the ground. Checked block for block against the game's own code (every chunk of two mansions; the only differences are fences and panes joining across chunk borders). The evokers, vindicators and allays are noted but not yet spawned.
- **Templates flipped both ways, and stairs, fences, panes and walls shaped as the game shapes them.** Template blocks can now be mirrored north for south as well as east for west (with the game's rules for stairs, doors and rails), rails turn with the template, and walls and glass panes now join their neighbours and rise to full height under blocks, including where one template meets another.
- **Ocean monuments.** In deep oceans with only ocean round them: the prismarine building with its wings, entrance arches, walls and roof, a grid of rooms three floors high joined and closed off at random as the game does it, rooms of one, two and four cells (wet sponges in the top ones), the core room with its eight blocks of gold, the penthouse and wing rooms with their sea lanterns, pillars down to the sea floor, and the water drained from inside down to sea level. Checked block for block against the game's own code (14 of 16 chunks of four monuments exact; the other two differ only where the checking harness cannot spawn a mineshaft's minecart). Elder guardians are noted but not yet spawned.
- **Plugin timers.** `schedule(id, delay, period)` calls a plugin's `on_timer(id)` after a delay and, if asked, again and again; `cancel_timer(id)` stops it. The example plugin now shares a tip every five minutes.
- **More for plugins.** New events: right-clicking a block, any command before it runs (either can be stopped), moving into another block, dying, respawning and the server stopping. New calls: teleport, set a game mode, give items, show text above the hotbar, a player's position, the block at a place (in full), whether a player is an operator, the time of day, and storage that lasts across restarts (`plugins/<name>.data`). The example plugin now has homes (`/sethome`, `/home`) and lets only operators use `/kill`.
- **WebAssembly plugins.** `.wasm` files in the `plugins` folder are loaded at start (and by `reload`). Plugins can add commands (shown in `/help` and tab completion, optionally for operators only), greet players, stop chat messages, keep blocks from being broken or placed, change blocks, run commands, kick players and act once a second. They run in a small sandboxed interpreter with a budget for each call, so a broken plugin cannot freeze or crash the server. A guide is in `docs/PLUGINS.md`, with an example plugin written in Rust in `plugin-example/`. `/plugins` lists what is loaded; `plugins = false` in `titan.toml` turns them off.
- **Strongholds.** All 128, on the game's rings round the middle of the world, each moved to a nearby preferred biome as the game moves it. The stair down, corridors, turns, prison halls, crossing rooms (with their fountain, pillar or library-style balcony and chest), five-way crossings, chest corridors, libraries short and tall with their chests and chandeliers, and the portal room with its lava, silverfish spawner and end portal frames (and, one time in a trillion, a lit portal). Doors of wood, iron (with buttons) and bars, cracked, mossy and infested bricks. The land is filled in round them as the game fills it. Checked block for block against the game's own code (23 chunks of three strongholds, every kind of room).
- **Blocks drop when what holds them goes.** Grass, flowers, ferns, saplings, crops, carpets, rails, pressure plates, redstone, candles, mushrooms, sugar cane, cactus and the like now pop off and drop when the block under them is broken, as torches, signs and doors already did. Crops need farmland and nether wart soul sand, as in the game.
- **No more starting inside leaves or snow.** The spawn search counted flowering azalea leaves and azalea bushes as open air and powder snow as firm ground, so a new world could put you inside them. It now looks much further out for land on worlds that are mostly sea, and a player file saved in another world (one remade with a new seed) no longer puts that player where they were in the old one.
- **A clearer /help.** Commands are grouped by topic (chat, player, world, server, admin), one line each, with only those the player may use; `/help <command>` shows one in full with its other names, and `/help <topic>` one group. The console shows the whole list at once.
- **Faster terrain.** Shaping the land is about a quarter quicker (whole chunks about 15%), with the same blocks as before, checked against the game.
- **Console commands and operators.** Commands can be typed in the server window, as on Paper. Operators (in `ops.txt`, made with `op <name>`) may use every command; other players only those in `public_commands`, and they are offered only those in chat and `/help`. New commands: `op`, `deop`, `ops`, `kick`, `ban`, `pardon`/`unban`, `banlist`, `whitelist on|off|add|remove|list|reload`, `msg`/`tell`/`w`, `r`, `broadcast`, `save-all`, `reload`, `plugins` and `stop`. Bans and whitelist changes are saved to their files straight away.
- **Fuller console messages.** A "Done (0.008s)!" line at start, each player's address, entity id and position when they log in, who ran which command (`log_commands`), private messages, kicks, and a "Can't keep up!" warning when ticks fall behind (`slow_tick_warning_ms`). Players are told the server is closing before it stops.
- **New settings are added to `titan.toml`.** A file from an older Titan gets the new settings written in, keeping its values. New settings: `public_commands`, `log_commands`, `enforce_whitelist`, `slow_tick_warning_ms`.
- **Mineshafts.** Abandoned mineshafts under the land, and the dark oak ones of the badlands that rise toward the surface: a room hollowed out, corridors propped with fences and beams, crossings, stairs, rails, torches, cobwebs, cave spider spawners in cobweb-choked corridors, log pillars down to the floor of caves and chains up to their roofs, and rails with chest minecarts. Checked block for block against the game's own code (twenty-odd chunks, both kinds).
- **Structures overlap as in the game.** Where several structures of one kind reach a chunk, they now share one random and are placed in the game's own order, so the blocks of each match where they cross.
- **Ruined portals.** All six overworld kinds: on land, half buried in desert sand, overgrown with vines and leaves in jungles, hung with vines in swamps, inside mountains, on the sea floor, and underground in a hollow of their own, one in twenty a giant one. They are worn as the game wears them (cracked and mossy bricks, bricks worn down to stairs and slabs, crying obsidian, missing gold, lava cooled to magma or put out in the cold), netherrack and magma spill over the ground round them and drip below, and the chest holds the portal's loot. Checked block for block against the game's own code (twenty portals, every kind, plain and giant, flipped and turned).
- **Ocean ruins.** Sandstone ruins in warm seas and stone-brick ones in cold, small or large, the large ones often with a cluster of small ruins round them. Blocks are missing as the game leaves them out, a few blocks of sand or gravel are suspicious, and the chests hold the ruins' loot. Checked against the game's own code (six chunks; one gravel block differs in one clustered ruin). The drowned that guard them are not spawned yet.
- **Fixed: grass, flowers and trees spoiling villages and camps.** Plants placed by the chunks around a structure were laid over its blocks: grass inside houses and on paths, blocks missing where a neighbour's tree reached in. A structure's blocks now win over what the chunks around put in their place, and a plant left standing on a floor, path or roof is removed.
- **Fixed: no arm swing when placing grass, flowers or saplings.** The server let these be planted on any block, while the game client only swings the arm (and the game only allows it) on soil. The server now follows the game's rule: grass, ferns, flowers, saplings and bushes on dirt, grass, podzol, farmland, moss, mud and the like; dead bushes and dry grass also on sand and terracotta.
- **`/version` says more.** It now shows the Minecraft version and protocol, whether other versions are accepted, the kind of world and view distance, players online, how long the server has been running and what it was built for.
- **Igloos and shipwrecks.** Igloos stand in snowy places, half of them with the ladder down to the room below (and its chest, villager and zombie villager). Shipwrecks lie on the sea floor or washed up on beaches, in the game's twenty shapes and its kinds of wood, with their supply, map and treasure chests. Their blocks take in the water they lie in, and stairs and fences are shaped by their neighbours as the game shapes them. Checked against the game's own code.
- **Villages are lived in.** A village's villagers, cats, iron golem and penned animals (and the zombie villagers of an abandoned one) appear where the game puts them, when a player first comes near. New creatures for this: villagers, iron golems, cats and horses, which wander like the animals do. Villagers do not trade yet, and like all creatures they are not kept when the server stops: a village is peopled afresh each time.
- **Pillager outposts and abandoned camps.** Both are assembled from their template pools like villages: the outpost's watchtower (sometimes overgrown) with its tents, cages and targets, kept away from villages and as rare as in the game; and the camps of 26.4, a tent and a campsite in forests, jungles, taiga and savanna, with the tree that stands by some. Layouts and blocks checked against the game. The pillagers themselves are not spawned yet. The extra templates add about 0.6 MB.
- **Chest loot.** The chests, barrels and dispensers of generated structures (pyramids, temples, village houses) now hold loot from the game's own loot tables. A container is filled the first time it is opened or broken, by a roll that follows from the world's seed and where it stands, so nothing is stored for chests nobody has found. Items the game would enchant come plain for now.
- **Villages.** Plains, desert, savanna, snowy and taiga villages are generated. A village is assembled the way the game assembles it, from the same pools of about 480 template pieces: the meeting point, streets that follow the ground, houses, farms, lamp posts, wells, and the trees, flowers and hay or melon piles some pieces are. Mossy and cracked variants, paths bridged with planks over water and the crops on farms come out as in the game, and the land is shaped under the buildings as the game shapes it. Checked against the game's own code: the full list of pieces on eight villages of all five kinds (48 to 173 pieces each, all identical) and block for block on chunks of each kind. Villagers do not trade yet. The templates add about 0.6 MB to the program; they are kept compressed and only the ones a world uses are unpacked.
- **Desert pyramids and jungle temples.** Both are built as the game builds them, in the same places and facing the same way, across every chunk they cover: the pyramid with its towers, the chamber with four chests over the TNT trap, and the buried room with suspicious sand; the temple with its mossy walls, tripwire traps, dispensers, lever puzzle and two chests. Checked block for block against the game's own code (the only differences are a few roof blocks the game itself places differently on every run).
- **Structures, first step: swamp huts.** The groundwork for structures is in: where each kind may start (the game's grid of places, by seed), the biome check, laying out pieces, and putting a structure's blocks into every chunk it reaches. The first structure built on it is the witch's hut in swamps, which stands where the game puts it, facing the same way, block for block (8 huts on 5 seeds checked). The witch and her cat are not spawned yet. Where the game's result depends on which chunk happens to be made first, Titan always uses the chunk the structure starts in, so a world is the same however it is explored.
- **Structure templates.** Titan can now read the game's ready-made block shapes and stamp them into the world, turned any of four ways, with water running into blocks that hold it. Built on that: **sulfur springs** in the sulfur caves, **desert wells**, and **fossils** underground (bones with coal or diamond ore). With these, every feature the overworld's biomes list is generated; only structures remain. Checked block for block against the game's own code. The suspicious sand under a well has no loot yet.
- **Ice crevasses and sulfur pools.** The ice caves get their crevasses: winding cracks in the floor with water at the bottom and brittle ice along the rim. The sulfur caves get their pools of water edged in sulfur, with potent sulfur under them. Checked block for block against the game's own code.
- **Coral reefs.** Warm oceans now have them: coral trees, claws and rounded reefs in all five colours, with coral, coral fans and sea pickles growing on the blocks. Checked block for block (and state for state) against the game's own code.
- **The deep dark.** Sculk now covers it: patches spread out from where they start, turning stone to sculk with veins round the edges, and leave sculk sensors, shriekers and catalysts behind; loose sculk veins cling to the cave walls elsewhere. Checked block for block (and state for state) against the game's own code.
- **The dappled forest.** Red, orange and yellow poplars grow there: a straight trunk with a ring of short branches, a diamond-shaped crown, leaf litter underneath and shelf mushrooms on the trunk. Fallen poplars lie about with mushrooms on them. Checked block for block against the game's own code.
- **Lush caves.** Moss covers the floors and ceilings with azaleas, moss carpets, grass and cave vines on it; clay patches and pools hold small and big dripleaves; azalea trees stand on the surface above with rooted dirt down to the cave and roots hanging from its roof. Checked block for block against the game's own code, alone and together with every other feature.
- **The pale garden.** Pale oaks now grow there, with patches of pale moss, moss carpets that climb the walls beside them, moss hanging from logs and leaves, and creaking hearts inside some trunks. Checked block for block against the game's own code, on single trees and on whole chunks.
- **Fixed: farming did nothing.** Tilling, planting, crop growth and crop loot used block data that only some blocks have, so hoes and seeds silently failed. They now work, checked by a test that tills, plants and feeds a crop with real clicks.
- **Saplings grow into trees** on their own or with bone meal, if there is room above them.
- **Grass spreads** onto dirt beside it and dies under solid blocks; **farmland** soaks near water, dries out away from it, and is trampled back to dirt when jumped on.
- **Fire.** Flint and steel lights it; it burns for a few seconds, may take wood, leaves or wool beside it, and goes out. Standing in fire or lava hurts (lava did nothing before).
- **Skeletons** keep their distance and shoot arrows; they burn in daylight like zombies.
- **Breeding.** Feed two cows or sheep wheat, two pigs a carrot, potato or beetroot, or two chickens seeds, and they have a baby, which grows up in time (faster if fed). Babies drop nothing.
- **Creepers and spiders** join the zombies at night. A creeper swells and hisses when it gets close and explodes if you do not get away; it calms down if you do. Spiders bite. Neither burns in daylight.
- **TNT.** Flint and steel lights it; after its fuse it blows a hole the way the game does (tough blocks hold, obsidian is untouched), drops what the blocks drop, hurts and throws back players and creatures, and sets off other TNT it catches.
- **Leaves wither** once the tree's logs are gone, dropping saplings, sticks and apples as leaves do. Leaves a player places stay.
- **Shulker boxes keep their contents** when broken and put down again.
- **Hoppers move items.** A hopper passes items into the chest, barrel or furnace it points at (fuel from the side, things to cook from above), takes them from the container above it (a furnace's results too), and picks up items lying on top.
- An anvil mends tools and armour with their material (iron with iron ingots, and so on), using only as much as the job takes.
- The bed you slept in is remembered across restarts.
- **Lighter.** Making the land around a new player takes about a quarter less CPU (25 s down to 18 s for 289 chunks) and the server holds about 5 MB less with a player online. Block changes and creatures' movements are sent only to players near enough to see them. Details in `docs/PERFORMANCE.md`.
- **Sand and gravel fall** (also concrete powder and anvils): when put over nothing, or when what held them is taken away. They show as falling blocks and stack where they land.
- **Farming.** A hoe tills dirt and grass into farmland (wet if water is near); wheat seeds, carrots, potatoes and beetroot seeds plant on it; crops grow on their own, and bone meal hurries them.
- **Beds.** Sleeping in a bed at night skips to morning, and the bed becomes where you come back to after dying (until the server restarts).
- **Spawn point fixed.** The world's spawn was measured before trees were added, so it could be inside a trunk or under the ground of a tree. It is now picked from the finished land: open ground with nothing over it.
- Creatures and players cry out when hurt and when they die.
- Blocks can be placed onto short grass, ferns, thin snow and the like, taking their place.
- **Workstations make things.** The stonecutter cuts every recipe the game has; the smithing table upgrades diamond gear to netherite, keeping its wear; the grindstone joins two worn tools; the anvil joins two tools or renames an item, for levels. Clients are now sent the stonecutter's recipe list and what fits in smithing and furnace slots. Still to come: enchanting, anvil repairs with raw materials, armour trims, looms and maps.
- Nobody starts inside the ground any more: a player whose saved place is now inside blocks is lifted to the first open spot above it.
- Blocks can no longer be placed inside a player (glass, leaves, slabs and other see-through blocks used to slip through). Anvils turn sideways to the player, as in the game.
- **More blocks open their window.** Barrels, shulker boxes, dispensers, droppers, hoppers, brewing stands, crafters and trapped chests keep what you put in them; ender chests hold each player's own items; blast furnaces and smokers cook their own recipes at double speed. Anvils, grindstones, stonecutters, looms, cartography tables, smithing tables and enchanting tables open and take items, which come back when the window is closed, but do not make anything yet. Hoppers do not move items yet and brewing stands do not brew.
- **Mangrove trees** now grow in mangrove swamps: the branching trunk, roots (muddy ones in mud), moss on the roots, hanging vines and propagules. Checked block for block against the game's own code.
- **Cherry trees** now grow in cherry groves, with pink petals under them. Checked block for block against the game's own code. Chunks already made keep what they have; new ones get the trees.
- Your own skin now shows its outer (3D) layer: the server never told your own game which layers you have.
- New logo: a block moon with a ring. It is also the default icon in the server list.
- Releases are quicker: builds run alongside the tests. `cargo build --profile quick` rebuilds in seconds for trying a change.

## December 2026: other versions can join
- **Multiversion.** Clients on Minecraft 1.16 to 26.3 can now join. The translation core of the Multiversion plugin is built into the server as the `titan-multiversion` crate: a client that is not on 26.4 is logged in in its own version and every packet is translated both ways, inside the server, with no extra port or process. `multiversion = false` in `titan.toml` turns it off; `allowed_versions` chooses which versions may join (`"*"`, a version, a family such as `"1.21.*"`, or a range such as `"1.21.5-26.3"`). Online mode works for them too: their account is checked in their own version and handed to the server.
- Middle click in creative picks the block you point at (or a creature's spawn egg): it selects the item if it is in the hotbar, fetches it from the bag, or makes one.
- Titan is now licensed GPL-3.0-only, the same as Pumpkin.

## December 2026, after 0.80
- Leaves no longer always drop a sapling. Drops now follow the game's loot tables properly: chances (a sapling from one leaf in twenty, sticks from one in fifty, flint from gravel one time in ten), amounts (4 to 5 redstone, 4 to 9 lapis, 3 books from a bookshelf, 4 clay balls), state (wheat gives wheat only when ripe, snow gives one snowball a layer), and the right tool (stone, ores and snow drop nothing without it).
- Sounds and animations other players need the server for: a breaking block's particles and sound, a chest's lid and its open and close sounds, the burp after eating, and animals and zombies making their noises now and then.
- Creatures move with ordinary move packets, which the client animates as walking, with their exact position sent now and then.
- Pathfinding: creatures find a way round walls and up and down single steps (a short search over the blocks near them) instead of walking in a straight line and giving up, and try another way when blocked.
- Releases: `main` is now moved forward by a GitHub workflow when the tests pass on `dev`, which also builds Windows and Linux downloads. No more version tags (see docs/BRANCHING.md).

## v0.80.0
Fixes from testing 0.79 on a real client.
- Fixed: most blocks could not be broken in survival, and crafting tables never opened. The server only knew the names of blocks with properties (stairs, logs, chests); plain blocks such as stone, dirt, planks, ores and the crafting table had no name, so the mining time, the drop, the ore experience and "is this a crafting table" all failed for them. Every block is now known by name. Earlier tests used grass, which happened to work.
- A chest or furnace with no recorded contents (made by the terrain or by an older version) now opens empty instead of not at all.
- Dropped items fly as in the game: a broken block's drop pops up and out a little, a thrown item (Q, or clicking outside a window) leaves your hands the way you are looking, and both fall, slide and settle. The server follows the same flight, so pickup happens where the item really is.

## v0.79.0
Less memory while exploring. Measured with one player joining a new world (289 chunks made): the peak fell from 107 MB to 66 MB, with the same CPU time and identical terrain.
- The terrain generator keeps each chunk's raw terrain as runs of the same block up each column instead of one number per block (196 KB a chunk before; about 14 KB now).
- What features change in each chunk (trees, ores, water, plants) is kept as runs too, with repeated writes to the same block dropped: 21 MB for a player's surroundings before, under 4 MB now.
- Two measuring tests are included (`vanilla_memory`, `vanilla_sizes`).

## v0.78.0
Creatures and fighting rebuilt on the game's rules.
- Creatures now have real motion: gravity, falling and landing, floating in water, and stepping up one block. A hit throws them back and up and they slide to a stop, instead of jumping half a block. They no longer walk off drops of more than a block, but can be knocked off one.
- A creature cannot be hurt again for half a second after a hit, and neither can a player.
- Weapons use the game's numbers: damage and recovery time by weapon (a sword recovers in 0.625 s, an axe in about a second, a fist in a quarter). Swinging before the weapon has recovered does as little as a fifth of the damage; a full swing while in the air is a critical hit (half as much again).
- Armour works: what you wear reduces a hit by the game's formula (full iron lets 46% of a zombie's hit through).
- Players can fight each other in survival (`pvp = true` in `titan.toml`, the default; set it to `false` to stop that).
- Drops come in the game's amounts: 1 to 3 porkchops or beef, 0 to 2 leather, feathers or rotten flesh.

## v0.77.0
The inventory and container code is rebuilt on the game's own rules.
- Every click in a window (your inventory, chests, crafting tables, furnaces) is now worked out by the server exactly as the game does it, a port of the game's click logic: left and right click, shift-click (including crafting everything at once and sorting fuel and ore into a furnace), number keys and F, double-click gathering, dragging a stack across slots, Q over a slot, middle-click in creative, armour slots that take only armour, and the fuel slot that takes only fuel. Before, the server believed whatever the client said each slot held, which went wrong whenever the two disagreed.
- If the client's own guess differs from the server's result, the server sends the window as it really is. Items can no longer be invented by a dishonest client.
- After every right-click on a block the server now says what that block and the one beside it are, as the game does, so a refused placement no longer leaves a ghost block; in survival the hand's count is sent back too.

## v0.76.0
Fixes from the first real-client test of 0.75.
- Fixed: breaking blocks in survival was refused almost everywhere on generated terrain (the block came back). The time check looked the block up only in chunks the server happened to have in memory, which is a small part of what a player sees. Introduced in 0.72.
- Fixed: animals and zombies rarely appeared, for the same reason; the chunk a creature wants is now loaded in the background.
- Hits now look and sound right: hurting an animal or zombie, and being hurt yourself (by a fall, the void, a zombie or `/kill`), sends the game's damage event, which plays the hurt sound, the red flash and the flinch. Before, only the hearts changed.
- Knockback: a zombie's hit pushes you back and up; hitting a creature knocks it back half a block.

## v0.75.0
- Four more end-to-end tests against a running server, all passing: a furnace smelting raw iron with coal and showing the ingot; dying (`/kill`), the death screen, and respawning with full health and the world sent again; placing a sign, writing on it with the packet as the game encodes it, and another player receiving the text; and survival placing using the block up, with Ctrl+Q then throwing the two that are left of three.

## v0.74.0
- Three new end-to-end tests drive a running server the way a client does: placing, opening and filling a chest and finding the item still there; crafting planks in the inventory grid; and digging in survival (too early is refused, on time breaks the block, the drop appears and walking to it puts it in the hotbar). All pass.
- Fixed: being teleported while in the air (by `/tp` or on respawn) could count as a fall and hurt you.

## v0.73.1
- Only creative players can set inventory slots directly; a survival client sending that packet is ignored.

## v0.73.0
Inventory logic brought in line with what the client assumes the server does.
- Placing a block in survival now uses it up on the server too (before, the client's count went down but the server's did not, so chests and rejoining showed the old number).
- Filling and emptying a bucket in survival swaps the bucket in your hand.
- Q drops one item and Ctrl+Q the stack, on the ground in front of you (they used to vanish for you but stay in the server's copy). F swaps the hand and off hand.
- The item on the cursor in your own inventory is now remembered, so an enchanted or named item keeps its data when you put it down; clicking outside a window throws the cursor's item on the ground; closing a window gives the cursor's item back.

## v0.72.0
An audit of every packet against the game's own encoder and decoder, plus mining times.
- Fixed: text written on a sign was read in the wrong order (the game sends the four lines first and the side last), so sign editing did not work with a real client.
- Fixed: letting go of food did not cancel eating (the "release" action is number 6 in 26.4, not 5).
- Fixed: in survival, things that break at once (grass, flowers, torches) did not break: the server waited for a "finished digging" packet the client never sends for them.
- Mining now takes the game's time for the block and the tool in hand (stone 7.5 s by hand, 0.3 s with a diamond pickaxe; obsidian 41 s with an iron pickaxe), from the game's hardness and tool data. A break that arrives too early is refused, and bedrock cannot be mined.
- All 44 packets the server sends in play are now decoded by the game's own decoder with the right values (2 need a loaded data pack and are checked by layout only), and 24 packets the client sends are pinned as test fixtures written by the game's own encoder (`crates/titan-protocol/tests`).
- Memory used while exploring is handed back after 8 seconds of quiet instead of 20.

## v0.71.0
- Tools wear out in survival: each block mined costs the pickaxe, axe, shovel, hoe or shears one use (a sword two), and each hit on an animal or zombie costs a sword one (other tools two). The durability bar shows, and at the last use the tool breaks for everyone to see. Durability comes from the game's item data (84 items). Tools that carry other data, such as enchantments or a custom name, are not worn, since the server does not read that data.

## v0.70.0
- Experience: killing animals (2 points) and zombies (5), and mining coal, lapis, redstone, quartz, diamond and emerald ore in survival earn points; the bar and level use the game's formulas. Points are saved with the player (`XpTotal`, `XpLevel`, `XpP` in the player file) and lost on death. No orbs yet (points go straight to you), no smelting experience, and enchanting is still to come. New command `/xp <player> <points>`.

## v0.69.0
- New commands: `/give <player> <item> [count]` (up to 2304 at a time, split into full stacks, with the game's item names) and `/kill [player]`. They are in `/help` and tab-complete.

## v0.68.0
- Every packet added since 0.47 now has a sample that the game's own decoder reads with nothing left over (see docs/VERIFYING.md). This found no mistakes.

## v0.67.0
- Chests and furnaces can no longer be used to copy items: a click that would leave more of any item than there was is refused and the window is shown again as it was (creative mode is exempt). The click handling is split into pieces that are tested on their own.

## v0.66.0
- Furnaces: place one, put in an ingredient and fuel, and it smelts the game's 73 furnace recipes (iron, gold, copper, sand, food and so on) with the game's burn times (coal 1600 ticks, planks 300, lava bucket 20000). The flame and arrow show progress, the block lights up while burning, contents and progress are kept when the server restarts, and breaking it in survival drops what is inside. Blast furnaces, smokers and campfires are not in yet; furnaces cook only while their chunk is loaded.

## v0.65.0
- Crafting: the 2x2 grid in your inventory and the crafting table (right-click one) make everything the game's shaped and shapeless recipes do (1,223 recipes; tags such as any planks work). The result appears as you fill the grid; take it and the ingredients go. Items left in a grid come back to you when you close the window. Special recipes (banners, fireworks, repairs, dyeing) and furnaces are not in yet. As with chests, moves are trusted as the client reports them.

## v0.64.0
- Zombies: they appear in the dark (underground at any time, outside at night; torches do not count yet), notice you from 24 blocks, chase you and hit for 3 points about once a second. Up to 5 per player. Sunlight removes them. Hit them to kill them; they drop rotten flesh. Survival and adventure players only; the damage reaches your connection within a quarter of a second.

## v0.63.0
- Animals: pigs, cows, sheep and chickens appear in small groups on grass near players (up to 12 per player), wander about, flee when hit and drop meat and the like when killed (hit them in survival or creative; swords and axes hurt more). They walk on whole-block heights, step up one block, and avoid water. They are not saved and vanish when you leave the area. No breeding, shearing, baby animals or sounds from the server yet.

## v0.62.0
- Hunger and food: sprinting, jumping, healing and taking damage use up saturation and then food; with a well-fed stomach (18 or more) health comes back, with an empty one you starve down to half a heart. Hold right-click on food (the game's own list: 44 foods) for 1.6 seconds to eat it. Stack sizes now come from the game, so ender pearls stack to 16 and tools do not stack. Survival players only.

## v0.61.0
- Survival health: falling more than three blocks hurts (one point per extra block, none into water), the void below the world hurts, health comes back by itself (one point every four seconds), and dying shows the death screen. Press Respawn to return to the world spawn with full health; the inventory is kept. Food is fixed at full. Creative and spectator players cannot be hurt. The new packets (health, death, respawn) are checked against the game's encoder.

## v0.60.0
- Hanging signs: place one on the underside of a block (it hangs from a chain if you clicked one), write on it like any sign, and the text is kept. Wall hanging signs are not placeable yet.

## v0.59.0
- Dropped items: in survival mode a broken block leaves an item where it stood (what the game's loot tables give by hand: stone gives cobblestone, grass gives dirt, glass and ice give nothing), and a broken chest drops everything inside. Walk near to pick it up (hotbar first, stacking up to 64); items vanish after five minutes, and players joining later see what is lying around. Counts, chances, tool needs and falling are not modelled yet. The server now reads the held item from the player's inventory, so picked-up items can be placed. Packets checked against the game's encoder.

## v0.58.0
- Double chests: a chest placed beside a single chest facing the same way joins it (sneak to stop that), and opening either half shows one six-row chest with both halves' contents. Joining follows the game's own rules.

## v0.57.0
- Chests: place one (it faces you), right-click to open it, move items in and out (also inventory clicks in survival), and the contents are kept when the server restarts (`blockentities.json`). Breaking a chest empties it. Single chests only: two side by side do not join into a double chest, and items do not drop. Moves are trusted as the client reports them, like creative mode. The packets are checked against the game's own encoder.

## v0.56.0
- Player data is saved as `playerdata/<uuid>.dat` in the game's NBT format (position, rotation, game mode, inventory by item name, count and slot), so Paper and the game can read it. Items keep their extra data (names, enchantments) in a Titan-only field. Older Titan player files are still read and replaced on the next save. Item names and slot numbers are checked against the game's own registry.

## v0.55.0
- `level.dat` and `data/minecraft/world_gen_settings.dat` (seed and dimensions) are written for worlds made with the game's generator, so Paper and the game open a Titan world with the same seed. A world that already has them (a Paper world) is never overwritten, and Titan uses the seed in it. The level data is checked with the game's own parser.

## v0.54.0
- Faster terrain: the noise code no longer calls the maths library for every floor (about 8% less time per new chunk, identical output). Profiling shows the rest is mostly the game's own noise sums; a speed test (`vanilla_speed`) is included.

## v0.53.0
- `online_mode` now defaults to `true`: players are checked with Mojang. Existing `titan.toml` files keep their setting; set `online_mode = false` for LAN play or the test bot.
- Saved chunks now carry their real biomes, so Paper and the game show the right colours in edited areas.

## v0.52.0
- Worlds are saved in the game's own format: `world/region/r.X.Z.mca` (Anvil, data version 5136), so vanilla and Paper region files load in Titan and Titan's saves load in them. Older `.titan` region files are read and converted. Checked against the game's own region reader. Not shared yet: `level.dat`, player data, entities, other dimensions, biomes in saved chunks (see docs/WORLD.md).

## v0.51.0
- Access files: `whitelist.txt` (used when `whitelist = true` in `titan.toml`) and `banned.txt`, one player name per line, written on first start. Refusal messages are in `lang.toml`.

## v0.50.0
- Language file: `lang.toml` is written next to `titan.toml` on first start. Join and leave messages, the server-full and already-online messages, kick reasons, the chat slow-down notice and the common command errors can be translated or reworded there. Missing lines fall back to English, so old files keep working.

## v0.49.0
- Signs: they can be placed (standing, turned the way you face, or on a wall), the editor opens when you place one or right-click it, the text is shown to everyone and kept when the server restarts (`blockentities.json` in the world folder), and breaking a sign removes its text. Hanging signs are not placeable yet.

## v0.48.0
- Other players now show what they hold and wear: the item in their hand (following their hotbar selection), the off hand, and helmet, chest plate, leggings and boots. New arrivals see what everyone already wears.
- Player data (position, game mode, inventory) is now also saved every autosave (`autosave_seconds`), not only when a player leaves, so a crash costs at most one interval.

## v0.47.0
- Players now come back where they left: position, the way they were looking, game mode and inventory are saved when they leave (in `world/playerdata`) and restored when they join. The inventory is kept exactly as the client sent each stack, so names and enchantments survive too.

## v0.46.4
- Fix: the 26.4 client crashed reading the first chunk ("No value with id 80"). 26.4 sends a biome for every block of a chunk (4096 per section), not one per 4x4x4 cells. Titan now works out and sends the game's per-block biomes, smoothed between cells as the game does.

## v0.46.3
- Fix: the 26.4 client crashed reading the command list ("No value with id 103"). 26.4 positions (`~ ~ ~` arguments) carry one more byte. The command packet was now checked by decoding it with the game's own decoder: it reads cleanly to the last byte.

## v0.46.2
- Fix: joining crashed the 26.4 client ("Login packet was larger than expected, 9 bytes extra"). 26.4 dropped the world seed and the debug-world flag from the spawn info; Titan no longer sends them.
- The command list now uses 26.4's argument type numbers (they were renumbered), and other players' position updates carry the new head direction.

## v0.46.1
- Fix: the 26.4 client crashed while joining ("Missing element dispense_behavior / default"). The server now sends the two registries 26.4 added to the join (block sound sets and dispense behaviours).

## v0.46.0
- Terrain checked and written up: `docs/TERRAIN_TODO.md` lists what the game generates that Titan does not yet (cherry, mangrove, pale oak and poplar trees, coral reefs, lush caves, sculk, crevasses, fossils, desert wells and all structures).

## v0.45.0
- Dripstone caves, icicles in the ice caves and sulfur spikes (pointed ones, clusters and the large columns), cave vines. The game's habit of carrying a half-used random number from one feature to the next is now followed, and "solid" uses the game's own list of solid blocks. Checked against the game over the same 4,700 chunks.

## v0.44.0
- Amethyst geodes, monster rooms (chests and spawners are placed; their contents are not yet), snow layers, ice crystals, spore blossoms, red shrubs, pale garden and cherry flowers. Each is checked against the game's own code over the same 4,700 chunks.

## v0.43.0
- More of the game's terrain features, each checked against the game's own code on about 4,700 chunks of real terrain over 5 seeds (including every biome): ice cave ores, lava lakes, forest rocks, ice spikes, icebergs, blue ice, glow lichen, vines, bamboo, kelp, seagrass, sea pickles, underwater magma and the 26.4 changes to ores, clay disks, lily pads and snow on packed ice.
- Fixed biome lookups below the world floor and made the biome search per thread, as the game does.

## v0.42.0
- Titan now runs Minecraft **26.4** (protocol 778): the new login (key exchange instead of RSA, with the options step), the shifted packet and block numbers, and the new terrain code (stored per-block biomes, the combined terrain fill, the changed ore placement, snow on packed ice, and the rewritten leaf-distance update). Checked against the 26.4 game: carvers, surface, aquifers and 675 chunks of decorated terrain all match.
- Worlds saved by an older version are moved aside (`world-old`) and a fresh world is made, because block numbers changed.

## v0.41.0
- Tab completion now uses the game's own argument types: `/time set` suggests day, noon, night and midnight, `/tp` and `/fill` complete coordinates (`~ ~ ~`, and the block you look at), `/setblock` and `/fill` complete block names with their properties, `/speed` completes a number then walk or fly then a player, `/weather`, `/gamemode`, `/help <page>` and `/say` all complete their parts.
- `/help` has pages (five commands each, `/help 2`), each command with how to type it and, below, what it does.

## v0.40.0
- Old growth taigas: giant spruces and pines (a 2 by 2 trunk, tall layered crowns) with the podzol the game spreads round their feet. Checked block for block against the game: 28 whole giant trees in flat test worlds and 666 chunks of real terrain over 3 seeds.
- Tall plants (large ferns, tall grass, flowers) lose their other half when a tree grows through them, as in the game.
- `/speed` no longer stops you flying (the server now knows when you are flying), and without `walk` or `fly` it changes the speed you are using right now. The field of view change at high speeds comes from the game client reacting to the speed value.

## v0.39.0
- Springs: the trickles of water and lava that run out of cliffs and cave walls are placed as the game does, and they start to flow.
- Sugar cane (by water, in swamps, deserts and badlands), cacti in deserts and badlands, small brown and red mushrooms, lily pads, melons and firefly bushes.
- Checked block for block against the game on 645 chunks of real terrain over 3 seeds, and against its own cactus code in flat test worlds.
- Not yet: the game's lava lakes, fossils, geodes, vines on jungle trees' neighbours, bamboo, and the remaining tree kinds.

## v0.38.0
- New commands: `/time` (set day, noon, night, midnight or ticks; add; query) with `/day`, `/noon`, `/night` and `/midnight`; `/weather` (clear, rain, thunder) with `/sun`, `/rain` and `/thunder`; `/speed <0-10> [walk|fly] [player]`; `/tp` (to coordinates, to a player, or send a player somewhere; `~` works); `/say` and `/me`.
- New players are told the current weather when they join. The weather stays as set (there is no natural weather cycle yet).

## v0.37.0
- Snow and ice: cold biomes now get their top layer, as the game makes it: ice on still water, snow on the ground and on leaves, and snowy grass, podzol and mycelium under it. How cold a place is follows the biome, the height above the snow line and (for frozen seas) the game's own patchy ice noise. Checked block for block against the game on 504 chunks of real terrain over 3 seeds, including snowy plains, taigas, groves, slopes, peaks, ice spikes and frozen seas and rivers.
- Still to come: badlands, old growth taiga, swamp, cherry grove and mangrove trees, lilies, melons, sugar cane, small mushrooms, lakes and springs.

## v0.36.0
- Shores: the sand, clay and gravel patches the game lays where land meets water (beaches, rivers, lakes), and the grass patches on mud. Checked block for block against the game on 24 areas of real terrain across 3 seeds.
- Still to come: badlands, old growth taiga, swamp, cherry grove and mangrove trees, lilies, melons, sugar cane, small mushrooms, lakes, springs, snow and ice.

## v0.35.0
- Dark forests: dark oak trees (a 2 by 2 trunk that can lean, with branches under a wide flat crown), the huge brown and red mushrooms, and the leaf litter the game scatters on the ground around oaks, birches and dark oaks. The dark forest's own mix (a chance of a huge mushroom, a dark oak, a fallen log or a birch or oak before a plain oak) is placed exactly as the game does. Checked against the game's own code: 30 dark oaks, 24 trees with leaf litter and 100 whole dark forest areas in a flat test world matched block for block, and 8 more areas (nine chunks each) of real terrain matched exactly.
- The block data now covers the mushroom blocks and the leaf litter block.
- Still to come: badlands, old growth taiga, swamp, cherry grove and mangrove trees, lilies, melons, lakes, springs, snow and ice.

## v0.34.0
- Jungle trees: jungles and sparse jungles now grow their trees: the jungle tree with cocoa pods, trunk vines and vines hanging from the leaves, the big mega jungle tree (a 2 by 2 trunk with branches), the jungle bush, big oaks and fallen jungle logs. Vines that have nothing to hang on are removed afterwards, as the game does. Checked against the game's own tree code: 42 whole jungles in a flat test world matched block for block except one leaf's distance number in one of them (a rare ordering detail), and 43 areas (nine chunks each) of real terrain matched exactly.
- Still to come: dark oak (and so dark forests, which also need huge mushrooms), badlands, old growth taiga, swamp, cherry grove and mangrove trees, mushrooms, lilies, melons, lakes, springs, snow and ice.

## v0.33.0
- Acacia trees: savannas and windswept savannas now grow acacias (leaning trunks, a second branch, flat crowns) among their oaks, as the game does. Checked against the game's own tree code: 34 whole savannas in a flat test world and 42 areas (nine chunks each) of real terrain matched block for block.
- Still to come: dark oak, jungle and mega trees (jungle, dark forest, badlands, old growth taiga, swamp, cherry grove, mangrove), mushrooms, lilies, melons, lakes, springs, snow and ice.

## v0.32.3
- Removes the last tick spikes after joining (up to a quarter of a second): the first flow of a freshly made chunk's fluids looked at the chunks next to it and made them again in the middle of a tick. It now only looks at chunks already in memory. Memory is also handed back to the system only when something was actually let go of.

## v0.32.2
- Chunks load faster: terrain is now made on three quarters of the cores (was half), now that block changes no longer wait for chunk making. `generation_threads` in `titan.toml` still sets it by hand (0 = automatic).

## v0.32.1
- Fixes the long pauses (ticks of a second or more, 5 ticks per second) after joining a vanilla world. Causes: (1) making a chunk happened while a lock on the world was held, so any block change had to wait for it; making chunks, saving and light look-ups no longer hold it. (2) Fluid updates could make chunks again in the middle of a tick; they now only look at chunks already in memory, only the generator's fluid blocks that have air beside or under them are ticked, the queue of due updates is a heap instead of a list scanned every tick, and a tick spends at most 12 ms on them. The chunk memory of 96 recent chunks (was 24) keeps more of the view at hand.

## v0.32.0
- Big oaks and the trees of plains and forests: the big oak (with its branches and clumps of leaves), mixed with ordinary oaks, now grows in plains, flower forests, meadows, windswept hills and the other biomes whose trees use them, with the game's heights, shapes, bee nests and fallen logs. Checked against the game's own tree code: 164 whole forests in a flat test world (plains, flower forest, meadow, windswept hills, birch) and 41 areas (nine chunks each) of real terrain matched block for block.
- Still to come: acacia, dark oak, jungle and mega trees (jungle, savanna, dark forest, badlands, old growth taiga, swamp, cherry grove), mushrooms, lilies, melons, lakes, springs, snow and ice.

## v0.31.1
- Water and lava made by the world generator now flow where the game lets them. The game marks the fluid blocks where two underground water or lava pockets meet, and ticks them once the chunk exists so they settle (water spills down a bank, lava runs into a cave). Titan marks the same blocks (worked out with the game's own rules) and ticks them as chunks are made.
- Chunk generation is faster again: about 31 ms of one core for a chunk with its caves (from about 460 ms in v0.28). The biome of each cell is looked up once and shared, the ore vein noise is only worked out for the layers veins exist in, and a block's biome is no longer copied for every rule test.

## v0.31.0
- Trees, first part: the birch and taiga trees of the game. Birch forests, taiga, snowy taiga and old growth birch forests now grow their trees in the game's places, with the game's heights, leaf shapes and leaf distances, the logs lying on the ground with mushrooms on them, and vines on the stumps. Bee nests are placed and take the random numbers the game gives them, so the trees that come after are right too. Checked against the game's own tree code: 62 whole forests in a flat test world and 40 areas (nine chunks each) of real terrain matched block for block.
- Not yet: the trees of plains, forests, flower forests, jungles, savannas, swamps, dark forests, badlands, windswept hills and cherry groves (big oak, acacia, dark oak, jungle and mega trees, fancy trunks, vines on leaves and so on) and mushrooms, lilies, melons, lakes, springs, snow and ice. Those biomes still have their grass and flowers but no trees yet.
- Height maps now follow the game more closely: the ones world generation keeps up to date change as blocks are placed, the others are read once and then left alone, as the game does while a chunk is made.

## v0.30.3
- Game mode commands: `/gamemode` or `/gm` with `creative` or `c`, `survival` or `s`, `spectator` or `sp`, `adventure` or `a`; and the shortcuts `/gmc`, `/gms`, `/gmsp` and `/gma`. Each takes an optional player's name to change someone else's mode, for example `/gm sp Alex` or `/gmc Alex`. The numbers 0 to 3 are no longer accepted.
- Tab completion: the game mode words and online players' names complete after `/gm`, `/gamemode` and the shortcuts, as command names already did.
- Commands can be typed in any letter case (`/GM C`, `/Help`).

## v0.30.2
- Less memory and less work: chunks that no feature touches are no longer copied, a chunk's features are noted as the blocks they wrote instead of being found by comparing whole chunks, the height maps of a terrain chunk are worked out once instead of once for each of the nine regions that use it, and the biome look-up cache is a fifth of the size.
- The kept terrain and feature changes are let go of when no chunk has been made for 20 seconds, and when the last player leaves memory is handed back to the system (on Linux the server dropped from about 95 MB to 17 MB in testing).

## v0.30.1
- Game modes: `/gamemode <survival|creative|adventure|spectator> [player]` (`/gm` works too, and so do the short forms `s`, `c`, `a`, `sp` and the numbers 0 to 3). Spectators fly through blocks and cannot be seen by other players; adventure and spectator players cannot break or place blocks; survival players break blocks when their digging finishes; creative players break them at once. New players still start in creative. The tab list shows everyone's mode.
- Chunk generation is twice as fast again (about 50 ms of one core for a finished chunk with caves, down from about 100 ms): the underground water and lava rules looked up the same aquifer centres and fluid levels again for every block; they are now worked out once per chunk. Results are identical.

## v0.30.0
- Grass and flowers, placed the way the game places them: short and tall grass, ferns, large ferns, sunflowers, poppies, dandelions, tulips, alliums and the other flowers (the plains, flower forest and meadow flower fields included), dead bushes and dry grass in deserts and badlands, bushes, sweet berry bushes, wildflowers, leaf litter, pumpkins, and the ores (coal, iron, copper, gold, redstone, lapis, diamond, emerald, and the granite, diorite, andesite, tuff, gravel, dirt and clay pockets). Each feature uses the game's own random numbers, so for the same seed the same patches grow in the same places. Every block of 33 areas of nine chunks each, over three seeds and every kind of biome, was compared with the game and matched.
- A chunk is now finished from its own terrain plus what its eight neighbours' features reach into it, so a chunk comes out the same whichever order chunks are made in.
- Loading is about a quarter slower (a full view takes about 17 s on two threads in testing) since every chunk needs the terrain around it; changing `generation_threads` trades speed for smoothness.
- Still to come: trees, mushrooms, water lilies, melons, lakes, springs, snow and ice on top, and structures.

## v0.29.3
- Titan's logo is now the icon in the multiplayer server list. To use your own, put a 64 by 64 PNG named `server-icon.png` in the server folder (like the vanilla server).
- Under the hood, `titan-worldgen` can now place the game's features: the order the game works through them, where each one goes (count, spread, height, rarity, biome checks) and ore veins. Every block of 18 areas (nine chunks each) over three seeds matches the game after its ores are placed. It is not used by the server yet: placing features for every chunk costs about half as much again as making the terrain, so it will be switched on together with trees and plants, which is what makes it worth it.

## v0.29.2
- Ticks stay at 20 per second while chunks are made. Terrain used every core, so the tick loop had to wait for a turn. It now uses half the cores (at least one); `generation_threads` in `titan.toml` changes that (0 = automatic, a number to set it by hand).

## v0.29.1
- Vanilla chunk generation is about 4.5 times faster (a finished chunk with caves takes about 100 ms of one core, down from about 460 ms; a full view of 289 chunks loads in a few seconds). Almost all the time went on looking up the biome of the same 4-block cell again for every block of every column; the climate of a cell is now worked out once and the answer for the cell a column is still in is reused. The result is identical: every block of the 156 test chunks still matches the game.

## v0.29.0
- Caves and canyons, made the way the game makes them. Ordinary caves, the extra deep caves and canyons are dug into every chunk from the world seed, with the same shapes, sizes and places as the game; what they open fills with air, water or lava as the underground water rules say, and the dirt under a grass block a cave opens becomes grass again. Every block of 72 chunks over three seeds was compared with the game's own carving and matched.
- Still to come for vanilla worlds: trees, flowers, grass and other plants, ore pockets (apart from the big veins), and structures.

## v0.28.4
- Joining no longer lags: chunks are now made by a background task, 16 at a time on all cores, while the connection carries on with chat, commands and movement and sends chunks as they finish. Before, each small group was made inside the connection and the whole view took about twice as long.

## v0.28.3
- Players no longer appear inside the ground in vanilla worlds: the spawn height is read from the generated chunk instead of an estimate.
- Chat and commands stay responsive while the view loads: chunks are generated and sent 4 at a time rather than 16, so each pause is short.

## v0.28.2
- Joining a vanilla world no longer stalls. The view used to be generated and sent in one go before anything else was handled, so the join message and console line arrived about 10 seconds late. Chunks now stream in groups of 16 (nearest first) while the connection keeps answering, and the join is announced immediately.

## v0.28.1
- Fixed vanilla worlds coming out as a solid block of stone up to the sky: the generator's "air" was being turned into stone because air is not in the table of placeable blocks. Air is now mapped directly, and the server refuses to start if the generator ever makes a block it does not know, instead of quietly using stone.

## v0.28.0
- Minecraft's own world generator is now in the server: `world_type = "vanilla"`, the default for new worlds. Land, seas, mountains, biomes, surface layers, ore veins, underground water and lava, bedrock and deepslate come out the way the game makes them from the same seed (checked block by block against the game, see VANILLA_TERRAIN.md). Chunks carry the game's biomes, which vary with height (cave biomes underground).
- Chunks are generated side by side on all cores, away from the threads that talk to players. First join takes a few seconds (about 12 s for the full view of 289 chunks on 4 cores); the server stays at about 20 MB.
- Not there yet: carved caves and canyons, and trees, flowers and other plants. `"terrain"` (Titan's own) and `"flat"` are still available, and existing worlds keep the type they were made with.

## v0.27.0
- `titan-worldgen` now builds the surface of chunks the way the game does: grass, dirt, sand, gravel, snow and terracotta by biome, bedrock and deepslate, the copper and iron ore veins with their filler rock, badlands pillars, and icebergs on frozen seas. Every block of 84 chunks, over five seeds and far-apart places, was compared with the game and matched.
- Biome choice now follows the game's own search tree, including its habit of preferring the previous answer when two biomes are equally near; that was behind the last differences.
- Still not used by the server; see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md).

## v0.26.2
- Colour for commands, in game and in the console. In game, replies are now several colours at once: `/help` shows each command in yellow with a grey description, `/tps` and `/mspt` go green, yellow or red with how healthy the server is, `/ping` by delay, results in green. Server-written text can use `§` colour codes (`§a` green, `§c` red, `§r` back to plain); players' own chat cannot, so nobody can colour their messages.
- The console uses the same colours: joins in green, leaves in red, who ran which command, chat with the name picked out, and the start-up lines. `NO_COLOR=1` still turns colour off.

## v0.26.1
- Server health commands, in the spirit of Paper's: `/tps` (ticks per second over the last 1, 5 and 15 minutes), `/mspt` (average, shortest and longest tick time over 5 s, 10 s and 1 min), `/lag` (a summary: tick rate, tick time, memory, players, uptime), `/memory` (also `/mem`), `/uptime`, `/ping` (your keep-alive round trip) and `/version`.
- Time with nobody online does not count towards the tick rate; only the time the world was actually running does.
- Memory use is read from the system on Linux and Windows; on other systems `/memory` says it cannot be read.

## v0.26.0
- `titan-worldgen` can now find the biome of a single block the way the game does: the biome map is known per 4-block cell, and a block takes the cell the game picks from the eight around it, with the odds shaped by a hash of the world seed. Checked against the game for three seeds and ten places each.
- Not used by the server yet; see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md).

## v0.25.0
- `titan-worldgen` can now make the rock of a chunk the way the game does: which blocks are stone, air, sea water or lava, including the underground water and lava pockets (aquifers) and the barriers of rock that hold them back. Every block of 12 chunks over 2 seeds was compared with the game's own and matched.
- Still not used by the server, and still without surface layers (grass, sand, gravel and so on), biomes in the blocks, ores, caves carved after the fact, or trees; see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md).

## v0.24.0
- `titan-worldgen` now computes the terrain shape the way the game does: the whole `final_density` of a chunk, which decides where there is ground and where there are caves. That needed every kind of density function the overworld uses, the old blended terrain noise, and the game's cell interpolation (it computes values only at the corners of 4 by 8 by 4 cells and blends between them). Checked against the game for all 98,304 values of each of 8 chunks over 2 seeds, to the last bit.
- Still not used by the server; see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md).

## v0.23.0
- `titan-worldgen` can now work out the climate at any place from a seed, the way the game does: continents, erosion, ridges, temperature, vegetation and depth (including the spline that shapes depth), and from that the biome. All 144 values and 24 biome choices checked against the game's own output, over three seeds and places up to a quarter of a million blocks from the origin, matched to the last bit.
- The game's world generation data (noise definitions, density functions, noise settings and the biome table) is now part of the data `titan-datagen` produces.
- Still not used by the server; see [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md).

## v0.22.0
- Groundwork for terrain that is exactly Minecraft's: a new crate, `titan-worldgen`, with the game's random number generator, the way it seeds generators from names and positions, Perlin noise and layered noise. All of it was checked against the game's own output, to the last bit.
- It is not used by the server yet; world generation is unchanged. See [VANILLA_TERRAIN.md](VANILLA_TERRAIN.md) for the plan.

## v0.21.0
- Flowing water and lava. Sources spread (water 7 blocks, lava 3), fall, thin out, dry up when their source is removed, and two water sources beside a gap fill it with a third. Lava meeting water becomes obsidian or cobblestone. Digging next to the sea lets it in; placing a block removes the water it replaces.
- Buckets: an empty bucket scoops up the source you look at and a full one pours water or lava where you look. The Use Item packet was checked against the game's own encoder.
- Fluid work is capped at 1500 blocks per tick, and changes go out as one packet per 16x16x16 section, so even a 27,000-block flood costs about 1.4 ms in its worst tick.
- Not yet: water pushing players or putting out fire, lava lakes, and plants or torches being washed away.

## v0.20.1
- Tidied two lint warnings; no change in behaviour.

## v0.20.0
- Biomes: deserts (sand, sandstone, cacti), snowy plains (snow-covered grass, spruce trees, frozen seas), forests, plains, rocky hills with snow-capped peaks, beaches and oceans (deep and shallow). They form large regions from temperature and humidity noise, and the client colours grass, leaves and water to match.
- Ores: coal, iron, copper, gold, redstone, lapis and diamond in veins at vanilla-like depths, and a layer of deepslate (with its own ore versions) in the lower half of the world.
- Seas: gravel in deeper water, sand in shallow water.
- All 289 chunks around a new player were read back with the game's own chunk reader, biome data included.
- Flowing water is planned next (v0.21.0): it needs its own simulation, so it is its own release.

## v0.19.1
- Online mode is now part of a normal `cargo build --release`; no extra flag is needed. `cargo build --release --no-default-features` makes the smaller build without it.

## v0.19.0
- Terrain generation: rolling hills, mountains, seas with sandy beaches, tunnels underground, and trees (thick forests and open plains), all made from a seed. `world_type = "terrain"` (the default for new worlds) or `"flat"`, and `seed` (0 = random). `/seed` shows it.
- Only edited chunks are saved, as before, so a world stays small. A `titan.world` file in the world folder records how it was made, so it never changes after creation; older flat worlds stay flat.
- New players appear on dry land near the origin.
- Water counts as fluid in the chunk data now (checked with the game's own chunk reader on generated terrain: sea, caves, leaves and trunks).
- About 2 ms to generate and encode a chunk. 30 players joining at once: 0.3 s, 12.5 MB of memory.
- Not yet: biomes, rivers, ores, villages, flowing water.

## v0.18.1
- The version shown at start-up and in the build was stuck at 0.17.0; it now matches the release.

## v0.18.0
- Online mode: `online_mode = true` makes every player prove their Minecraft account. The connection is encrypted (AES-128 with a key agreed over RSA), the player is checked with Mojang's session server, they join under their real name and UUID, and everyone sees their skin.
- It is an optional build feature so the normal build stays small and quick: `cargo build --release --features online` (about 2 MB bigger, 15 s slower). A normal build refuses `online_mode = true` and says how to rebuild.
- `session_server` in `titan.toml` sets where accounts are checked.
- Checked without a Mojang account: the key exchange, encryption (compared with Java's own AES/CFB8), the server hash (the documented examples) and the whole login against a stand-in session server, including wrong challenges and unknown players. A real account login has not been tried.

## v0.17.1
- Faster builds: a plain `cargo build` now builds only the server (the bot and data tools are built when asked for: `cargo build -p titan-bot`). Release builds use thin link-time optimisation with 4 code units: a clean build went from 33 s to 19 s and a rebuild after a code change from 21 s to 8 s on a 4-core machine. The binary is about 10% bigger.
- `cargo build --profile max` keeps the old, slowest-to-build, smallest settings.

## v0.17.0
- Faster building with commands: `/setblock x y z block` and `/fill x1 y1 z1 x2 y2 z2 block` (up to 32,768 blocks). Coordinates can be relative (`~`, `~5`), blocks can be named with or without `minecraft:`, and properties work: `oak_stairs[facing=east,half=top]`. A fill is sent to players as one packet per 16x16x16 section instead of one per block (the section-update packet, checked against the game's own definition).
- Placing and breaking by hand was already quick on the server (about 0.04 ms per action; `cargo test --release -- --ignored --nocapture build_speed` measures it). How fast you can place by holding the button is set by the game client, not the server.
- `/help` is a tidy, coloured list with a heading and a line per command, plus tips. Errors are shown in red.
- More in the console: where a player joined from and how many are online (`+ Zed joined the game from 192.168.1.5 (3/20 online)`), how long they played when they leave, and every command a player runs.

## v0.16.1
- Blocks that need support now need it: a hanging lantern needs a block above, torches, standing lanterns, doors and tall plants need a block below, wall torches, ladders, buttons and levers need the block they are attached to. They cannot be placed without it, and they disappear when it is broken (and whatever depended on them goes too).
- You can no longer place a block inside yourself or another player.
- A new `titan.toml` is written with a heading and a comment above every setting. Existing files are left alone.
- A tidier console: a logo at start-up, a running clock, coloured levels, and short messages (`+ Zed joined the game`, `- Zed left the game`, `! Zed was kicked: ...`, `Ready on 0.0.0.0:25565`). `NO_COLOR=1` turns colours off.
- The version shown at start-up is now correct.

## v0.16.0
- Packet compression, as vanilla does it: set `compression_threshold` in `titan.toml` (for example 256) and packets at least that long are compressed with zlib in both directions. The default is -1 (off), which uses the least CPU and is right for a home network or the same machine; turn it on to save bandwidth for players over the internet.
- With compression on, chunks and registry data are compressed per player instead of being sent straight from shared memory, so expect more CPU and memory per player.
- Incoming compressed packets are size-checked, so a packet that lies about its size or expands past 8 MiB is refused.

## v0.15.0
- Stairs bend into inner and outer corners next to stairs of the same half, as they do in vanilla, and update when a neighbour is placed or broken.
- Buttons press in when clicked and pop back out after 1 second (stone) or 1.5 seconds (wood). The server now has a small queue of block changes that run on a later tick.
- Not yet: pressure plates, chests and signs (these need block-entity data), and redstone power.

## v0.14.0
- Fences, glass panes, iron bars and walls now join the blocks beside them when placed, and update when a neighbour is placed or broken. Wooden fences do not join nether brick fences; fences and walls join gates; panes join glass and walls.
- Walls get a centre post unless they run in a straight line.
- Joining is approximate: any fully opaque block counts as something to join, since the server has no per-face shape data. Slabs, stairs and other partial blocks do not.

## v0.13.1
- Doors, tall plants and beds now place both of their parts (door facing you, bed foot and head).
- Right-clicking a door, trapdoor or fence gate opens and closes it, and a lever flips. Both halves of a door move together. Sneak to place a block against one instead. Iron doors and trapdoors stay shut, as in vanilla without power.
- Not yet: buttons and pressure plates (they need timers), redstone power, and fences, panes and walls joining their neighbours.

## v0.13.0
- Blocks are placed the way vanilla places them: logs and pillars lie along the face you click, stairs climb away from you and flip when you click the upper half or underside, slabs take the top or bottom half and fill into a double slab when you click the free face, trapdoors lie against the clicked side, furnaces and similar blocks face you, pistons and dispensers follow where you look, and lanterns hang from ceilings.
- Torches become wall torches when placed on a side (including soul, redstone and copper torches), and cannot be placed on a ceiling. Ladders and buttons attach to the clicked face.
- The rules key on a block's properties rather than its name, so every block with those properties behaves the same. The properties and state numbering come from the data generator (`world_blocks.txt` gains `block` lines).
- Not yet: doors, beds and tall plants (fixed in v0.13.1), and fences, panes and walls do not connect to neighbours.

## v0.12.0
- Other players are drawn as they really are: crouching when they sneak, with the sprinting animation when they run, swinging their arm when they attack or place blocks, and with the skin layers (cape, jacket, sleeves, trousers, hat) and main hand set in their game options.
- Players joining later see everyone's current look from the start, and changing a setting in game updates it for everyone.
- Arm swings are limited to one per tick per player.
- `titan-bot`: `--sneak`, `--sprint`, `--swing`, `--skin` and `--left`, to see these from another player's point of view.
- Client settings are now read during login (they were previously skipped).

## v0.11.1
- Memory: 50 players now cost 5.6 MB instead of 11.7 MB. Chunks and the registry data every client receives are written to the socket from shared storage instead of being copied into a new buffer per player.
- Memory: edited blocks are stored as bit-packed palettes (512 bytes to 2 KB per section instead of 8 KB); built-up chunks take about a quarter of the memory.
- Memory: cached chunk encodings are freed when the last player leaves.
- CPU and memory: the default worker pool is 2 threads instead of 4.
- `titan-bot`: `--count`, `--idle` and `--seconds`, so a crowd can be tested with one command.
- New `docs/PERFORMANCE.md` with the measurements.

## v0.11.0
- The world is saved: chunks players have edited are written to the `world` folder automatically (every 30 seconds by default) and when the server stops, and are loaded again at startup.
- Compact format: only edited chunks are stored, one file per 32x32 chunks, each section as a single value, a small palette or raw, with a checksum.
- Crash-safe writes (a temporary file, flushed, then renamed); a failed save is retried; a region file that cannot be read is set aside as `.corrupt` instead of stopping the server or being overwritten.
- New settings `world_dir` and `autosave_seconds`; an empty `world_dir` keeps the world in memory only.
- A chunk edited back to its original state takes no space on disk.
- The server now also saves and stops cleanly on SIGTERM (`systemctl stop`, `kill`) and, on Windows, when the console window is closed or the user logs off, not just on Ctrl+C.

## v0.10.2
- `/light` reports the sky and block light the server computed at your position, to compare with the client's own reading (F3, Client Light).

## v0.10.1
- Lighting: sky light and block light now spread like vanilla (sideways, dimmed by leaves and water, passing through glass), so the space under overhangs and roofs is dim rather than pitch black after you rejoin. Torches, glowstone and other glowing blocks light their surroundings.
- Light is carried over chunk borders for daylight, and a chunk's cached encoding is refreshed when a neighbour's border changes.
- The repository is now Rust only: the Dockerfile and the Python and Java verification scripts were removed. They remain in the git history (see docs/VERIFYING.md).

## v0.10.0
- Breaking and placing blocks in creative mode, visible to every player, with block-change acknowledgements so the client's predictions stay correct.
- Reach, build height and horizontal limits are enforced; refused actions are corrected on the client.
- The world is now editable: untouched chunks still cost nothing (one shared template), edited chunks get their own storage with palettes, heightmaps and sky light computed from their contents, cached until the next edit.
- The server follows what each player holds in the hotbar (creative inventory) to know which block to place.
- `titan-datagen` also emits `world_blocks.txt` (block state count, air states, item-to-block mapping).
- Verified against Mojang's section reader, including a section with 320 distinct blocks.

## v0.9.0
- Players are visible to each other: spawned on join, removed on leave, with movement, turning and head rotation synchronised every tick.
- Movement is sent as small changes from the last position other players were told about (as vanilla does), falling back to an absolute position for long jumps. A 5,000-step test confirms the positions never drift.
- Updates queued for a player are sent in a single write, cutting CPU use about 3.5x with many players moving.
- `titan-bot`: a fake player that walks in circles, for testing with one real client and for load testing.
- Movement packets are validated (non-finite values and absurd coordinates are kicked).

## v0.8.1
- Chat flood protection reworked as a leaky bucket: a burst of 5 messages, then about one per 1.5 seconds. Faster messages are dropped with a notice and never reach other players; persistent flooding is kicked.
- The console now logs when players leave and when they are kicked (and why).
- A kick message is no longer lost when a flooding client is disconnected.

## v0.8.0
- Tick loop at 20 TPS that parks when nobody is online (no CPU use when idle).
- World clock: the day/night cycle advances and is synchronised every second.
- Chat: messages reach everyone, with join/leave announcements, a rate limit and sanitising.
- Player list (tab list) kept up to date as players join and leave.
- `/help` and `/list` commands, announced to the client so they tab-complete.
- Player limit enforced (`max_players`) and duplicate logins refused with a clear message.
- Packets are encoded once and shared between connections.
- Verification tools extended to the new packets; chat packets are tested against bytes from the vanilla encoder.

## v0.7.2
- Fix: chunk sections were missing the fluid count that follows the block count.
- `tools/verify` now also decodes every section with the vanilla section reader.

## v0.7.1
- Fix: chunk light masks were encoded as long arrays; the protocol sends them as byte arrays. Joining now works in the real client.
- Add `tools/verify` to check packets against Mojang's own decoder.

## v0.7.0
- Play state: players join a creative flat world with chunks streamed around them.
- Chunks are encoded once and shared; new chunks stream in as players cross chunk borders.
- Keep-alive exchange with timeouts; the online count follows players in the world.
- `FrameReader`: a cancel-safe, buffered packet reader used for all connection states.
- `view_distance` setting.

## v0.6.0
- `titan-datagen` tool and generated data: 32 synchronized registries and resolved tags for protocol 777.
- Configuration state completed: brand, feature flags, Known Packs negotiation, registries, tags, finish.
- Burst packets are sent in a single write from buffers built once at startup.
- Players reach the play state and are kicked there with an explanation.

## v0.5.0
- Documentation: README, install guide, roadmap; Dockerfile and systemd unit.

## v0.4.0
- Offline-mode login with vanilla-compatible UUIDs and name validation.
- Protocol version check with a clear disconnect message.
- Configuration state; players are kicked with an explanation until play exists.

## v0.3.0
- Handshake and server list ping (MOTD, version, player count).
- Configurable worker threads; buffered reads, idle timeouts.

## v0.2.1
- Release profile tuned for speed and size.

## v0.2.0
- `titan-protocol` crate: VarInt, reader/writer, packet framing.

## v0.1.0
- Workspace skeleton: config file, logging, TCP listener, clean shutdown.
