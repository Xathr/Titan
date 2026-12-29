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
    /** From a paper-plugin.yml: the class that says which libraries the plugin needs, and the one run before it is made. */
    String librariesBy;
    /** The plugins this one needs, and those it would use if they are here: from either kind of description. */
    final java.util.List<String> needs = new java.util.ArrayList<>();
    final java.util.List<String> wishes = new java.util.ArrayList<>();
    String bootstrapBy;

    /** What a plugin is made in: who it is, where it keeps its files, and how it asks to be told of things. */
    public final class Context {
        public io.papermc.paper.plugin.configuration.PluginMeta getConfiguration() { return description; }
        public io.papermc.paper.plugin.configuration.PluginMeta getPluginMeta() { return description; }
        public java.nio.file.Path getDataDirectory() { return dataFolder.toPath(); }
        public java.nio.file.Path getPluginSource() { return file.toPath(); }
        public net.kyori.adventure.text.logger.slf4j.ComponentLogger getLogger() { return net.kyori.adventure.text.logger.slf4j.ComponentLogger.logger(description.getName()); }
        public io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager<?> getLifecycleManager() { return Lifecycle.manager(() -> plugin); }
        public io.papermc.paper.plugin.loader.PluginClasspathBuilder addLibrary(io.papermc.paper.plugin.loader.library.ClassPathLibrary library) {
            try {
                library.register(this::add);
            } catch (Throwable t) {
                throw new IllegalStateException(description.getName() + "'s libraries could not be fetched: " + t, t);
            }
            return builder;
        }

        public io.papermc.paper.plugin.loader.PluginClasspathBuilder addToPluginClasspath(java.nio.file.Path jar) { add(jar); return builder; }
        public io.papermc.paper.plugin.bootstrap.PluginProviderContext getContext() { return Stub.of(io.papermc.paper.plugin.bootstrap.PluginProviderContext.class, this); }

        private void add(java.nio.file.Path jar) {
            try {
                addURL(jar.toUri().toURL());
            } catch (java.net.MalformedURLException e) {
                throw new IllegalStateException(e);
            }
        }

        final io.papermc.paper.plugin.loader.PluginClasspathBuilder builder = Stub.of(io.papermc.paper.plugin.loader.PluginClasspathBuilder.class, this);
    }

    /**
     * Fetches the libraries the plugin asks the server for (into the libraries folder, as on
     * Paper): those its plugin.yml lists, and those its own loader names.
     */
    void libraries() throws Exception {
        Context context = new Context();
        java.util.List<String> listed = description.getLibraries();
        if (!listed.isEmpty()) {
            Host.backend.log(0, "Fetching " + listed.size() + " libraries for " + description.getName());
            io.papermc.paper.plugin.loader.library.impl.MavenLibraryResolver resolver = new io.papermc.paper.plugin.loader.library.impl.MavenLibraryResolver();
            resolver.addRepository(new org.eclipse.aether.repository.RemoteRepository.Builder("central", "default", io.papermc.paper.plugin.loader.library.impl.MavenLibraryResolver.MAVEN_CENTRAL_DEFAULT_MIRROR).build());
            for (String one : listed) {
                resolver.addDependency(new org.eclipse.aether.graph.Dependency(new org.eclipse.aether.artifact.DefaultArtifact(one), null));
            }
            context.addLibrary(resolver);
        }
        if (librariesBy != null) {
            Host.backend.log(0, "Fetching the libraries " + description.getName() + " asks for");
            Object by = Class.forName(librariesBy, true, this).getDeclaredConstructor().newInstance();
            ((io.papermc.paper.plugin.loader.PluginLoader) by).classloader(context.builder);
        }
    }

    /** Makes the plugin: by its own bootstrapper if it has one, else from its main class. */
    JavaPlugin make() throws Exception {
        if (bootstrapBy != null) {
            Context context = new Context();
            io.papermc.paper.plugin.bootstrap.PluginBootstrap by = (io.papermc.paper.plugin.bootstrap.PluginBootstrap) Class.forName(bootstrapBy, true, this).getDeclaredConstructor().newInstance();
            by.bootstrap(Stub.of(io.papermc.paper.plugin.bootstrap.BootstrapContext.class, context));
            return by.createPlugin(Stub.of(io.papermc.paper.plugin.bootstrap.PluginProviderContext.class, context));
        }
        return (JavaPlugin) Class.forName(description.getMain(), true, this).getDeclaredConstructor().newInstance();
    }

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
        // Most of what is asked for is the plugin's own. The server's libraries are only looked through (all
        // sixty of them, each opened and its list of files kept from then on) where one could have it.
        boolean elsewhere = shared(name);
        try {
            if (elsewhere) {
                return super.loadClass(name, resolve);
            }
            return own(name, resolve);
        } catch (ClassNotFoundException mine) {
            if (checkGlobal) {
                // A plugin may use the classes of one it depends on.
                for (PluginLoader other : ALL) {
                    if (other != this) {
                        try {
                            return other.own(name, resolve);
                        } catch (ClassNotFoundException e) {
                            // the next
                        }
                    }
                }
            }
            throw mine;
        }
    }

    private Class<?> own(String name, boolean resolve) throws ClassNotFoundException {
        synchronized (getClassLoadingLock(name)) {
            Class<?> found = findLoadedClass(name);
            if (found == null) {
                found = findClass(name);
            }
            if (resolve) {
                resolveClass(found);
            }
            return found;
        }
    }

    /** The packages the server's libraries have classes in, as Titan noted them; null if it did not. */
    private static final java.util.Set<String> PACKAGES = packages();

    private static java.util.Set<String> packages() {
        String file = System.getProperty("titan.packages");
        if (file == null) {
            return null;
        }
        try {
            return new java.util.HashSet<>(java.nio.file.Files.readAllLines(java.nio.file.Path.of(file)));
        } catch (java.io.IOException | RuntimeException e) {
            return null;
        }
    }

    /** Whether a class could be Java's or one of the server's libraries'. */
    private static boolean shared(String name) {
        if (PACKAGES == null) {
            return true;
        }
        int end = name.lastIndexOf('.');
        String inside = end < 0 ? "" : name.substring(0, end);
        if (PACKAGES.contains(inside) || inside.startsWith("java.") || name.equals("titan.bridge.Old")) {
            return true;
        }
        for (String java : new String[] {"javax.", "jdk.", "sun.", "com.sun.", "org.w3c.", "org.xml.", "org.ietf.", "netscape."}) {
            if (name.startsWith(java)) {
                // (Plugins look for things of these names that Java itself does not have, too.)
                return ModuleLayer.boot().modules().stream().anyMatch(m -> m.getPackages().contains(inside));
            }
        }
        return false;
    }

    /** A plugin's own files come before the server's of the same name. */
    @Override
    public URL getResource(String name) {
        URL own = findResource(name);
        return own != null ? own : super.getResource(name);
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
        if (aged == null) {
            aged = Old.before(description.getAPIVersion());
        }
        if (aged) {
            Class<?> made = renewed(name);
            if (made != null) {
                return made;
            }
        }
        return super.findClass(name);
    }

    private final java.util.Map<URL, java.security.CodeSource> sources = new java.util.concurrent.ConcurrentHashMap<>();

    /** Whether the plugin says it is made for an API older than this. */
    private Boolean aged;

    /** A class of a plugin made for an older API, with what has been renamed since brought up to date; null if it is not here. */
    private Class<?> renewed(String name) {
        URL at = findResource(name.replace('.', '/') + ".class");
        if (at == null) {
            return null;
        }
        try {
            java.net.URLConnection there = at.openConnection();
            byte[] bytes;
            try (java.io.InputStream in = there.getInputStream()) {
                bytes = in.readAllBytes();
            }
            // (One that has none of it is made of what was just read, rather than have it read again.)
            if (Old.holds(bytes)) {
                bytes = Old.renewed(bytes, this);
            }
            java.security.CodeSource from = sources.computeIfAbsent(there instanceof java.net.JarURLConnection j ? j.getJarFileURL() : at, u -> new java.security.CodeSource(u, (java.security.cert.Certificate[]) null));
            int end = name.lastIndexOf('.');
            if (end > 0 && getDefinedPackage(name.substring(0, end)) == null) {
                java.util.jar.Manifest says = there instanceof java.net.JarURLConnection j ? j.getManifest() : null;
                try {
                    if (says == null) definePackage(name.substring(0, end), null, null, null, null, null, null, null); else definePackage(name.substring(0, end), says, from.getLocation());
                } catch (IllegalArgumentException e) {
                    // another thread was first
                }
            }
            return defineClass(name, bytes, 0, bytes.length, from);
        } catch (java.io.IOException | RuntimeException e) {
            return null; // (then it is taken as it is)
        }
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
