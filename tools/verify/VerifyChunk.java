import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;

public class VerifyChunk {
    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        byte[] bytes = Files.readAllBytes(Path.of(args[0]));
        ByteBuf raw = Unpooled.wrappedBuffer(bytes);
        RegistryFriendlyByteBuf buf = new RegistryFriendlyByteBuf(raw, RegistryAccess.EMPTY);
        ClientboundLevelChunkWithLightPacket p = ClientboundLevelChunkWithLightPacket.STREAM_CODEC.decode(buf);
        var l = p.lightData();
        System.out.println("decoded chunk x=" + p.x() + " z=" + p.z());
        System.out.println("skyYMask=" + l.skyYMask() + " blockYMask=" + l.blockYMask()
            + " emptySky=" + l.emptySkyYMask() + " emptyBlock=" + l.emptyBlockYMask());
        System.out.println("skyUpdates=" + l.skyUpdates().size() + " blockUpdates=" + l.blockUpdates().size());
        System.out.println("heightmaps=" + p.chunkData().getHeightmaps().keySet());
        System.out.println("unread bytes after decode: " + raw.readableBytes());
        if (raw.readableBytes() != 0) { System.out.println("FAIL: packet larger than expected"); System.exit(1); }
        System.out.println("OK");
    }
}
