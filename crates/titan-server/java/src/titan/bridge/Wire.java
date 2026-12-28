package titan.bridge;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.UnpooledByteBufAllocator;
import io.netty.channel.AbstractChannel;
import io.netty.channel.Channel;
import io.netty.channel.ChannelConfig;
import io.netty.channel.ChannelHandlerContext;
import io.netty.channel.ChannelInboundHandlerAdapter;
import io.netty.channel.ChannelInitializer;
import io.netty.channel.ChannelMetadata;
import io.netty.channel.ChannelOutboundBuffer;
import io.netty.channel.ChannelOutboundHandlerAdapter;
import io.netty.channel.ChannelPromise;
import io.netty.channel.DefaultChannelConfig;
import io.netty.channel.DefaultEventLoop;
import io.netty.channel.DefaultEventLoopGroup;
import io.netty.channel.EventLoop;
import io.netty.channel.EventLoopGroup;
import io.netty.util.ReferenceCountUtil;
import io.netty.util.concurrent.DefaultThreadFactory;
import io.papermc.paper.network.ChannelInitializeListenerHolder;
import java.net.InetSocketAddress;
import java.net.SocketAddress;
import java.nio.channels.ClosedChannelException;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * A connection as plugins see it: a netty channel, with handlers under the names the game gives
 * its own. Titan does the sending, the framing, the compressing and the encrypting; what goes
 * through here are whole packets, their number first. It is only there while a plugin has asked
 * to be told of connections.
 */
final class Wire extends AbstractChannel {
    /** What Titan is told: a packet for the player's game, one for the server, and so on. */
    static final int TO_CLIENT = 0, TO_SERVER = 1, READ = 2, WRITTEN = 3, CLOSED = 4;

    private static final ChannelMetadata METADATA = new ChannelMetadata(false);
    private static final Map<Integer, Wire> ALL = new ConcurrentHashMap<>();
    private static EventLoopGroup loops;

    private final int id;
    private final InetSocketAddress from;
    private final ChannelConfig config = new DefaultChannelConfig(this);
    private volatile boolean open = true;

    private Wire(int id, InetSocketAddress from) {
        super(null);
        this.id = id;
        this.from = from;
        // (Plain memory, given back at once: a pool keeps megabytes for each thread.)
        config.setAllocator(new UnpooledByteBufAllocator(false));
    }

    private static synchronized EventLoopGroup loops() {
        if (loops == null) {
            loops = new DefaultEventLoopGroup(Math.min(2, Runtime.getRuntime().availableProcessors()), new DefaultThreadFactory("Titan connections", true));
        }
        return loops;
    }

    /** The connection from an address, if plugins have a hand in it. */
    static Channel of(InetSocketAddress from) {
        for (Wire wire : ALL.values()) {
            // (By port: behind a proxy the player's own address is known only later, and its port is the proxy's.)
            if (wire.from.getPort() == from.getPort()) {
                return wire;
            }
        }
        return null;
    }

    static void opened(int id, String address, int port) {
        Wire wire = new Wire(id, new InetSocketAddress(address, port));
        ALL.put(id, wire);
        wire.pipeline().addLast(new ChannelInitializer<Channel>() {
            @Override protected void initChannel(Channel channel) {
                // (The ones that have nothing to do are places for plugins to put theirs beside.)
                channel.pipeline()
                    .addLast("splitter", new ChannelInboundHandlerAdapter())
                    .addLast("decoder", new ChannelInboundHandlerAdapter())
                    .addLast("prepender", new ChannelOutboundHandlerAdapter())
                    .addLast("encoder", new ChannelOutboundHandlerAdapter())
                    .addLast("packet_handler", wire.new Last());
                ChannelInitializeListenerHolder.callListeners(channel);
            }

            @Override public void exceptionCaught(ChannelHandlerContext context, Throwable thrown) {
                failed("being told of " + wire.from, thrown);
                context.close();
            }
        });
        loops().register(wire);
    }

