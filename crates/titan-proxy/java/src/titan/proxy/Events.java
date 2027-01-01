package titan.proxy;

import com.mojang.brigadier.tree.RootCommandNode;
import com.velocitypowered.api.command.CommandResult;
import com.velocitypowered.api.event.Continuation;
import com.velocitypowered.api.event.EventHandler;
import com.velocitypowered.api.event.EventTask;
import com.velocitypowered.api.event.PostOrder;
import com.velocitypowered.api.event.ResultedEvent;
import com.velocitypowered.api.event.Subscribe;
import com.velocitypowered.api.event.command.CommandExecuteEvent;
import com.velocitypowered.api.event.command.PlayerAvailableCommandsEvent;
import com.velocitypowered.api.event.command.PostCommandInvocationEvent;
import com.velocitypowered.api.event.connection.ConnectionHandshakeEvent;
import com.velocitypowered.api.event.connection.DisconnectEvent;
import com.velocitypowered.api.event.connection.LoginEvent;
import com.velocitypowered.api.event.connection.PluginMessageEvent;
import com.velocitypowered.api.event.connection.PostLoginEvent;
import com.velocitypowered.api.event.connection.PreLoginEvent;
import com.velocitypowered.api.event.connection.PreTransferEvent;
import com.velocitypowered.api.event.permission.PermissionsSetupEvent;
import com.velocitypowered.api.event.player.CookieReceiveEvent;
import com.velocitypowered.api.event.player.CookieRequestEvent;
import com.velocitypowered.api.event.player.CookieStoreEvent;
import com.velocitypowered.api.event.player.GameProfileRequestEvent;
import com.velocitypowered.api.event.player.KickedFromServerEvent;
import com.velocitypowered.api.event.player.PlayerChannelRegisterEvent;
import com.velocitypowered.api.event.player.PlayerChannelUnregisterEvent;
import com.velocitypowered.api.event.player.PlayerChatEvent;
import com.velocitypowered.api.event.player.PlayerChooseInitialServerEvent;
import com.velocitypowered.api.event.player.PlayerClientBrandEvent;
import com.velocitypowered.api.event.player.PlayerClientLoadedWorldEvent;
import com.velocitypowered.api.event.player.PlayerModInfoEvent;
import com.velocitypowered.api.event.player.PlayerResourcePackStatusEvent;
import com.velocitypowered.api.event.player.PlayerSettingsChangedEvent;
import com.velocitypowered.api.event.player.ServerConnectedEvent;
import com.velocitypowered.api.event.player.ServerLoginPluginMessageEvent;
import com.velocitypowered.api.event.player.ServerPostConnectEvent;
import com.velocitypowered.api.event.player.ServerPreConnectEvent;
import com.velocitypowered.api.event.player.ServerResourcePackRemoveEvent;
import com.velocitypowered.api.event.player.ServerResourcePackSendEvent;
import com.velocitypowered.api.event.player.TabCompleteEvent;
import com.velocitypowered.api.event.player.configuration.PlayerConfigurationEvent;
import com.velocitypowered.api.event.player.configuration.PlayerEnterConfigurationEvent;
import com.velocitypowered.api.event.player.configuration.PlayerEnteredConfigurationEvent;
import com.velocitypowered.api.event.player.configuration.PlayerFinishConfigurationEvent;
import com.velocitypowered.api.event.player.configuration.PlayerFinishedConfigurationEvent;
import com.velocitypowered.api.event.proxy.ListenerBoundEvent;
import com.velocitypowered.api.event.proxy.ListenerCloseEvent;
import com.velocitypowered.api.event.proxy.ProxyInitializeEvent;
import com.velocitypowered.api.event.proxy.ProxyPingEvent;
import com.velocitypowered.api.event.proxy.ProxyPreShutdownEvent;
import com.velocitypowered.api.event.proxy.ProxyReloadEvent;
import com.velocitypowered.api.event.proxy.ProxyShutdownEvent;
import com.velocitypowered.api.event.proxy.server.ServerRegisteredEvent;
import com.velocitypowered.api.event.proxy.server.ServerUnregisteredEvent;
import com.velocitypowered.api.event.query.ProxyQueryEvent;
import com.velocitypowered.api.command.CommandSource;
import com.velocitypowered.api.network.HandshakeIntent;
import com.velocitypowered.api.network.ListenerType;
import com.velocitypowered.api.permission.PermissionProvider;
import com.velocitypowered.api.permission.PermissionSubject;
import com.velocitypowered.api.proxy.InboundConnection;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ServerConnection;
import com.velocitypowered.api.proxy.messages.ChannelIdentifier;
import com.velocitypowered.api.proxy.messages.ChannelMessageSink;
import com.velocitypowered.api.proxy.messages.ChannelMessageSource;
import com.velocitypowered.api.proxy.player.PlayerSettings;
import com.velocitypowered.api.proxy.player.ResourcePackInfo;
import com.velocitypowered.api.proxy.server.QueryResponse;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerPing;
import com.velocitypowered.api.util.GameProfile;
import com.velocitypowered.api.util.ModInfo;
import java.lang.reflect.Method;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.TimeUnit;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;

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
    public void modInfo(Player player, ModInfo info) {
        if (Stub.behind(player) instanceof People.One one) {
            one.mod = info;
        }
        tell(new PlayerModInfoEvent(player, info));
    }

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

    /** A connection shaking hands with the proxy, and what it came to do. */
    public ConnectionHandshakeEvent handshake(InboundConnection connection) { return tell(new ConnectionHandshakeEvent(connection)); }
    public ConnectionHandshakeEvent handshake(InboundConnection connection, HandshakeIntent intent) { return tell(new ConnectionHandshakeEvent(connection, intent)); }

    /** A player at the login screen before the proxy looks up their profile. */
    public PreLoginEvent preLogin(InboundConnection connection, String username) { return tell(new PreLoginEvent(connection, username)); }
    public PreLoginEvent preLogin(InboundConnection connection, String username, UUID id) { return tell(new PreLoginEvent(connection, username, id)); }

    /** A player logging in at the proxy, whose result plugins may deny with a reason. */
    public LoginEvent login(Player player) { return tell(new LoginEvent(player)); }
    public LoginEvent login(Player player, String serverIdHash) { return tell(new LoginEvent(player, serverIdHash)); }

    /** A player about to be transferred to another host, which plugins may cancel. */
    public PreTransferEvent preTransfer(Player player, InetSocketAddress address) { return tell(new PreTransferEvent(player, address)); }

    /** Setting up how a subject's permissions are decided. */
    public PermissionsSetupEvent permissionsSetup(PermissionSubject subject, PermissionProvider provider) { return tell(new PermissionsSetupEvent(subject, provider)); }

    /** A command line about to be run, whose result plugins may deny or replace. */
    public CommandExecuteEvent commandExecute(CommandSource source, String command) { return tell(new CommandExecuteEvent(source, command)); }
    public CommandExecuteEvent commandExecute(CommandSource source, String command, CommandExecuteEvent.InvocationInfo info) {
        return tell(new CommandExecuteEvent(source, command, info));
    }

    /** The commands available to a player, which plugins may add to or trim. */
    public PlayerAvailableCommandsEvent availableCommands(Player player, RootCommandNode<?> root) {
        return tell(new PlayerAvailableCommandsEvent(player, root));
    }

    /** A command that has just finished running. */
    public PostCommandInvocationEvent postCommandInvocation(CommandSource source, String command, CommandResult result) {
        return tell(new PostCommandInvocationEvent(source, command, result));
    }

    /** The proxy's own lifecycle. */
    public ProxyInitializeEvent proxyInitialize() { return tell(new ProxyInitializeEvent()); }
    public ProxyPreShutdownEvent proxyPreShutdown() { return tell(new ProxyPreShutdownEvent()); }
    public ProxyReloadEvent proxyReload() { return tell(new ProxyReloadEvent()); }
    public ProxyShutdownEvent proxyShutdown() { return tell(new ProxyShutdownEvent()); }

    /** A listener opening or closing. */
    public ListenerBoundEvent listenerBound(InetSocketAddress address, ListenerType type) { return tell(new ListenerBoundEvent(address, type)); }
    public ListenerCloseEvent listenerClose(InetSocketAddress address, ListenerType type) { return tell(new ListenerCloseEvent(address, type)); }

    /** The server list answer the proxy is about to give, which plugins may change or deny. */
    public ProxyPingEvent proxyPing(InboundConnection connection, ServerPing ping) { return tell(new ProxyPingEvent(connection, ping)); }

    /** A server added to or removed from the proxy. */
    public ServerRegisteredEvent serverRegistered(RegisteredServer server) { return tell(new ServerRegisteredEvent(server)); }
    public ServerUnregisteredEvent serverUnregistered(RegisteredServer server) { return tell(new ServerUnregisteredEvent(server)); }

    /** A query to the proxy, whose answer plugins may change. */
    public ProxyQueryEvent proxyQuery(ProxyQueryEvent.QueryType type, InetAddress querier, QueryResponse response) {
        return tell(new ProxyQueryEvent(type, querier, response));
    }

    /** Cookies the server stored for, asked of, or received from a player. */
    public CookieStoreEvent cookieStore(Player player, Key key, byte[] data) {
        CookieStoreEvent event = tell(new CookieStoreEvent(player, key, data));
        if (event.getResult().isAllowed() && Stub.behind(player) instanceof People.One one) {
            one.storeCookie(key, data);
        }
        return event;
    }

    public CookieRequestEvent cookieRequest(Player player, Key key) {
        CookieRequestEvent event = tell(new CookieRequestEvent(player, key));
        if (event.getResult().isAllowed() && Stub.behind(player) instanceof People.One one && one.cookies.containsKey(key)) {
            cookieReceive(player, key, one.cookies.get(key));
        }
        return event;
    }

    public CookieReceiveEvent cookieReceive(Player player, Key key, byte[] data) { return tell(new CookieReceiveEvent(player, key, data)); }

    /** The profile a player will have, before they log in to a server; a skin plugin may set it. */
    public GameProfileRequestEvent gameProfileRequest(InboundConnection connection, GameProfile original, boolean onlineMode) {
        return tell(new GameProfileRequestEvent(connection, original, onlineMode));
    }

    /** A player thrown off a backend server, whose result plugins may disconnect, notify or redirect them. */
    public KickedFromServerEvent kickedFromServer(Player player, RegisteredServer server, Component reason,
            boolean duringConnect, KickedFromServerEvent.ServerKickResult result) {
        return tell(new KickedFromServerEvent(player, server, reason, duringConnect, result));
    }
    public KickedFromServerEvent kickedFromServer(Player player, RegisteredServer server, Component reason,
            Component friendly, boolean duringConnect, KickedFromServerEvent.ServerKickResult result) {
        return tell(new KickedFromServerEvent(player, server, reason, friendly, duringConnect, result));
    }

    /** Channels the player's client registered or unregistered for plugin messages. */
    public PlayerChannelRegisterEvent playerChannelRegister(Player player, List<ChannelIdentifier> channels) {
        return tell(new PlayerChannelRegisterEvent(player, channels));
    }
    public PlayerChannelUnregisterEvent playerChannelUnregister(Player player, List<ChannelIdentifier> channels) {
        return tell(new PlayerChannelUnregisterEvent(player, channels));
    }

    /** Which server a newly logged-in player is sent to first. */
    public PlayerChooseInitialServerEvent playerChooseInitialServer(Player player, RegisteredServer initial) {
        return tell(new PlayerChooseInitialServerEvent(player, initial));
    }

    /** What brand the player's client says it is. */
    public PlayerClientBrandEvent playerClientBrand(Player player, String brand) {
        if (Stub.behind(player) instanceof People.One one) {
            one.brand = brand;
        }
        return tell(new PlayerClientBrandEvent(player, brand));
    }

    /** A player's client finishing loading the world of the server it is on. */
    public PlayerClientLoadedWorldEvent playerClientLoadedWorld(Player player) {
        if (Stub.behind(player) instanceof People.One one) {
            one.loaded = true;
        }
        return tell(new PlayerClientLoadedWorldEvent(player));
    }

    /** A change to what the player's client is set to. */
    public PlayerSettingsChangedEvent playerSettingsChanged(Player player, PlayerSettings settings) {
        if (Stub.behind(player) instanceof People.One one) {
            one.settings = settings;
        }
        return tell(new PlayerSettingsChangedEvent(player, settings));
    }

    /** A login plugin message from a backend server, which plugins may answer. */
    public ServerLoginPluginMessageEvent serverLoginPluginMessage(ServerConnection connection, ChannelIdentifier id, byte[] contents, int sequenceId) {
        return tell(new ServerLoginPluginMessageEvent(connection, id, contents, sequenceId));
    }

    /** A player having finished connecting to a server. */
    public ServerPostConnectEvent serverPostConnect(Player player, RegisteredServer previous) {
        return tell(new ServerPostConnectEvent(player, previous));
    }

    /** A backend server taking away or sending a resource pack to a player. */
    public ServerResourcePackRemoveEvent serverResourcePackRemove(UUID packId, ServerConnection connection) {
        return tell(new ServerResourcePackRemoveEvent(packId, connection));
    }
    public ServerResourcePackSendEvent serverResourcePackSend(ResourcePackInfo received, ServerConnection connection) {
        return tell(new ServerResourcePackSendEvent(received, connection));
    }

    /** Suggestions for the word a player is typing, which plugins may change. */
    public TabCompleteEvent tabComplete(Player player, String partial, List<String> suggestions) {
        return tell(new TabCompleteEvent(player, partial, suggestions));
    }

    /** The stages of a player entering and finishing configuration with a backend server. */
    public PlayerConfigurationEvent configuration(Player player, ServerConnection server) {
        return tell(new PlayerConfigurationEvent(player, server));
    }
    public PlayerEnterConfigurationEvent enterConfiguration(Player player, ServerConnection server) {
        return tell(new PlayerEnterConfigurationEvent(player, server));
    }
    public PlayerEnteredConfigurationEvent enteredConfiguration(Player player, ServerConnection server) {
        return tell(new PlayerEnteredConfigurationEvent(player, server));
    }
    public PlayerFinishConfigurationEvent finishConfiguration(Player player, ServerConnection server) {
        return tell(new PlayerFinishConfigurationEvent(player, server));
    }
    public PlayerFinishedConfigurationEvent finishedConfiguration(Player player, ServerConnection server) {
        return tell(new PlayerFinishedConfigurationEvent(player, server));
    }

    /** Short forms of events whose constructors allow leaving out optional details. */
    public PlayerResourcePackStatusEvent resourcePackStatus(Player player, PlayerResourcePackStatusEvent.Status status) {
        return resourcePackStatus(player, status, null);
    }
    public PlayerResourcePackStatusEvent resourcePackStatus(Player player, UUID packId, PlayerResourcePackStatusEvent.Status status, ResourcePackInfo pack) {
        PlayerResourcePackStatusEvent event = tell(new PlayerResourcePackStatusEvent(player, packId, status, pack));
        if (Stub.behind(player) instanceof People.One one) {
            one.answered(status, pack);
        }
        return event;
    }
    public ServerPreConnectEvent serverPreConnect(Player player, RegisteredServer to) {
        return tell(new ServerPreConnectEvent(player, to));
    }
    public ServerConnectedEvent serverConnected(Player player, RegisteredServer now) {
        return serverConnected(player, now, null);
    }
    public ServerPostConnectEvent serverPostConnect(Player player) {
        return serverPostConnect(player, null);
    }

    /** Results Velocity event listeners set on the events told above. */
    public ResultedEvent.ComponentResult loginAllowed() { return ResultedEvent.ComponentResult.allowed(); }
    public ResultedEvent.ComponentResult loginDenied(Component why) { return ResultedEvent.ComponentResult.denied(why); }
    public PreLoginEvent.PreLoginComponentResult preLoginAllowed() { return PreLoginEvent.PreLoginComponentResult.allowed(); }
    public PreLoginEvent.PreLoginComponentResult preLoginDenied(Component why) { return PreLoginEvent.PreLoginComponentResult.denied(why); }
    public PluginMessageEvent.ForwardResult pluginMessageForward() { return PluginMessageEvent.ForwardResult.forward(); }
    public PluginMessageEvent.ForwardResult pluginMessageHandled() { return PluginMessageEvent.ForwardResult.handled(); }
    public CommandExecuteEvent.CommandResult commandRun(String line) { return CommandExecuteEvent.CommandResult.command(line); }
    public PlayerChatEvent.ChatResult chatAllowed() { return PlayerChatEvent.ChatResult.allowed(); }
    public ServerPreConnectEvent.ServerResult serverAllowed(RegisteredServer to) { return ServerPreConnectEvent.ServerResult.allowed(to); }
    public ServerPreConnectEvent.ServerResult serverDenied() { return ServerPreConnectEvent.ServerResult.denied(); }
    public KickedFromServerEvent.ServerKickResult kickDisconnect(Component why) { return KickedFromServerEvent.DisconnectPlayer.create(why); }
    public KickedFromServerEvent.ServerKickResult kickNotify(Component message) { return KickedFromServerEvent.Notify.create(message); }
    public KickedFromServerEvent.ServerKickResult kickRedirect(RegisteredServer to, Component message) { return KickedFromServerEvent.RedirectPlayer.create(to, message); }
    public ServerLoginPluginMessageEvent.ResponseResult loginPluginReply(byte[] response) { return ServerLoginPluginMessageEvent.ResponseResult.reply(response); }
    public PreTransferEvent.TransferResult transferTo(InetSocketAddress address) { return PreTransferEvent.TransferResult.transferTo(address); }
}
