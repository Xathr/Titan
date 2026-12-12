import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.Collections;
import java.util.Iterator;
import net.minecraft.core.Holder;
import net.minecraft.core.IdMap;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.Strategy;

/** Decodes a captured chunk packet with the vanilla codecs and fails on any mismatch. */
public class VerifyChunk {
    static final int SECTIONS = 24;

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();

        ByteBuf raw = Unpooled.wrappedBuffer(Files.readAllBytes(Path.of(args[0])));
        RegistryFriendlyByteBuf buf = new RegistryFriendlyByteBuf(raw, RegistryAccess.EMPTY);
        ClientboundLevelChunkWithLightPacket p = ClientboundLevelChunkWithLightPacket.STREAM_CODEC.decode(buf);
        var light = p.lightData();
        System.out.println("packet: chunk " + p.x() + "," + p.z() + ", sky light sections " + light.skyYMask()
            + ", " + light.skyUpdates().size() + " sky arrays");
        System.out.println("heightmaps: " + p.chunkData().getHeightmaps().keySet());
        if (raw.readableBytes() != 0) fail("packet has " + raw.readableBytes() + " unread bytes");

        // The section buffer, read with the vanilla section reader.
        // Biome contents are irrelevant to the wire format, so use a placeholder.
        Holder<Biome> placeholder = Holder.direct(null);
        IdMap<Holder<Biome>> biomes = new IdMap<>() {
            public int getId(Holder<Biome> h) { return 0; }
            public Holder<Biome> byId(int id) { return placeholder; }
            public int size() { return 64; }
            public Iterator<Holder<Biome>> iterator() { return Collections.emptyIterator(); }
        };
        var factory = new PalettedContainerFactory(
            Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY), Blocks.AIR.defaultBlockState(), null,
            Strategy.createForBiomes(biomes), placeholder, null);
        FriendlyByteBuf data = p.chunkData().getReadBuffer();
        for (int i = 0; i < SECTIONS; i++) {
            LevelChunkSection section = new LevelChunkSection(factory);
            section.read(data);
            if (i == 0) {
                for (int y = 0; y < 6; y++) {
                    System.out.println("  y=" + (-64 + y) + ": " + section.getBlockState(3, y, 9).getBlock().getDescriptionId());
                }
                if (section.getBlockState(0, 0, 0).getBlock() != Blocks.BEDROCK) fail("layer 0 is not bedrock");
                if (section.getBlockState(5, 1, 5).getBlock() != Blocks.DIRT) fail("layer 1 is not dirt");
                if (section.getBlockState(5, 3, 5).getBlock() != Blocks.GRASS_BLOCK) fail("layer 3 is not grass");
                if (!section.getBlockState(5, 4, 5).isAir()) fail("layer 4 is not air");
            } else if (!section.hasOnlyAir()) {
                fail("section " + i + " should be empty");
            }
        }
        if (data.readableBytes() != 0) fail("section buffer has " + data.readableBytes() + " unread bytes");
        System.out.println("sections: all " + SECTIONS + " decoded, no bytes left over");
        System.out.println("OK");
    }

    static void fail(String why) {
        System.out.println("FAIL: " + why);
        System.exit(1);
    }
}
