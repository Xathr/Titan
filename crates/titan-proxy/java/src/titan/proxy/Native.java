package titan.proxy;

/** {@link Backend} by calls into the proxy itself, which registers these when it starts Java. */
final class Native implements Backend {
    @Override public native void log(int level, String line);
    @Override public native void tell(String player, String text);
    @Override public native void kick(String player, String reason);
    @Override public native boolean send(String player, String server);
    @Override public native void command(String line);
    @Override public native String[] online();
    @Override public native String[] servers();
    @Override public native void registerCommand(String name, String plugin);
    @Override public native boolean isAdmin(String player);
    @Override public native String setting(String name);
    @Override public native void message(String player, String channel, byte[] data);
}
