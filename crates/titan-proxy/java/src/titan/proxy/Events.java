package titan.proxy;

import com.velocitypowered.api.event.Continuation;
import com.velocitypowered.api.event.EventHandler;
import com.velocitypowered.api.event.EventTask;
import com.velocitypowered.api.event.PostOrder;
import com.velocitypowered.api.event.Subscribe;
import com.velocitypowered.api.event.connection.DisconnectEvent;
import com.velocitypowered.api.event.connection.PluginMessageEvent;
import com.velocitypowered.api.event.connection.PostLoginEvent;
import com.velocitypowered.api.event.player.PlayerChatEvent;
import com.velocitypowered.api.event.player.PlayerModInfoEvent;
import com.velocitypowered.api.event.player.PlayerResourcePackStatusEvent;
import com.velocitypowered.api.event.player.ServerConnectedEvent;
import com.velocitypowered.api.event.player.ServerPreConnectEvent;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.messages.ChannelIdentifier;
import com.velocitypowered.api.proxy.messages.ChannelMessageSink;
import com.velocitypowered.api.proxy.messages.ChannelMessageSource;
import com.velocitypowered.api.proxy.player.ResourcePackInfo;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.util.ModInfo;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;

/**
 * Where plugins listen for what happens on the proxy: a method marked {@code @Subscribe}
 * hears every event of the kind it takes, those of higher priority first. An event is told
 * to all its listeners before whoever fired it goes on, a listener that works on a thread of
 * its own being waited for (ten seconds at most).
 */
public final class Events {
    private record Heard(Object plugin, Object listener, Class<?> kind, short priority, EventHandler<Object> handler) { }

    private final List<Heard> all = new CopyOnWriteArrayList<>();

    private static short of(PostOrder order) {
        return switch (order) {
            case FIRST -> Short.MAX_VALUE - 1;
            case EARLY -> Short.MAX_VALUE / 2;
            case LATE -> Short.MIN_VALUE / 2;
            case LAST -> Short.MIN_VALUE + 1;
            default -> 0;
        };
    }

    private void add(Heard one) {
        all.add(one);
        List<Heard> sorted = new ArrayList<>(all);
        sorted.sort((a, b) -> Short.compare(b.priority, a.priority));
        all.clear();
        all.addAll(sorted);
    }

    public void register(Object plugin, Object listener) {
        for (Method m : listener.getClass().getDeclaredMethods()) {
            Subscribe how = m.getAnnotation(Subscribe.class);
            if (how == null || m.getParameterCount() < 1 || m.getParameterCount() > 2) {
                continue;
            }
            m.setAccessible(true);
            boolean continues = m.getParameterCount() == 2 && m.getParameterTypes()[1] == Continuation.class;
            short priority = how.priority() != 0 ? how.priority() : of(how.order());
            add(new Heard(plugin, listener, m.getParameterTypes()[0], priority, new EventHandler<>() {
                @Override
                public void execute(Object event) {
                    EventTask task = executeAsync(event);
                    if (task != null) {
                        await(task);
                    }
                }

                @Override
                public EventTask executeAsync(Object event) {
                    try {
                        if (continues) {
                            return EventTask.withContinuation(c -> {
                                try {
                                    m.invoke(listener, event, c);
                                } catch (ReflectiveOperationException e) {
                                    c.resumeWithException(e.getCause() != null ? e.getCause() : e);
                                }
                            });
                        }
                        return m.invoke(listener, event) instanceof EventTask task ? task : null;
                    } catch (ReflectiveOperationException e) {
                        Host.failed(plugin, "handling " + event.getClass().getSimpleName(), e.getCause() != null ? e.getCause() : e);
                        return null;
                    }
                }
            }));
        }
    }

