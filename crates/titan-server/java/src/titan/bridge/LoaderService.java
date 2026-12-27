package titan.bridge;

import java.io.File;
import java.util.Map;
import java.util.Set;
import java.util.regex.Pattern;
import org.bukkit.event.Event;
import org.bukkit.event.Listener;
import org.bukkit.plugin.Plugin;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.RegisteredListener;

/** The loader every plugin is told it came from; the loading itself is done by {@link Plugins}. */
public final class LoaderService implements org.bukkit.plugin.PluginLoader {
    @Override public Plugin loadPlugin(File file) { throw new UnsupportedOperationException("Titan loads plugins from its plugins folder when it starts"); }
    @Override public PluginDescriptionFile getPluginDescription(File file) { throw new UnsupportedOperationException(); }
    @Override public Pattern[] getPluginFileFilters() { return new Pattern[] {Pattern.compile("\\.jar$")}; }
    @Override public Map<Class<? extends Event>, Set<RegisteredListener>> createRegisteredListeners(Listener listener, Plugin plugin) { return Map.of(); }
    @Override public void enablePlugin(Plugin plugin) { Host.plugins.enablePlugin(plugin); }
    @Override public void disablePlugin(Plugin plugin) { Host.plugins.disablePlugin(plugin); }
}
