package titan.bridge;

import java.util.ArrayList;
import java.util.EnumSet;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.WeakHashMap;
import net.kyori.adventure.text.Component;
import org.bukkit.boss.BarColor;
import org.bukkit.boss.BarFlag;
import org.bukkit.boss.BarStyle;
import org.bukkit.entity.Player;

/**
 * Bars across the top of the screen, as plugins make them: the older kind, which keeps its
 * own list of who sees it, and the newer, which a plugin shows to and hides from each player.
 */
public final class Bars {
    private Bars() { }

    /** Every bar of the older kind there is, for as long as a plugin holds on to it. */
    private static final Set<Bar> OLDER = java.util.Collections.newSetFromMap(new WeakHashMap<>());

    /** The older kind. */
    public static final class Bar {
        final UUID id = UUID.randomUUID();
        final org.bukkit.NamespacedKey key;
        String title;
        double progress = 1.0;
        BarColor colour;
        BarStyle style;
        final Set<BarFlag> flags = EnumSet.noneOf(BarFlag.class);
        boolean visible = true;
        final Set<TitanPlayer> seen = new LinkedHashSet<>();
        final org.bukkit.boss.KeyedBossBar api = Stub.of(org.bukkit.boss.KeyedBossBar.class, this);

        Bar(org.bukkit.NamespacedKey key, String title, BarColor colour, BarStyle style, BarFlag... flags) {
            this.key = key;
            this.title = title == null ? "" : title;
            this.colour = colour == null ? BarColor.PURPLE : colour;
            this.style = style == null ? BarStyle.SOLID : style;
            this.flags.addAll(List.of(flags));
            synchronized (Bars.class) {
                OLDER.add(this);
            }
        }

        private int bits() { return Bars.bits(flags); }
        private void tell(TitanPlayer to, int action) { Host.backend.bossBar(to.name, id.toString(), action, title, (float) progress, colour.ordinal(), style.ordinal(), bits()); }
        private void all(int action) { if (visible) seen.forEach(p -> tell(p, action)); }
        public org.bukkit.NamespacedKey getKey() { return key; }
        public String getTitle() { return title; }
        public void setTitle(String to) { title = to == null ? "" : to; all(3); }
        public BarColor getColor() { return colour; }
        public void setColor(BarColor to) { colour = to == null ? BarColor.PURPLE : to; all(4); }
        public BarStyle getStyle() { return style; }
        public void setStyle(BarStyle to) { style = to == null ? BarStyle.SOLID : to; all(4); }
        public void addFlag(BarFlag flag) { if (flag != null && flags.add(flag)) all(5); }
        public void removeFlag(BarFlag flag) { if (flag != null && flags.remove(flag)) all(5); }
        public boolean hasFlag(BarFlag flag) { return flags.contains(flag); }

        /** The flags on this bar, as a copy plugins may change without touching the bar. */
        public Set<BarFlag> getFlags() {
            Set<BarFlag> out = EnumSet.noneOf(BarFlag.class);
            out.addAll(flags);
            return out;
        }

        public void addFlags(BarFlag... toAdd) {
            if (toAdd == null) return;
            boolean changed = false;
            for (BarFlag flag : toAdd) {
                if (flag != null && flags.add(flag)) changed = true;
            }
            if (changed) all(5);
        }

        public void removeFlags(BarFlag... toRemove) {
            if (toRemove == null) return;
            boolean changed = false;
            for (BarFlag flag : toRemove) {
                if (flag != null && flags.remove(flag)) changed = true;
            }
            if (changed) all(5);
        }

        public void setFlags(Set<BarFlag> to) {
            Set<BarFlag> next = EnumSet.noneOf(BarFlag.class);
            if (to != null) {
                for (BarFlag flag : to) {
                    if (flag != null) next.add(flag);
                }
            }
            if (!flags.equals(next)) {
                flags.clear();
                flags.addAll(next);
                all(5);
            }
        }

        public void setFlags(BarFlag... to) {
            Set<BarFlag> next = EnumSet.noneOf(BarFlag.class);
            if (to != null) {
                for (BarFlag flag : to) {
                    if (flag != null) next.add(flag);
                }
            }
            setFlags(next);
        }

        public double getProgress() { return progress; }
        public void setProgress(double to) { progress = Math.max(0, Math.min(1, to)); all(2); }
        public boolean isVisible() { return visible; }
        public void show() { setVisible(true); }
        public void hide() { setVisible(false); }

        public void setVisible(boolean on) {
            if (on != visible) {
                visible = on;
                seen.forEach(p -> tell(p, on ? 0 : 1));
            }
        }

        public void addPlayer(Player who) {
            TitanPlayer mine = Host.players.get(who.getUniqueId());
            if (mine != null && seen.add(mine) && visible) {
                tell(mine, 0);
            }
        }

        public void removePlayer(Player who) {
            TitanPlayer mine = Host.players.get(who.getUniqueId());
            if (mine != null && seen.remove(mine) && visible) {
                tell(mine, 1);
            }
        }

        public void removeAll() { new ArrayList<>(seen).forEach(p -> removePlayer(p.api)); }
        public List<Player> getPlayers() { List<Player> out = new ArrayList<>(); seen.forEach(p -> out.add(p.api)); return out; }