    @SuppressWarnings("unchecked")
    public <E> void register(Object plugin, Class<E> kind, PostOrder order, EventHandler<E> handler) { add(new Heard(plugin, handler, kind, of(order), (EventHandler<Object>) handler)); }
    @SuppressWarnings("unchecked")
    public <E> void register(Object plugin, Class<E> kind, short priority, EventHandler<E> handler) { add(new Heard(plugin, handler, kind, priority, (EventHandler<Object>) handler)); }
    public void unregisterListeners(Object plugin) { all.removeIf(h -> h.plugin == plugin); }
    public void unregisterListener(Object plugin, Object listener) { all.removeIf(h -> h.plugin == plugin && h.listener == listener); }
    public <E> void unregister(Object plugin, EventHandler<E> handler) { all.removeIf(h -> h.plugin == plugin && h.listener == handler); }

    /** Whether anything listens for a kind of event. */
    boolean heard(Class<?> kind) {
        for (Heard one : all) {
            if (one.kind.isAssignableFrom(kind)) {
                return true;
            }
        }
        return false;
    }

    private static void await(EventTask task) {
        CompletableFuture<Void> done = new CompletableFuture<>();
        Continuation then = new Continuation() {
            @Override public void resume() { done.complete(null); }
            @Override public void resumeWithException(Throwable why) { done.completeExceptionally(why); }
        };
        if (task.requiresAsync()) {
            Host.scheduler.pool.execute(() -> task.execute(then));
        } else {
            task.execute(then);
        }
        try {
            done.get(10, TimeUnit.SECONDS);
        } catch (Exception e) {
            Host.backend.log(1, "A Velocity plugin's listener did not finish: " + e);
        }
    }

    /** Tells every listener of the event, in order, and hands the event back when all have heard it. */
    <E> E tell(E event) {
        for (Heard one : all) {
            if (!one.kind.isInstance(event)) {
                continue;
            }
            try {
                EventTask task = one.handler.executeAsync(event);
                if (task != null) {
                    await(task);
                }
            } catch (Throwable t) {
                Host.failed(one.plugin, "handling " + event.getClass().getSimpleName(), t);
            }
        }
        return event;
    }

    public <E> CompletableFuture<E> fire(E event) { return CompletableFuture.completedFuture(tell(event)); }

    /** What mods the player's client said it had, as Velocity tells plugins. */
    public void modInfo(Player player, ModInfo info) { tell(new PlayerModInfoEvent(player, info)); }

    /** How the player answered a resource pack offer; handed back so the caller can see if a plugin overrode a kick. */
    public PlayerResourcePackStatusEvent resourcePackStatus(Player player, PlayerResourcePackStatusEvent.Status status, ResourcePackInfo pack) {
        PlayerResourcePackStatusEvent event = tell(new PlayerResourcePackStatusEvent(player, status, pack));
        if (Stub.behind(player) instanceof People.One one) {
            one.answered(status, pack);
        }
        return event;
    }

    /** A plugin message on a channel, whose result says whether the proxy should forward it. */
    public PluginMessageEvent pluginMessage(ChannelMessageSource from, ChannelMessageSink to, ChannelIdentifier id, byte[] data) {
        return tell(new PluginMessageEvent(from, to, id, data));
    }

    /** Chat from a player, whose result gives the message plugins allow (or replace it with). */
    public PlayerChatEvent chat(Player player, String message) { return tell(new PlayerChatEvent(player, message)); }

    /** A player leaving the proxy, with the stage of login they left at. */
    public DisconnectEvent disconnect(Player player) { return disconnect(player, DisconnectEvent.LoginStatus.SUCCESSFUL_LOGIN); }
    public DisconnectEvent disconnect(Player player, DisconnectEvent.LoginStatus status) { return tell(new DisconnectEvent(player, status)); }

    /** A player who finished logging in and is ready for a server. */
    public PostLoginEvent postLogin(Player player) { return tell(new PostLoginEvent(player)); }

    /** A player now on a server, having come from another (null when they had just come in). */
    public ServerConnectedEvent serverConnected(Player player, RegisteredServer now, RegisteredServer before) {
        return tell(new ServerConnectedEvent(player, now, before));
    }

    /** A player about to connect to a server, whose result plugins may redirect or deny. */
    public ServerPreConnectEvent serverPreConnect(Player player, RegisteredServer to, RegisteredServer previous) {
        return tell(previous == null ? new ServerPreConnectEvent(player, to) : new ServerPreConnectEvent(player, to, previous));
    }
}
