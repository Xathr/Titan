package titan.bridge;

/** What the bridge asks of Titan. In the server these are native calls; a test may stand in for them. */
public interface Backend {
    /** A line for the server's log: 0 info, 1 a warning, 2 an error. */
    void log(int level, String line);

    /** Text for one player, with section-sign colour codes. */
    void tell(String player, String text);

    void broadcast(String text);

    void kick(String player, String reason);

    /** Runs a command as the console. */
    void command(String line);

    /** Runs a command as a player would have typed it. */
    void commandAs(String player, String line);

    /** The players in the world, as "name uuid" each. */
    String[] online();

    boolean isOp(String player);

    /** x, y, z, yaw, pitch, health, food, game mode (0 to 3), dimension (0 to 2) and the hotbar slot in hand (0 to 8); null for nobody. */
    double[] state(String player);

    /** The block at a place of the overworld, as "minecraft:oak_log"; null where there is none to tell of. */
    String block(int dim, int x, int y, int z);

    void setBlock(int dim, int x, int y, int z, String block);

    /** Sends a player to a spot in a dimension (0 the overworld, 1 the nether, 2 the end). */
    void travel(String player, int dim, double x, double y, double z);

    /** Lets a player fly, or not; and has them flying, or not. */
    void flight(String player, boolean may, boolean flying);

    void setGameMode(String player, int mode);

    void give(String player, String item, int count);

    void actionBar(String player, String text);

    void title(String player, String title, String subtitle, int in, int stay, int out);

    void sound(String player, String sound, float volume, float pitch);

    void particle(String name, double x, double y, double z, int count);

    /** What a player carries: "slot item count" for each slot with something in it (0 to 8 the hotbar). */
    String[] inventory(String player);

    void setSlot(String player, int slot, String item, int count);

    /** Every block's name ("block") or every item's ("item"), as "minecraft:stone". */
    String[] names(String kind);

    /** The number of the state of the block at a place; -1 where there is none to tell of. */
    int stateAt(int dim, int x, int y, int z);

    /** A state by its number, written out in full. */
    String stateText(int state);

    /** A block as it is when nothing is set on it, written out in full: "minecraft:oak_log[axis=y]". */
    String defaultState(String block);

    /** {@link #block} with the block's properties: "minecraft:oak_log[axis=x]". */
    String blockState(int dim, int x, int y, int z);

    /** Shows a player text whole, as the JSON the game's text is written in (colours, hover, clicks, heads). */
    void tellRich(String player, String json);

    /** The creatures within reach of a spot, each as "id kind x y z". */
    String[] entities(double x, double y, double z, double reach);

    /** Makes a creature of a kind at a spot: its number, or -1 if there is no such kind. */
    int spawnEntity(String kind, double x, double y, double z);

    void removeEntity(int id);

    // A scoreboard a plugin keeps, told to one player at a time (text carries section-sign colour codes).

    /** An objective made (0), taken away (1) or changed (2). */
    void objective(String player, String name, int method, String title, boolean hearts, int format, String words);

    /** Where an objective shows: the player list (0), the sidebar (1), under names (2); "" clears the place. */
    void display(String player, int slot, String objective);

    /** A score: `shown` is "\u0001" and then the line's own words if it has any, else ""; `format` is how its number shows (-1 as it is, 0 not at all, 2 as `words`). */
    void score(String player, String entry, String objective, int value, String shown, int format, String words);

    /** A score taken away from an objective. */
    void resetScore(String player, String entry, String objective);

    /** A team made (0), taken away (1), changed (2), or gaining (3) or losing (4) members: its settings and its members a line each. */
    void team(String player, String name, int method, String settings, String members);

    /** A bar across the top of the screen: shown (0), taken away (1), or its fullness (2), title (3), look (4) or flags (5) changed. */
    void bossBar(String player, String id, int action, String title, float progress, int color, int notches, int flags);

    /** Words for a player's game to offer as they type in chat, one a line: 0 adds them, 1 takes them away, 2 puts them in place of all. */
    void chatCompletions(String player, int action, String words);

    /** Has the server keep a copy of a menu of so many slots, by its number. */
    void menuMake(long menu, int slots);

    /** Puts a stack in a slot of the server's copy: the item's name ("" for nothing), how many, and its components as JSON ("" for none). */
    void menuSet(long menu, int slot, String item, int count, String components);

    /** The server lets go of its copy of a menu. */
    void menuDrop(long menu);

    /** Opens a menu for a player in one of the game's windows (by its number), under a title (as JSON). */
    void menuOpen(String player, long menu, int screen, String title);

    /** Closes whatever window a player has open. */
    void menuClose(String player);

    /** What is in a tag of the game's, by full names: kind "block" or "item", name "minecraft:logs". */
    String[] tag(String kind, String name);

    /** The names of the game's tags of a kind. */
    String[] tagNames(String kind);

    /** The names on one of the server's lists: "ops", "banned", "banned-ips" or "whitelist". */
    String[] listed(String list);

    /** Fills a player's hunger by so many points. */
    void feed(String player, int nutrition);

    /** Sets a player burning for so many seconds. */
    void ignite(String player, int seconds);

    /** A block's properties, each as "name=first,second,third" with every value it can take. */
    String[] blockProperties(String block);

    /** The time of day, in ticks. */
    long time();

    void teleport(String player, double x, double y, double z, float yaw, float pitch);

    /** Which kinds of thing plugins listen for (see {@link Host#listening}), so the server tells of no others. */
    void listening(long kinds);

    /** Sends a player afresh the list of commands they may use (their permissions changed). */
    void refreshCommands(String player);

    /** A command a plugin adds, so that the server lists and completes it, and whose it is. */
    void registerCommand(String name, String description, String plugin);

    /** A setting of the server by name ("motd", "max_players", "port", "version", "minecraft"). */
    String setting(String name);

    /** Something asked of the server by name, about `a` and `b`: the door for what has no call of its own ("" where there is no answer). */
    String ask(String what, String a, String b);

    /** Something of a connection plugins have a hand in: a packet for one side or the other, or how it stands (see `Wire`). */
    void wire(int id, int what, byte[] data);
}
