package io.papermc.paper.network;

/** Told of each connection as it is opened, once the handlers of the game's own are in its pipeline. */
@FunctionalInterface
public interface ChannelInitializeListener {
    void afterInitChannel(io.netty.channel.Channel channel);
}