    /** A packet came from the player's game. */
    static void read(int id, byte[] packet) {
        Wire wire = ALL.get(id);
        if (wire == null) {
            return;
        }
        wire.eventLoop().execute(() -> {
            try {
                wire.pipeline().fireChannelRead(wire.alloc().buffer(packet.length).writeBytes(packet));
                wire.pipeline().fireChannelReadComplete();
            } finally {
                Host.backend.wire(id, READ, null);
            }
        });
    }

    /** The server has a packet for the player's game. */
    static void write(int id, byte[] packet) {
        Wire wire = ALL.get(id);
        if (wire == null) {
            return;
        }
        wire.eventLoop().execute(() ->
            // (A plugin that holds a packet back has its writing fail: that is no fault.)
            wire.writeAndFlush(wire.alloc().buffer(packet.length).writeBytes(packet)).addListener(done -> Host.backend.wire(id, WRITTEN, null)));
    }

    /** The connection is over. */
    static void over(int id) {
        Wire wire = ALL.get(id);
        if (wire != null) {
            wire.eventLoop().execute(wire::close);
        }
    }

    /** The end of the line for what the player's game sends: on to the server. */
    private final class Last extends ChannelInboundHandlerAdapter {
        @Override public void channelRead(ChannelHandlerContext context, Object message) {
            try {
                if (message instanceof ByteBuf packet && packet.isReadable()) {
                    Host.backend.wire(id, TO_SERVER, bytes(packet));
                }
            } finally {
                ReferenceCountUtil.release(message);
            }
        }

        @Override public void exceptionCaught(ChannelHandlerContext context, Throwable thrown) {
            if (open) {
                failed("handling what " + from + " sent", thrown);
                context.close();
            }
        }
    }

    /** (A line and no more: anybody can send what a plugin will choke on, as often as they like.) */
    private static void failed(String doing, Throwable thrown) {
        Throwable first = thrown;
        while (first.getCause() != null && first.getCause() != first) {
            first = first.getCause();
        }
        String said = String.valueOf(first).lines().findFirst().orElse("");
        Host.backend.log(1, "A Java plugin failed while " + doing + ", and the connection is closed: " + said);
    }

    private static byte[] bytes(ByteBuf packet) {
        byte[] all = new byte[packet.readableBytes()];
        packet.getBytes(packet.readerIndex(), all);
        return all;
    }

    @Override protected void doWrite(ChannelOutboundBuffer waiting) {
        for (Object message = waiting.current(); message != null; message = waiting.current()) {
            if (message instanceof ByteBuf packet && packet.isReadable()) {
                Host.backend.wire(id, TO_CLIENT, bytes(packet));
            }
            waiting.remove();
        }
    }

    @Override protected void doClose() {
        open = false;
        ALL.remove(id);
        Host.backend.wire(id, CLOSED, null);
    }

    @Override protected AbstractUnsafe newUnsafe() {
        return new AbstractUnsafe() {
            @Override public void connect(SocketAddress to, SocketAddress local, ChannelPromise promise) { promise.setFailure(open ? new java.nio.channels.AlreadyConnectedException() : new ClosedChannelException()); }
        };
    }
    @Override protected boolean isCompatible(EventLoop loop) { return loop instanceof DefaultEventLoop; }
    @Override protected SocketAddress localAddress0() { return new InetSocketAddress(java.net.InetAddress.getLoopbackAddress(), Host.port()); }
    @Override protected SocketAddress remoteAddress0() { return from; }
    @Override protected void doBind(SocketAddress to) { throw new UnsupportedOperationException(); }
    @Override protected void doDisconnect() { doClose(); }
    @Override protected void doBeginRead() { }
    @Override public ChannelConfig config() { return config; }
    @Override public boolean isOpen() { return open; }
    @Override public boolean isActive() { return open; }
    @Override public ChannelMetadata metadata() { return METADATA; }
}
