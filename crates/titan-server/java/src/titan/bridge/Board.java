package titan.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.OfflinePlayer;
import org.bukkit.scoreboard.Criteria;
import org.bukkit.scoreboard.DisplaySlot;
import org.bukkit.scoreboard.Objective;
import org.bukkit.scoreboard.RenderType;
import org.bukkit.scoreboard.Score;
import org.bukkit.scoreboard.Scoreboard;
import org.bukkit.scoreboard.Team;

/**
 * A scoreboard a plugin keeps: objectives with scores, teams, and which objective shows where.
 * A plugin shows one to the players it chooses (a sidebar of their own each, often); every
 * change is told to those looking at it. The one everybody starts on is {@link #MAIN}.
 */
public final class Board {
    static final Board MAIN = new Board();
    private static final List<NamedTextColor> COLOURS = List.of(NamedTextColor.BLACK, NamedTextColor.DARK_BLUE, NamedTextColor.DARK_GREEN, NamedTextColor.DARK_AQUA, NamedTextColor.DARK_RED, NamedTextColor.DARK_PURPLE, NamedTextColor.GOLD, NamedTextColor.GRAY, NamedTextColor.DARK_GRAY, NamedTextColor.BLUE, NamedTextColor.GREEN, NamedTextColor.AQUA, NamedTextColor.RED, NamedTextColor.LIGHT_PURPLE, NamedTextColor.YELLOW, NamedTextColor.WHITE);

    final Map<String, Obj> objectives = new LinkedHashMap<>();
    final Map<String, Tm> teams = new LinkedHashMap<>();
    final Map<DisplaySlot, Obj> shown = new LinkedHashMap<>();
    final Set<TitanPlayer> viewers = new LinkedHashSet<>();
    final Scoreboard api = Stub.of(Scoreboard.class, this);

    private static Component words(String text) {
        return text == null ? Component.empty() : LegacyComponentSerializer.legacySection().deserialize(text);
    }

    private static int place(DisplaySlot slot) {
        return switch (slot) {
            case PLAYER_LIST -> 0;
            case SIDEBAR -> 1;
            case BELOW_NAME -> 2;
            default -> Math.min(18, 3 + Math.max(0, slot.ordinal() - 3));
        };
    }

    /** Shows the whole board to one more player. */
    void show(TitanPlayer to) {
        if (!viewers.add(to)) {
            return;
        }
        for (Obj one : objectives.values()) {
            one.tell(to, 0);
            one.scores.keySet().forEach(entry -> one.tellScore(to, entry));
        }
        shown.forEach((slot, one) -> Host.backend.display(to.name, place(slot), one.name));
        for (Tm one : teams.values()) {
            Host.backend.team(to.name, one.name, 0, one.settings(), String.join("\n", one.entries));
        }
    }

    /** Takes the whole board off a player's screen (they are to see another). */
    void hide(TitanPlayer from) {
        if (!viewers.remove(from)) {
            return;
        }
        for (Obj one : objectives.values()) {
            Host.backend.objective(from.name, one.name, 1, "", false, -1, "");
        }
        for (Tm one : teams.values()) {
            Host.backend.team(from.name, one.name, 1, "", "");
        }
    }

    public Objective registerNewObjective(String name, Criteria criteria, Component title, RenderType look) {
        if (objectives.containsKey(name)) {
            throw new IllegalArgumentException("An objective of name '" + name + "' already exists");
        }
        Obj made = new Obj(name, title == null ? Component.text(name) : title, look == RenderType.HEARTS);
        objectives.put(name, made);
        viewers.forEach(v -> made.tell(v, 0));
        return made.api;
    }

