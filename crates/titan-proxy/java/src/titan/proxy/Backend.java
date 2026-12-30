package titan.proxy;

/** What the bridge asks of the proxy itself. */
public interface Backend {
    /** A line for the proxy's log: 0 for information, 1 a warning, 2 an error. */
    void log(int level, String line);

    /** Shows a player text (with section-sign colour codes). */
    void tell(String player, String text);

    void kick(String player, String reason);

    /** Sends a player to one of the proxy's servers; false if there is no server of that name. */
    boolean send(String player, String server);

    /** Runs a line as the proxy's console would. */
    void command(String line);

    /** Who is on, each as "name uuid server address protocol", then after a tab what each is known by (a skin): "name=value|signature". */
    String[] online();

    /** The servers behind the proxy, each as "name address". */
    String[] servers();

    /** A command plugins add, so that the proxy offers it. */
    void registerCommand(String name, String plugin);

    /** Whether a player is one of the proxy's admins. */
    boolean isAdmin(String player);

    /** A setting or fact of the proxy by name: version, bind, motd, max_players, online_mode. */
    String setting(String name);

    /** The cached status JSON of one backend server, or "" when it has none. */
    default String serverPing(String server) {
        return setting("ping:" + server);
    }

    /** A plugin message from this player to the server they are on. */
    default void message(String player, String channel, byte[] data) { }
}
