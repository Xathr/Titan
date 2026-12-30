package titan.bridge;

import io.papermc.paper.ServerBuildInfo;
import java.time.Instant;
import java.util.Optional;
import java.util.OptionalInt;
import net.kyori.adventure.key.Key;

/** What kind of server this is, for plugins that ask. */
public final class BuildInfo implements ServerBuildInfo {
    private static final Key TITAN = Key.key("thetitanproject", "titan");

    @Override public Key brandId() { return TITAN; }
    // Plugins made for Paper are what Titan means to run, so it answers to that name too.
    @Override public boolean isBrandCompatible(Key brand) { return brand.equals(TITAN) || brand.equals(BRAND_PAPER_ID); }
    @Override public String brandName() { return "Titan"; }
    @Override public String minecraftVersionId() { return Host.backend.setting("minecraft"); }
    @Override public String minecraftVersionName() { return Host.backend.setting("minecraft"); }
    @Override public OptionalInt buildNumber() { return OptionalInt.empty(); }
    @Override public Instant buildTime() { return Instant.EPOCH; }
    @Override public Optional<String> gitBranch() { return Optional.empty(); }
    @Override public Optional<String> gitCommit() { return Optional.empty(); }
    @Override public String asString(StringRepresentation how) {
        return how == StringRepresentation.VERSION_SIMPLE ? minecraftVersionName() : "Titan " + Host.backend.setting("version") + " (Minecraft " + minecraftVersionName() + ")";
    }
    @Override public String toString() { return asString(StringRepresentation.VERSION_FULL); }
}