    public Objective registerNewObjective(String name, Criteria criteria, Component title) { return registerNewObjective(name, criteria, title, RenderType.INTEGER); }
    public Objective registerNewObjective(String name, Criteria criteria, String title) { return registerNewObjective(name, criteria, words(title), RenderType.INTEGER); }
    public Objective registerNewObjective(String name, Criteria criteria, String title, RenderType look) { return registerNewObjective(name, criteria, words(title), look); }
    public Objective registerNewObjective(String name, String criteria) { return registerNewObjective(name, (Criteria) null, Component.text(name), RenderType.INTEGER); }
    public Objective registerNewObjective(String name, String criteria, String title) { return registerNewObjective(name, (Criteria) null, words(title), RenderType.INTEGER); }
    public Objective registerNewObjective(String name, String criteria, Component title) { return registerNewObjective(name, (Criteria) null, title, RenderType.INTEGER); }
    public Objective registerNewObjective(String name, String criteria, String title, RenderType look) { return registerNewObjective(name, (Criteria) null, words(title), look); }
    public Objective registerNewObjective(String name, String criteria, Component title, RenderType look) { return registerNewObjective(name, (Criteria) null, title, look); }
    public Objective getObjective(String name) { Obj one = objectives.get(name); return one == null ? null : one.api; }
    public Objective getObjective(DisplaySlot slot) { Obj one = shown.get(slot); return one == null ? null : one.api; }
    public Set<Objective> getObjectives() { Set<Objective> out = new LinkedHashSet<>(); objectives.values().forEach(o -> out.add(o.api)); return out; }
    public Set<Objective> getObjectivesByCriteria(String criteria) { return getObjectives(); }
    public Set<Objective> getObjectivesByCriteria(Criteria criteria) { return getObjectives(); }
    public Set<String> getEntries() { Set<String> out = new LinkedHashSet<>(); objectives.values().forEach(o -> out.addAll(o.scores.keySet())); return out; }
    public Set<OfflinePlayer> getPlayers() { Set<OfflinePlayer> out = new LinkedHashSet<>(); teams.values().forEach(t -> out.addAll(t.getPlayers())); return out; }
    public Set<Score> getScores(String entry) { Set<Score> out = new LinkedHashSet<>(); objectives.values().forEach(o -> out.add(o.getScore(entry))); return out; }
    public Set<Score> getScores(OfflinePlayer of) { return getScores(of.getName()); }
    public Set<Score> getScoresFor(org.bukkit.entity.Entity of) { return getScores(of instanceof org.bukkit.entity.Player p ? p.getName() : of.getUniqueId().toString()); }
    public void resetScores(String entry) { objectives.values().forEach(o -> o.reset(entry)); }
    public void resetScores(OfflinePlayer of) { resetScores(of.getName()); }
    public void resetScoresFor(org.bukkit.entity.Entity of) { resetScores(of instanceof org.bukkit.entity.Player p ? p.getName() : of.getUniqueId().toString()); }

    public void clearSlot(DisplaySlot slot) {
        if (shown.remove(slot) != null) {
            viewers.forEach(v -> Host.backend.display(v.name, place(slot), ""));
        }
    }

    public Team registerNewTeam(String name) {
        if (teams.containsKey(name)) {
            throw new IllegalArgumentException("Team name '" + name + "' is already in use");
        }
        Tm made = new Tm(name);
        teams.put(name, made);
        viewers.forEach(v -> Host.backend.team(v.name, name, 0, made.settings(), ""));
        return made.api;
    }

    public Team getTeam(String name) { Tm one = teams.get(name); return one == null ? null : one.api; }
    public Set<Team> getTeams() { Set<Team> out = new LinkedHashSet<>(); teams.values().forEach(t -> out.add(t.api)); return out; }
    public Team getEntryTeam(String entry) { for (Tm one : teams.values()) if (one.entries.contains(entry)) return one.api; return null; }
    public Team getPlayerTeam(OfflinePlayer of) { return getEntryTeam(of.getName()); }
    public Team getEntityTeam(org.bukkit.entity.Entity of) { return getEntryTeam(of instanceof org.bukkit.entity.Player p ? p.getName() : of.getUniqueId().toString()); }

    /** A list of numbers under a title: each a name's score. */
    public final class Obj {
        final String name;
        Component title;
        boolean hearts;
        final Map<String, Integer> scores = new LinkedHashMap<>();
        final Objective api = Stub.of(Objective.class, this);

        Obj(String name, Component title, boolean hearts) {
            this.name = name;
            this.title = title;
            this.hearts = hearts;
        }

        private boolean gone() { return objectives.get(name) != this; }
        /** How its numbers show, and each line's own words and number format where it has them. */
        io.papermc.paper.scoreboard.numbers.NumberFormat format;
        final Map<String, Component> names = new java.util.HashMap<>();
        final Map<String, io.papermc.paper.scoreboard.numbers.NumberFormat> formats = new java.util.HashMap<>();

