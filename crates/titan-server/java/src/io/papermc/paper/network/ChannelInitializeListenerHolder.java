package io.papermc.paper.network;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;
import net.kyori.adventure.key.Key;

/** Where plugins ask to be told of connections, under the name Paper has it. */
public final class ChannelInitializeListenerHolder {
    private static final Map<Key, ChannelInitializeListener> LISTENERS = new LinkedHashMap<>();

    private ChannelInitializeListenerHolder() {}

    public static synchronized boolean hasListener(Key key) { return LISTENERS.containsKey(key); }

    public static synchronized void addListener(Key key, ChannelInitializeListener listener) {
        LISTENERS.put(key, listener);
        titan.bridge.Host.wired(true);
    }

    public static synchronized ChannelInitializeListener removeListener(Key key) {
        ChannelInitializeListener was = LISTENERS.remove(key);
        titan.bridge.Host.wired(!LISTENERS.isEmpty());
        return was;
    }

    public static synchronized Map<Key, ChannelInitializeListener> getListeners() { return Collections.unmodifiableMap(new LinkedHashMap<>(LISTENERS)); }

    /** Lets each of them know of a connection. */
    public static void callListeners(io.netty.channel.Channel channel) {
        getListeners().values().forEach(listener -> listener.afterInitChannel(channel));
    }
}
