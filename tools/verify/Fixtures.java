import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.time.Instant;
import java.util.*;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.chat.MessageSignature;
import net.minecraft.network.protocol.game.*;

/** Encodes serverbound chat packets with the vanilla codecs and prints them as hex. */
public class Fixtures {
    static String hex(ByteBuf b) {
        StringBuilder s = new StringBuilder();
        while (b.isReadable()) s.append(String.format("%02x", b.readUnsignedByte()));
        return s.toString();
    }

    static <T> void dump(String name, net.minecraft.network.codec.StreamCodec<? super RegistryFriendlyByteBuf, T> codec, T packet) {
        ByteBuf raw = Unpooled.buffer();
        codec.encode(new RegistryFriendlyByteBuf(raw, RegistryAccess.EMPTY), packet);
        System.out.println("FIXTURE " + name + " " + hex(raw));
    }

    public static void main(String[] args) {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        BitSet acked = new BitSet(); acked.set(0); acked.set(19);
        var update = new LastSeenMessages.Update(3, acked, (byte) 0x5A);
        dump("chat_unsigned", ServerboundChatPacket.STREAM_CODEC,
            new ServerboundChatPacket("hello world", Instant.ofEpochMilli(1700000000123L), 42L, Optional.empty(), update));
        byte[] sig = new byte[256]; for (int i = 0; i < 256; i++) sig[i] = (byte) i;
        dump("chat_signed", ServerboundChatPacket.STREAM_CODEC,
            new ServerboundChatPacket("signed é", Instant.ofEpochMilli(5L), -7L, Optional.of(new MessageSignature(sig)), update));
        dump("chat_command", ServerboundChatCommandPacket.STREAM_CODEC, new ServerboundChatCommandPacket("list"));
    }
}
