package titan.bridge;

import com.destroystokyo.paper.profile.PlayerProfile;
import com.destroystokyo.paper.profile.ProfileProperty;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Collection;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import org.bukkit.profile.PlayerTextures;

/** Who a player is: their id, their name, and the skin that goes with them. */
public final class Profile {
    UUID id;
    String name;
    private final Map<String, ProfileProperty> held = new LinkedHashMap<>();
    final PlayerProfile api = Stub.of(PlayerProfile.class, this);

    Profile(UUID id, String name) { this.id = id; this.name = name; }

    /** A player's, with the skin they came with if they are on. */
    static PlayerProfile of(UUID id, String name) {
        Profile out = new Profile(id, name);
        out.completeFromCache();
        return out.api;
    }

    /** A player's by name, remembering who had that name before if they are not on now. */
    static PlayerProfile byName(String name) { return of(Known.id(name), name); }

    static Profile read(Object part) {
        if (part instanceof String name) {
            return new Profile(null, name);
        }
        Map<String, Object> m = Nbt.map(part);
        UUID id = m.get("id") instanceof int[] n && n.length == 4 ? new UUID((long) n[0] << 32 | n[1] & 0xffffffffL, (long) n[2] << 32 | n[3] & 0xffffffffL) : null;
        Profile out = new Profile(id, m.get("name") == null ? null : String.valueOf(m.get("name")));
        if (m.get("properties") instanceof List<?> all) {
            for (Object one : all) {
                Map<String, Object> p = Nbt.map(one);
                Object signed = p.get("signature");
                out.setProperty(new ProfileProperty(String.valueOf(p.get("name")), String.valueOf(p.get("value")), signed == null ? null : String.valueOf(signed)));
            }
        }
        return out;
    }

    static int[] ints(UUID id) { long a = id.getMostSignificantBits(), b = id.getLeastSignificantBits(); return new int[] {(int) (a >> 32), (int) a, (int) (b >> 32), (int) b}; }

    Map<String, Object> write() {
        Map<String, Object> m = new LinkedHashMap<>();
        if (name != null && !name.isEmpty()) m.put("name", name);
        if (id != null) m.put("id", ints(id));
        List<Object> all = new ArrayList<>();
        for (ProfileProperty p : held.values()) {
            Map<String, Object> one = new LinkedHashMap<>();
            one.put("name", p.getName());
            one.put("value", p.getValue());
            if (p.getSignature() != null) one.put("signature", p.getSignature());
            all.add(one);
        }
        if (!all.isEmpty()) m.put("properties", all);
        return m;
    }

    public UUID getId() { return id; }
    public UUID getUniqueId() { return id; }
    public UUID setId(UUID to) { UUID was = id; id = to; return was; }
    public String getName() { return name; }
    public String setName(String to) { String was = name; name = to; return was; }
    public Set<ProfileProperty> getProperties() { return new LinkedHashSet<>(held.values()); }
    public boolean hasProperty(String key) { return held.containsKey(key); }
    public ProfileProperty getProperty(String key) { return held.get(key); }
    public void setProperty(ProfileProperty to) { held.put(to.getName(), to); }
    public void setProperties(Collection<ProfileProperty> to) { to.forEach(this::setProperty); }
    public boolean removeProperty(String key) { return held.remove(key) != null; }
    public boolean removeProperty(ProfileProperty to) { return held.values().remove(to); }
    public boolean removeProperties(Collection<ProfileProperty> to) {
        boolean any = false;
        for (ProfileProperty one : to) any |= removeProperty(one);
        return any;
    }
    public void clearProperties() { held.clear(); }
    public boolean hasTextures() { return held.containsKey("textures"); }
    public boolean isComplete() { return id != null && name != null && !name.isEmpty(); }

