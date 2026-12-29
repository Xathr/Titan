package titan.bridge;

/**
 * What stands behind a player in the game's own server, as far as a plugin that is after the
 * player's connection goes looking for it: the player, what it listens with, its connection, and
 * the channel of that. They have the names such plugins know them by and nothing else of theirs.
 */
public final class Handles {
    private Handles() {}

    /** What the class of a player has beyond what the API says. */
    public interface CraftPlayer extends org.bukkit.entity.Player {
        ServerPlayer getHandle();
        void addChannel(String channel);
        void removeChannel(String channel);
    }

    /** What the class of the server has beyond what the API says. */
    public interface CraftServer extends org.bukkit.Server {
        Object getServer();
    }

    public static final class ServerPlayer {
        public final ServerGamePacketListenerImpl connection;
        ServerPlayer(io.netty.channel.Channel channel) { connection = new ServerGamePacketListenerImpl(channel); }
    }

    public static final class ServerGamePacketListenerImpl {
        public final Connection connection;
        ServerGamePacketListenerImpl(io.netty.channel.Channel channel) { connection = new Connection(channel); }
    }

    public static final class Connection {
        /** Null while no plugin has asked to be told of connections (see {@link Wire}). */
        public final io.netty.channel.Channel channel;
        Connection(io.netty.channel.Channel channel) { this.channel = channel; }
    }
}