        /** The id sent with every bar command for this bar. */
        public String getId() { return id.toString(); }

        /** Send the whole current state again to everyone who sees this bar. */
        public void update() { all(0); }

        /** Whether this player is among those the bar has been shown to. */
        public boolean isShownTo(Player who) {
            TitanPlayer mine = who == null ? null : Host.players.get(who.getUniqueId());
            return mine != null && seen.contains(mine);
        }
    }

    /** The newer kind is the plugin's own object: each gets a number here, and its changes are passed on to whoever is shown it. */
    private static final Map<net.kyori.adventure.bossbar.BossBar, Shown> SHOWN = new WeakHashMap<>();

    private static final class Shown implements net.kyori.adventure.bossbar.BossBar.Listener {
        final UUID id = UUID.randomUUID();
        final Set<TitanPlayer> seen = new LinkedHashSet<>();

        private static int bits(net.kyori.adventure.bossbar.BossBar bar) {
            return (bar.hasFlag(net.kyori.adventure.bossbar.BossBar.Flag.DARKEN_SCREEN) ? 1 : 0) | (bar.hasFlag(net.kyori.adventure.bossbar.BossBar.Flag.PLAY_BOSS_MUSIC) ? 2 : 0) | (bar.hasFlag(net.kyori.adventure.bossbar.BossBar.Flag.CREATE_WORLD_FOG) ? 4 : 0);
        }

        void tell(TitanPlayer to, net.kyori.adventure.bossbar.BossBar bar, int action) {
            Host.backend.bossBar(to.name, id.toString(), action, TitanPlayer.plain(bar.name()), bar.progress(), bar.color().ordinal(), bar.overlay().ordinal(), bits(bar));
        }

        @Override public void bossBarNameChanged(net.kyori.adventure.bossbar.BossBar bar, Component was, Component now) { seen.forEach(p -> tell(p, bar, 3)); }
        @Override public void bossBarProgressChanged(net.kyori.adventure.bossbar.BossBar bar, float was, float now) { seen.forEach(p -> tell(p, bar, 2)); }
        @Override public void bossBarColorChanged(net.kyori.adventure.bossbar.BossBar bar, net.kyori.adventure.bossbar.BossBar.Color was, net.kyori.adventure.bossbar.BossBar.Color now) { seen.forEach(p -> tell(p, bar, 4)); }
        @Override public void bossBarOverlayChanged(net.kyori.adventure.bossbar.BossBar bar, net.kyori.adventure.bossbar.BossBar.Overlay was, net.kyori.adventure.bossbar.BossBar.Overlay now) { seen.forEach(p -> tell(p, bar, 4)); }
        @Override public void bossBarFlagsChanged(net.kyori.adventure.bossbar.BossBar bar, Set<net.kyori.adventure.bossbar.BossBar.Flag> added, Set<net.kyori.adventure.bossbar.BossBar.Flag> removed) { seen.forEach(p -> tell(p, bar, 5)); }
    }

    static synchronized void show(TitanPlayer to, net.kyori.adventure.bossbar.BossBar bar) {
        Shown shown = SHOWN.computeIfAbsent(bar, b -> {
            Shown made = new Shown();
            b.addListener(made);
            return made;
        });
        if (shown.seen.add(to)) {
            shown.tell(to, bar, 0);
        }
    }

    static synchronized void hide(TitanPlayer from, net.kyori.adventure.bossbar.BossBar bar) {
        Shown shown = SHOWN.get(bar);
        if (shown != null && shown.seen.remove(from)) {
            shown.tell(from, bar, 1);
        }
    }

    /** Somebody left: nothing is kept of what they were shown. */
    static synchronized void forget(TitanPlayer gone) {
        SHOWN.values().forEach(s -> s.seen.remove(gone));
        OLDER.forEach(b -> b.seen.remove(gone));
    }

    /** Colour from the ordinal carried by a bar command. */
    public static BarColor color(int ordinal) {
        BarColor[] values = BarColor.values();
        return values[Math.max(0, Math.min(values.length - 1, ordinal))];
    }

    /** Style from the notch count carried by a bar command. */
    public static BarStyle style(int ordinal) {
        BarStyle[] values = BarStyle.values();
        return values[Math.max(0, Math.min(values.length - 1, ordinal))];
    }

    /** Flags from the bit mask carried by a bar command: 1 darken sky, 2 music, 4 fog. */
    public static Set<BarFlag> flags(int bits) {
        Set<BarFlag> out = EnumSet.noneOf(BarFlag.class);
        if ((bits & 1) != 0) out.add(BarFlag.DARKEN_SKY);
        if ((bits & 2) != 0) out.add(BarFlag.PLAY_BOSS_MUSIC);
        if ((bits & 4) != 0) out.add(BarFlag.CREATE_FOG);
        return out;
    }

    /** Flags packed into the bit mask carried by a bar command. */
    public static int bits(Set<BarFlag> flags) {
        if (flags == null) return 0;
        return (flags.contains(BarFlag.DARKEN_SKY) ? 1 : 0) | (flags.contains(BarFlag.PLAY_BOSS_MUSIC) ? 2 : 0) | (flags.contains(BarFlag.CREATE_FOG) ? 4 : 0);
    }
}