    public boolean completeFromCache() {
        TitanPlayer on = id != null ? Host.players.get(id) : null;
        for (TitanPlayer one : Host.players.values()) if (on == null && name != null && one.name.equalsIgnoreCase(name)) on = one;
        if (on != null) {
            id = on.uuid;
            name = on.name;
        } else if (id == null && name != null) {
            id = Known.id(name);
        }
        if (!hasTextures()) {
            String label = on != null ? on.name : name != null ? name : id != null ? Known.of(id).name : null;
            if (label != null) {
                String[] skin = Game.ask("skin", label, "").split("\n");
                if (!skin[0].isEmpty()) setProperty(new ProfileProperty("textures", skin[0], skin.length > 1 ? skin[1] : null));
            }
        }
        return isComplete();
    }
    public boolean completeFromCache(boolean online) { return completeFromCache(); }
    public boolean completeFromCache(boolean lookup, boolean online) { return completeFromCache(); }
    public boolean complete() { return completeFromCache(); }
    public boolean complete(boolean textures) { return completeFromCache(); }
    public boolean complete(boolean textures, boolean online) { return completeFromCache(); }
    public CompletableFuture<PlayerProfile> update() { completeFromCache(); return CompletableFuture.completedFuture(api); }
    public PlayerTextures getTextures() { return new Textures().api; }
    public void setTextures(PlayerTextures to) { if (to == null || to.isEmpty()) held.remove("textures"); else if (Stub.behind(to) instanceof Textures t) t.save(this); }
    public PlayerProfile clone() { Profile out = new Profile(id, name); out.held.putAll(held); return out.api; }
    public void applySkinToPlayerHeadContents(net.kyori.adventure.text.object.PlayerHeadObjectContents.Builder to) { to.skin(api); }
    public Map<String, Object> serialize() { Map<String, Object> out = new LinkedHashMap<>(); if (id != null) out.put("uniqueId", id.toString()); if (name != null) out.put("name", name); return out; }

    @Override public boolean equals(Object other) { return other instanceof Profile p && Objects.equals(p.id, id) && Objects.equals(p.name, name) && p.held.equals(held); }
    @Override public int hashCode() { return Objects.hash(id, name); }
    @Override public String toString() { return "PlayerProfile{" + id + ", " + name + "}"; }

    /** Where the skin and cape of a profile are to be had, read from and written to its property of that name. */
    public final class Textures {
        private JsonObject all = new JsonObject();
        private long at;
        private boolean signed;
        final PlayerTextures api = Stub.of(PlayerTextures.class, this);

        Textures() {
            ProfileProperty kept = held.get("textures");
            if (kept != null) {
                try {
                    JsonObject got = JsonParser.parseString(new String(Base64.getDecoder().decode(kept.getValue()), StandardCharsets.UTF_8)).getAsJsonObject();
                    all = got.has("textures") ? got.getAsJsonObject("textures") : all;
                    at = got.has("timestamp") ? got.get("timestamp").getAsLong() : 0;
                    signed = kept.getSignature() != null;
                } catch (RuntimeException e) {
                    // as good as none
                }
            }
        }

        private URL url(String which) {
            try {
                return all.has(which) ? URI.create(all.getAsJsonObject(which).get("url").getAsString()).toURL() : null;
            } catch (java.net.MalformedURLException | RuntimeException e) {
                return null;
            }
        }

        private void url(String which, URL to, boolean slim) {
            signed = false;
            all.remove(which);
            if (to != null) {
                JsonObject one = new JsonObject();
                one.addProperty("url", to.toString());
                if (slim) {
                    JsonObject more = new JsonObject();
                    more.addProperty("model", "slim");
                    one.add("metadata", more);
                }
                all.add(which, one);
            }
        }

        void save(Profile onto) {
            JsonObject out = new JsonObject();
            if (onto.id != null) out.addProperty("profileId", onto.id.toString().replace("-", ""));
            if (onto.name != null) out.addProperty("profileName", onto.name);
            out.add("textures", all);
            onto.held.put("textures", new ProfileProperty("textures", Base64.getEncoder().encodeToString(out.toString().getBytes(StandardCharsets.UTF_8))));
        }

        public boolean isEmpty() { return all.isEmpty(); }
        public void clear() { all = new JsonObject(); }
        public URL getSkin() { return url("SKIN"); }
        public void setSkin(URL to) { url("SKIN", to, false); }
        public void setSkin(URL to, PlayerTextures.SkinModel model) { url("SKIN", to, model == PlayerTextures.SkinModel.SLIM); }
        public PlayerTextures.SkinModel getSkinModel() { return all.has("SKIN") && all.getAsJsonObject("SKIN").has("metadata") ? PlayerTextures.SkinModel.SLIM : PlayerTextures.SkinModel.CLASSIC; }
        public URL getCape() { return url("CAPE"); }
        public void setCape(URL to) { url("CAPE", to, false); }
        public long getTimestamp() { return at; }
        public boolean isSigned() { return signed; }
    }
}