        private static int kind(io.papermc.paper.scoreboard.numbers.NumberFormat format) { return format == null ? -1 : format instanceof io.papermc.paper.scoreboard.numbers.FixedFormat ? 2 : format == io.papermc.paper.scoreboard.numbers.NumberFormat.blank() ? 0 : -1; }
        private static String fixed(io.papermc.paper.scoreboard.numbers.NumberFormat format) { return format instanceof io.papermc.paper.scoreboard.numbers.FixedFormat f ? TitanPlayer.plain(f.component()) : ""; }
        void tell(TitanPlayer to, int method) { Host.backend.objective(to.name, name, method, TitanPlayer.plain(title), hearts, kind(format), fixed(format)); }

        void tellScore(TitanPlayer to, String entry) {
            Component own = names.get(entry);
            io.papermc.paper.scoreboard.numbers.NumberFormat how = formats.get(entry);
            Host.backend.score(to.name, entry, name, scores.getOrDefault(entry, 0), own == null ? "" : "\u0001" + TitanPlayer.plain(own), kind(how), fixed(how));
        }

        private void retitle() { if (!gone()) viewers.forEach(v -> tell(v, 2)); }
        public io.papermc.paper.scoreboard.numbers.NumberFormat numberFormat() { return format; }
        public void numberFormat(io.papermc.paper.scoreboard.numbers.NumberFormat to) { format = to; retitle(); }
        public String getName() { return name; }
        public Component displayName() { return title; }
        public void displayName(Component to) { title = to == null ? Component.text(name) : to; retitle(); }
        public String getDisplayName() { return TitanPlayer.plain(title); }
        public void setDisplayName(String to) { displayName(words(to)); }
        public String getCriteria() { return "dummy"; }
        public Criteria getTrackedCriteria() { return Criteria.DUMMY; }
        public boolean isModifiable() { return true; }
        public Scoreboard getScoreboard() { return api(); }
        public RenderType getRenderType() { return hearts ? RenderType.HEARTS : RenderType.INTEGER; }
        public void setRenderType(RenderType look) { hearts = look == RenderType.HEARTS; retitle(); }
        public boolean willAutoUpdateDisplay() { return true; }
        public void setAutoUpdateDisplay(boolean on) { }

        public DisplaySlot getDisplaySlot() {
            for (Map.Entry<DisplaySlot, Obj> e : shown.entrySet()) {
                if (e.getValue() == this) {
                    return e.getKey();
                }
            }
            return null;
        }

        public void setDisplaySlot(DisplaySlot slot) {
            DisplaySlot was = getDisplaySlot();
            if (was != null && was != slot) {
                clearSlot(was);
            }
            if (slot != null) {
                shown.put(slot, this);
                viewers.forEach(v -> Host.backend.display(v.name, place(slot), name));
            }
        }

        public void unregister() {
            if (objectives.remove(name, this)) {
                shown.values().removeIf(o -> o == this);
                viewers.forEach(v -> Host.backend.objective(v.name, name, 1, "", false, -1, ""));
            }
        }

        void set(String entry, int value) {
            Integer was = scores.put(entry, value);
            if (!gone() && (was == null || was != value)) {
                viewers.forEach(v -> tellScore(v, entry));
            }
        }

        void reset(String entry) {
            if (scores.remove(entry) != null && !gone()) {
                viewers.forEach(v -> Host.backend.resetScore(v.name, entry, name));
            }
        }

        public Score getScore(String entry) { return Stub.of(Score.class, new Scr(this, entry)); }
        public Score getScore(OfflinePlayer of) { return getScore(of.getName()); }
        public Score getScoreFor(org.bukkit.entity.Entity of) { return getScore(of instanceof org.bukkit.entity.Player p ? p.getName() : of.getUniqueId().toString()); }
    }

    private Scoreboard api() { return api; }

    /** One name's score in one objective. */
    public final class Scr {
        final Obj in;
        final String entry;
        boolean triggerable;

        Scr(Obj in, String entry) {
            this.in = in;
            this.entry = entry;
        }

