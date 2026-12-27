package titan.bridge;

import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PluginClassLoaderGroup;
import java.io.File;
import java.net.URL;
import java.net.URLClassLoader;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.logging.Logger;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;

/** Loads one plugin's jar: its own classes first, then the API, then the other plugins' classes. */
final class PluginLoader extends URLClassLoader implements ConfiguredPluginClassLoader {
    static final List<PluginLoader> ALL = new CopyOnWriteArrayList<>();
    final PluginDescriptionFile description;
    final File file;
    final File dataFolder;
    JavaPlugin plugin;

    static {
        ClassLoader.registerAsParallelCapable();
    }

    PluginLoader(File file, PluginDescriptionFile description, File dataFolder) throws Exception {
        super(new URL[] {file.toURI().toURL()}, PluginLoader.class.getClassLoader());
        this.file = file;
        this.description = description;
        this.dataFolder = dataFolder;
        ALL.add(this);
    }

    @Override
    public PluginMeta getConfiguration() {
        return description;
    }

    @Override
    protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
        return loadClass(name, resolve, true, true);
    }

    @Override
    public Class<?> loadClass(String name, boolean resolve, boolean checkGlobal, boolean checkLibraries) throws ClassNotFoundException {
        try {
            return super.loadClass(name, resolve);
        } catch (ClassNotFoundException mine) {
            if (checkGlobal) {
                // A plugin may use the classes of one it depends on.
                for (PluginLoader other : ALL) {
                    if (other != this) {
                        try {
                            return other.loadClass(name, resolve, false, false);
                        } catch (ClassNotFoundException e) {
                            // the next
                        }
                    }
                }
            }
            throw mine;
        }
    }

    /** A class Titan makes for this plugin to find by name (see {@link WorldEditShim}). */
    @Override
    protected Class<?> findClass(String name) throws ClassNotFoundException {
        if (name.equals(WorldEditShim.NAME) || name.equals(WorldEditShim.ACCESS)) {
            try {
                boolean adapter = name.equals(WorldEditShim.NAME);
                Class<?> wanted = Class.forName(adapter ? "com.sk89q.worldedit.bukkit.adapter.BukkitImplAdapter" : "com.sk89q.worldedit.internal.wna.WorldNativeAccess", false, this);
                Subclass.expect(name, adapter ? new WorldEditShim(this) : new WorldEditShim.Access(this));
                byte[] bytes = Subclass.shape(name, wanted);
                Class<?> made = defineClass(name, bytes, 0, bytes.length);
                Subclass.mine(made);
                return made;
            } catch (ClassNotFoundException | LinkageError e) {
                throw new ClassNotFoundException(name, e);
            }
        }
        if (name.startsWith(Subclass.CRAFT + ".entity.")) {
            Class<?> made = Subclass.craft(name);
            if (made != null) {
                return made;
            }
        }
        Class<?> mark = Subclass.mark(name);
        if (mark != null) {
            return mark;
        }
        return super.findClass(name);
    }

    @Override
    public void init(JavaPlugin made) {
        this.plugin = made;
        made.init(Host.server, description, dataFolder, file, this, description, Logger.getLogger(description.getName()));
    }

    @Override
    public JavaPlugin getPlugin() {
        return plugin;
    }

    @Override
    public PluginClassLoaderGroup getGroup() {
        return null;
    }
}
