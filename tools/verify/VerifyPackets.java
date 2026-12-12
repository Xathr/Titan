import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.game.*;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;

/** Decodes packets captured from a running Titan with the vanilla codecs. */
public class VerifyPackets {
    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();

        // The registries a real client would have after configuration.
        RegistryAccess.Frozen builtin = RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY);
        // The vanilla registry data, as produced by the data generator (args[1]).
        var location = new net.minecraft.server.packs.PackLocationInfo("vanilla",
            net.minecraft.network.chat.Component.literal("vanilla"),
            net.minecraft.server.packs.repository.PackSource.BUILT_IN, java.util.Optional.empty());
        var pack = new net.minecraft.server.packs.PathPackResources(location, Path.of(args[1]));
        var resources = new MultiPackResourceManager(PackType.SERVER_DATA,
            List.<net.minecraft.server.packs.PackResources>of(pack));
        var pending = net.minecraft.tags.TagLoader.loadTagsForExistingRegistries(resources, builtin);
        List<HolderLookup.RegistryLookup<?>> context =
            net.minecraft.tags.TagLoader.buildUpdatedLookups(builtin, pending);
        RegistryAccess.Frozen loaded = RegistryDataLoader
            .load(resources, context, RegistryDataLoader.SYNCHRONIZED_REGISTRIES, Runnable::run).get();
        RegistryAccess access = new RegistryAccess.ImmutableRegistryAccess(
            Stream.concat(builtin.registries(), loaded.registries()));

        Path dir = Path.of(args[0]);
        check(dir, 50, "login", ClientboundLoginPacket.STREAM_CODEC, access);
        check(dir, 71, "player_info_update", ClientboundPlayerInfoUpdatePacket.STREAM_CODEC, access);
        check(dir, 124, "system_chat", ClientboundSystemChatPacket.STREAM_CODEC, access);
        check(dir, 115, "set_time", ClientboundSetTimePacket.STREAM_CODEC, access);
        check(dir, 16, "commands", ClientboundCommandsPacket.STREAM_CODEC, access);
        check(dir, 1, "spawn_player", ClientboundAddEntityPacket.STREAM_CODEC, access);
        check(dir, 54, "move_entity_pos", ClientboundMoveEntityPacket.Pos.STREAM_CODEC, access);
        check(dir, 55, "move_entity_pos_rot", ClientboundMoveEntityPacket.PosRot.STREAM_CODEC, access);
        check(dir, 57, "move_entity_rot", ClientboundMoveEntityPacket.Rot.STREAM_CODEC, access);
        check(dir, 85, "rotate_head", ClientboundRotateHeadPacket.STREAM_CODEC, access);
        check(dir, 35, "entity_position_sync", ClientboundEntityPositionSyncPacket.STREAM_CODEC, access);
        check(dir, 78, "remove_entities", ClientboundRemoveEntitiesPacket.STREAM_CODEC, access);
        check(dir, 70, "player_info_remove", ClientboundPlayerInfoRemovePacket.STREAM_CODEC, access);
        System.out.println("OK");
    }

    /** toString, plus the fields of packet classes that do not print themselves. */
    static String describe(Object packet) {
        String text = String.valueOf(packet);
        if (!text.contains("@")) return text;
        StringBuilder sb = new StringBuilder(packet.getClass().getSimpleName()).append("{");
        for (Class<?> c = packet.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            for (var f : c.getDeclaredFields()) {
                if (java.lang.reflect.Modifier.isStatic(f.getModifiers())) continue;
                try {
                    f.setAccessible(true);
                    sb.append(f.getName()).append('=').append(f.get(packet)).append(' ');
                } catch (Exception ignored) { }
            }
        }
        return sb.append("}").toString();
    }

    static <T> void check(Path dir, int id, String name, StreamCodec<? super RegistryFriendlyByteBuf, T> codec,
                          RegistryAccess access) throws Exception {
        ByteBuf raw = Unpooled.wrappedBuffer(Files.readAllBytes(dir.resolve(id + ".bin")));
        T packet;
        try {
            packet = codec.decode(new RegistryFriendlyByteBuf(raw, access));
        } catch (Exception e) {
            System.out.println("FAIL " + name + ": " + e);
            System.exit(1);
            return;
        }
        if (raw.readableBytes() != 0) {
            System.out.println("FAIL " + name + ": " + raw.readableBytes() + " unread bytes");
            System.exit(1);
        }
        String text = describe(packet);
        System.out.println("ok " + name + ": " + (text.length() > 230 ? text.substring(0, 230) + "..." : text));
    }
}
