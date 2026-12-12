import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.*;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.IdMap;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.*;
import net.minecraft.world.level.biome.Biome;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.chunk.PalettedContainerFactory;
import net.minecraft.world.level.chunk.Strategy;
import net.minecraft.world.level.levelgen.Heightmap;

/**
 * Checks an edited chunk and block updates captured by capture_building.py
 * against the vanilla decoders: every edit is where it should be, the heightmaps
 * match the blocks, and the sky light matches what is above each block.
 */
public class VerifyEdits {
    static final int SECTIONS = 24, MIN_Y = -64;

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        Path dir = Path.of(args[0]);

        // Edits file: "x y z state".
        Map<String, Integer> expected = new LinkedHashMap<>();
        for (String line : Files.readAllLines(dir.resolve("edits.txt"))) {
            String[] p = line.trim().split(" ");
            expected.put(p[0] + "," + p[1] + "," + p[2], Integer.parseInt(p[3]));
        }

        // Block update and acknowledgement.
        RegistryAccess access = RegistryAccess.EMPTY;
        ByteBuf raw = Unpooled.wrappedBuffer(Files.readAllBytes(dir.resolve("block_update.bin")));
        var update = ClientboundBlockUpdatePacket.STREAM_CODEC.decode(new RegistryFriendlyByteBuf(raw, access));
        if (raw.readableBytes() != 0) fail("block update has leftover bytes");
        System.out.println("block update: " + update.getPos() + " -> " + update.getBlockState().getBlock().getDescriptionId());
        raw = Unpooled.wrappedBuffer(Files.readAllBytes(dir.resolve("ack.bin")));
        var ack = ClientboundBlockChangedAckPacket.STREAM_CODEC.decode(new FriendlyByteBuf(raw));
        if (raw.readableBytes() != 0) fail("ack has leftover bytes");
        System.out.println("ack: sequence " + ack.sequence());

        // The chunk.
        raw = Unpooled.wrappedBuffer(Files.readAllBytes(dir.resolve("chunk.bin")));
        var packet = ClientboundLevelChunkWithLightPacket.STREAM_CODEC.decode(new RegistryFriendlyByteBuf(raw, access));
        if (raw.readableBytes() != 0) fail("chunk has " + raw.readableBytes() + " unread bytes");

        Holder<Biome> placeholder = Holder.direct(null);
        IdMap<Holder<Biome>> biomes = new IdMap<>() {
            public int getId(Holder<Biome> h) { return 0; }
            public Holder<Biome> byId(int id) { return placeholder; }
            public int size() { return 64; }
            public Iterator<Holder<Biome>> iterator() { return Collections.emptyIterator(); }
        };
        var factory = new PalettedContainerFactory(Strategy.createForBlockStates(Block.BLOCK_STATE_REGISTRY),
            net.minecraft.world.level.block.Blocks.AIR.defaultBlockState(), null,
            Strategy.createForBiomes(biomes), placeholder, null);
        FriendlyByteBuf data = packet.chunkData().getReadBuffer();
        LevelChunkSection[] sections = new LevelChunkSection[SECTIONS];
        for (int i = 0; i < SECTIONS; i++) {
            sections[i] = new LevelChunkSection(factory);
            sections[i].read(data);
        }
        if (data.readableBytes() != 0) fail("section data has " + data.readableBytes() + " unread bytes");

        // Every edit is present; everything else is the flat world.
        int checked = 0;
        for (int x = 0; x < 16; x++) for (int z = 0; z < 16; z++) for (int y = MIN_Y; y < MIN_Y + 384; y++) {
            BlockState got = sections[(y - MIN_Y) >> 4].getBlockState(x, (y - MIN_Y) & 15, z);
            Integer want = expected.get(x + "," + y + "," + z);
            BlockState wantState = want != null ? Block.BLOCK_STATE_REGISTRY.byId(want)
                : flat(y);
            if (got != wantState) fail("block at " + x + "," + y + "," + z + " is " + got + ", expected " + wantState);
            if (want != null) { checked++; if (checked <= 12) System.out.println("  edit " + x + "," + y + "," + z + " = " + got.getBlock().getDescriptionId()); }
        }
        System.out.println("blocks: " + checked + " edits found, everything else is the flat world");

        // Heightmaps equal the first free layer above the highest block in each column.
        long[] surface = packet.chunkData().getHeightmaps().get(Heightmap.Types.WORLD_SURFACE);
        for (int x = 0; x < 16; x++) for (int z = 0; z < 16; z++) {
            int top = -1;
            for (int y = MIN_Y + 383; y >= MIN_Y; y--) {
                if (!sections[(y - MIN_Y) >> 4].getBlockState(x, (y - MIN_Y) & 15, z).isAir()) { top = y - MIN_Y; break; }
            }
            int index = z * 16 + x;
            int stored = (int) ((surface[index / 7] >>> ((index % 7) * 9)) & 0x1FF);
            if (stored != top + 1) fail("heightmap at " + x + "," + z + " is " + stored + ", expected " + (top + 1));
        }
        System.out.println("heightmaps: all 256 columns match the blocks");

        // Sky light: bright exactly where nothing is above, in every section the server sent.
        var light = packet.lightData();
        BitSet present = light.skyYMask();
        int lit = 0, dark = 0;
        int arrayIndex = 0;
        for (int j = 0; j < SECTIONS + 2; j++) {
            if (!present.get(j)) continue;
            byte[] array = light.skyUpdates().get(arrayIndex++);
            if (array.length != 2048) fail("light array is " + array.length + " bytes");
            int section = j - 1;
            for (int cell = 0; cell < 4096; cell++) {
                int x = cell & 15, z = (cell >> 4) & 15, ly = cell >> 8;
                int y = MIN_Y + section * 16 + ly;
                int top = -1;
                for (int yy = MIN_Y + 383; yy >= MIN_Y; yy--) {
                    if (!sections[(yy - MIN_Y) >> 4].getBlockState(x, (yy - MIN_Y) & 15, z).isAir()) { top = yy; break; }
                }
                int value = (array[cell >> 1] >> (4 * (cell & 1))) & 15;
                int want = y > top ? 15 : 0;
                if (value != want) fail("sky light at " + x + "," + y + "," + z + " is " + value + ", expected " + want);
                if (value == 15) lit++; else dark++;
            }
        }
        System.out.println("sky light: " + arrayIndex + " sections checked (" + lit + " bright cells, " + dark + " dark)");
        System.out.println("OK");
    }

    static BlockState flat(int y) {
        var b = net.minecraft.world.level.block.Blocks.class;
        return switch (y - MIN_Y) {
            case 0 -> net.minecraft.world.level.block.Blocks.BEDROCK.defaultBlockState();
            case 1, 2 -> net.minecraft.world.level.block.Blocks.DIRT.defaultBlockState();
            case 3 -> net.minecraft.world.level.block.Blocks.GRASS_BLOCK.defaultBlockState();
            default -> net.minecraft.world.level.block.Blocks.AIR.defaultBlockState();
        };
    }

    static void fail(String why) {
        System.out.println("FAIL: " + why);
        System.exit(1);
    }
}
