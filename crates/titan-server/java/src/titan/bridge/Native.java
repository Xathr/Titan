package titan.bridge;

/** {@link Backend} by calls into the server itself, which registers these when it starts Java. */
final class Native implements Backend {
    @Override public native void log(int level, String line);
    @Override public native void tell(String player, String text);
    @Override public native void broadcast(String text);
    @Override public native void kick(String player, String reason);
    @Override public native void command(String line);
    @Override public native void commandAs(String player, String line);
    @Override public native String[] online();
    @Override public native boolean isOp(String player);
    @Override public native double[] state(String player);
    @Override public native String block(int x, int y, int z);
    @Override public native void setBlock(int x, int y, int z, String block);
    @Override public native void setGameMode(String player, int mode);
    @Override public native void give(String player, String item, int count);
    @Override public native void actionBar(String player, String text);
    @Override public native void title(String player, String title, String subtitle, int in, int stay, int out);
    @Override public native void sound(String player, String sound, float volume, float pitch);
    @Override public native void particle(String name, double x, double y, double z, int count);
    @Override public native String[] inventory(String player);
    @Override public native void setSlot(String player, int slot, String item, int count);
    @Override public native String[] names(String kind);
    @Override public native String defaultState(String block);
    @Override public native String blockState(int x, int y, int z);
    @Override public native void tellRich(String player, String json);
    @Override public native void chatCompletions(String player, int action, String words);
    @Override public native void menuMake(long menu, int slots);
    @Override public native void menuSet(long menu, int slot, String item, int count, String components);
    @Override public native void menuDrop(long menu);
    @Override public native void menuOpen(String player, long menu, int slots, String title);
    @Override public native void menuClose(String player);
    @Override public native String[] tag(String kind, String name);
    @Override public native String[] tagNames(String kind);
    @Override public native String[] listed(String list);
    @Override public native void feed(String player, int nutrition);
    @Override public native void ignite(String player, int seconds);
    @Override public native String[] blockProperties(String block);
    @Override public native long time();
    @Override public native void teleport(String player, double x, double y, double z, float yaw, float pitch);
    @Override public native void refreshCommands(String player);
    @Override public native void listening(int kinds);
    @Override public native void registerCommand(String name, String description, String plugin);
    @Override public native String setting(String name);
}
