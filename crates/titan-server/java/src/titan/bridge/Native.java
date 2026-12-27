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
    @Override public native double[] position(String player);
    @Override public native void teleport(String player, double x, double y, double z, float yaw, float pitch);
    @Override public native void registerCommand(String name, String description);
    @Override public native String setting(String name);
}