        public String getEntry() { return entry; }
        public OfflinePlayer getPlayer() { return Host.server.getOfflinePlayer(entry); }
        public Objective getObjective() { return in.api; }
        public Scoreboard getScoreboard() { return api(); }
        public int getScore() { return in.scores.getOrDefault(entry, 0); }
        public void setScore(int to) { in.set(entry, to); }
        public boolean isScoreSet() { return in.scores.containsKey(entry); }
        public void resetScore() { in.reset(entry); }
        public boolean isTriggerable() { return triggerable; }
        public void setTriggerable(boolean on) { triggerable = on; }
        public Component customName() { return in.names.get(entry); }
        public void customName(Component to) { if (to == null) in.names.remove(entry); else in.names.put(entry, to); resend(); }
        public io.papermc.paper.scoreboard.numbers.NumberFormat numberFormat() { return in.formats.get(entry); }
        public void numberFormat(io.papermc.paper.scoreboard.numbers.NumberFormat to) { if (to == null) in.formats.remove(entry); else in.formats.put(entry, to); resend(); }
        private void resend() { if (in.scores.containsKey(entry) && objectives.get(in.name) == in) viewers.forEach(v -> in.tellScore(v, entry)); }
    }

    /** A team: names that share a colour, and words before and after each. */
    public final class Tm {
        final String name;
        Component title;
        Component prefix = Component.empty();
        Component suffix = Component.empty();
        int colour = -1;
        int nametag;
        int collision;
        int options = 1;
        final Set<String> entries = new LinkedHashSet<>();
        final Team api = Stub.of(Team.class, this);

        Tm(String name) {
            this.name = name;
            this.title = Component.text(name);
        }

        String settings() {
            return TitanPlayer.plain(title).replace('\n', ' ') + "\n" + TitanPlayer.plain(prefix).replace('\n', ' ') + "\n" + TitanPlayer.plain(suffix).replace('\n', ' ') + "\n" + colour + "\n" + nametag + "\n" + collision + "\n" + options;
        }

        private boolean gone() { return teams.get(name) != this; }
        private void changed() { if (!gone()) viewers.forEach(v -> Host.backend.team(v.name, name, 2, settings(), "")); }
        public String getName() { return name; }
        public Scoreboard getScoreboard() { return api(); }
        public Component displayName() { return title; }
        public void displayName(Component to) { title = to == null ? Component.text(name) : to; changed(); }
        public String getDisplayName() { return TitanPlayer.plain(title); }
        public void setDisplayName(String to) { displayName(words(to)); }
        public Component prefix() { return prefix; }
        public void prefix(Component to) { prefix = to == null ? Component.empty() : to; changed(); }
        public String getPrefix() { return TitanPlayer.plain(prefix); }
        public void setPrefix(String to) { prefix(words(to)); }
        public Component suffix() { return suffix; }
        public void suffix(Component to) { suffix = to == null ? Component.empty() : to; changed(); }
        public String getSuffix() { return TitanPlayer.plain(suffix); }
        public void setSuffix(String to) { suffix(words(to)); }
        public boolean hasColor() { return colour >= 0; }
        public net.kyori.adventure.text.format.TextColor color() { return colour < 0 ? null : COLOURS.get(colour); }
        public void color(NamedTextColor to) { colour = to == null ? -1 : COLOURS.indexOf(to); changed(); }
        public org.bukkit.ChatColor getColor() { return colour < 0 ? org.bukkit.ChatColor.RESET : org.bukkit.ChatColor.values()[colour]; }
        public void setColor(org.bukkit.ChatColor to) { colour = to == null || !to.isColor() ? -1 : to.ordinal(); changed(); }
        public boolean allowFriendlyFire() { return (options & 1) != 0; }
        public void setAllowFriendlyFire(boolean on) { options = on ? options | 1 : options & ~1; changed(); }
        public boolean canSeeFriendlyInvisibles() { return (options & 2) != 0; }
        public void setCanSeeFriendlyInvisibles(boolean on) { options = on ? options | 2 : options & ~2; changed(); }

        public org.bukkit.scoreboard.NameTagVisibility getNameTagVisibility() {
            return switch (status(nametag)) {
                case NEVER -> org.bukkit.scoreboard.NameTagVisibility.NEVER;
                case FOR_OWN_TEAM -> org.bukkit.scoreboard.NameTagVisibility.HIDE_FOR_OTHER_TEAMS;
                case FOR_OTHER_TEAMS -> org.bukkit.scoreboard.NameTagVisibility.HIDE_FOR_OWN_TEAM;
                default -> org.bukkit.scoreboard.NameTagVisibility.ALWAYS;
            };
        }

        public void setNameTagVisibility(org.bukkit.scoreboard.NameTagVisibility how) {
            Team.OptionStatus shownTo = switch (how) {
                case NEVER -> Team.OptionStatus.NEVER;
                case HIDE_FOR_OTHER_TEAMS -> Team.OptionStatus.FOR_OWN_TEAM;
                case HIDE_FOR_OWN_TEAM -> Team.OptionStatus.FOR_OTHER_TEAMS;
                default -> Team.OptionStatus.ALWAYS;
            };
            nametag = number(shownTo);
            changed();
        }

