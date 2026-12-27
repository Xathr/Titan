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

    /** x, y, z, yaw, pitch; null for nobody. */
    double[] position(String player);

    void teleport(String player, double x, double y, double z, float yaw, float pitch);

    /** A command plugins add, so that the server lists and completes it. */
    void registerCommand(String name, String description);

    /** A setting of the server by name ("motd", "max_players", "port", "version", "minecraft"). */
    String setting(String name);
}