        // (Bukkit says who a thing is for; the game says who it is hidden from.)
        private static int number(Team.OptionStatus how) {
            return switch (how) {
                case ALWAYS -> 0;
                case NEVER -> 1;
                case FOR_OWN_TEAM -> 2;
                case FOR_OTHER_TEAMS -> 3;
            };
        }

        private static Team.OptionStatus status(int number) {
            return switch (number) {
                case 1 -> Team.OptionStatus.NEVER;
                case 2 -> Team.OptionStatus.FOR_OWN_TEAM;
                case 3 -> Team.OptionStatus.FOR_OTHER_TEAMS;
                default -> Team.OptionStatus.ALWAYS;
            };
        }

        public Team.OptionStatus getOption(Team.Option what) { return what == Team.Option.COLLISION_RULE ? status(collision) : what == Team.Option.NAME_TAG_VISIBILITY ? status(nametag) : Team.OptionStatus.ALWAYS; }

        public void setOption(Team.Option what, Team.OptionStatus how) {
            if (what == Team.Option.COLLISION_RULE) {
                collision = number(how);
            } else if (what == Team.Option.NAME_TAG_VISIBILITY) {
                nametag = number(how);
            }
            changed();
        }

        public void addEntry(String entry) {
            // (A name is on one team at a time.)
            for (Tm other : teams.values()) {
                if (other != this) {
                    other.entries.remove(entry);
                }
            }
            if (entries.add(entry) && !gone()) {
                viewers.forEach(v -> Host.backend.team(v.name, name, 3, "", entry));
            }
        }

        public void addEntries(java.util.Collection<String> all) { all.forEach(this::addEntry); }
        public void addEntries(String... all) { for (String one : all) addEntry(one); }
        public void addEntities(java.util.Collection<org.bukkit.entity.Entity> all) { all.forEach(this::addEntity); }

        public boolean removeEntry(String entry) {
            if (!entries.remove(entry)) {
                return false;
            }
            if (!gone()) {
                viewers.forEach(v -> Host.backend.team(v.name, name, 4, "", entry));
            }
            return true;
        }

        public boolean removeEntries(java.util.Collection<String> all) { boolean any = false; for (String one : new ArrayList<>(all)) any |= removeEntry(one); return any; }
        public boolean removeEntries(String... all) { return removeEntries(List.of(all)); }
        public boolean removeEntities(java.util.Collection<org.bukkit.entity.Entity> all) { boolean any = false; for (org.bukkit.entity.Entity one : new ArrayList<>(all)) any |= removeEntity(one); return any; }
        public boolean hasEntry(String entry) { return entries.contains(entry); }
        public Set<String> getEntries() { return new LinkedHashSet<>(entries); }
        public int getSize() { return entries.size(); }
        public void addPlayer(OfflinePlayer one) { addEntry(one.getName()); }
        public boolean removePlayer(OfflinePlayer one) { return removeEntry(one.getName()); }
        public boolean hasPlayer(OfflinePlayer one) { return entries.contains(one.getName()); }
        public Set<OfflinePlayer> getPlayers() { Set<OfflinePlayer> out = new LinkedHashSet<>(); entries.forEach(e -> out.add(Host.server.getOfflinePlayer(e))); return out; }
        public void addEntity(org.bukkit.entity.Entity one) { addEntry(one instanceof org.bukkit.entity.Player p ? p.getName() : one.getUniqueId().toString()); }
        public boolean removeEntity(org.bukkit.entity.Entity one) { return removeEntry(one instanceof org.bukkit.entity.Player p ? p.getName() : one.getUniqueId().toString()); }
        public boolean hasEntity(org.bukkit.entity.Entity one) { return entries.contains(one instanceof org.bukkit.entity.Player p ? p.getName() : one.getUniqueId().toString()); }

        public void unregister() {
            if (teams.remove(name, this)) {
                viewers.forEach(v -> Host.backend.team(v.name, name, 1, "", ""));
            }
        }
    }

    /** Where plugins get scoreboards from. */
    public static final class Manager {
        public Scoreboard getMainScoreboard() { return MAIN.api; }
        public Scoreboard getNewScoreboard() { return new Board().api; }
    }
}
