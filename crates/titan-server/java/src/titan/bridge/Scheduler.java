package titan.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.PriorityQueue;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.SynchronousQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;
import org.bukkit.plugin.Plugin;
import org.bukkit.scheduler.BukkitRunnable;
import org.bukkit.scheduler.BukkitScheduler;
import org.bukkit.scheduler.BukkitTask;
import org.bukkit.scheduler.BukkitWorker;

/** The game's scheduler: tasks run on the server's tick, or on other threads for the ones that ask. */
public final class Scheduler {
    private static final AtomicInteger IDS = new AtomicInteger();
    private static final long NEVER = Long.MAX_VALUE;
    /** Every task there is, and those waiting for their tick, soonest first (its own lock guards that one). */
    private final Map<Integer, Task> tasks = new ConcurrentHashMap<>();
    /** The tasks between being taken off the queue and finishing their run. */
    private final Map<Integer, Task> running = new ConcurrentHashMap<>();
    private final PriorityQueue<Task> waiting = new PriorityQueue<>((a, b) -> a.due != b.due ? Long.compare(a.due, b.due) : Integer.compare(a.id, b.id));
    private final ArrayList<Task> due = new ArrayList<>();
    /** The tick the soonest is due on: until then there is nothing to do. */
    private volatile long soonest = NEVER;
    // (Threads not needed for a few seconds are let go of: each has a stack of its own.)
    private final ExecutorService others = new ThreadPoolExecutor(0, Integer.MAX_VALUE, 5, TimeUnit.SECONDS, new SynchronousQueue<>(), r -> {
        Thread t = new Thread(r, "Titan Java plugin task");
        t.setDaemon(true);
        return t;
    });
    private volatile long now;
    final BukkitScheduler api = Stub.of(BukkitScheduler.class, this);

    final class Task {
        final int id = IDS.incrementAndGet();
        final Plugin owner;
        final Consumer<BukkitTask> work;
        final boolean async;
        final long period;
        long due;
        volatile boolean cancelled;
        volatile io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState state = io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.IDLE;
        volatile Thread thread;
        // What the plugin is given for it, of whichever kind it asks for.
        private BukkitTask api;
        private BukkitWorker worker;
        private io.papermc.paper.threadedregions.scheduler.ScheduledTask modern;
        Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> modernWork;

        Task(Plugin owner, Consumer<BukkitTask> work, boolean async, long delay, long period) {
            this.owner = owner;
            this.work = work;
            this.async = async;
            this.period = period;
            this.due = now + Math.max(0, delay);
        }

        synchronized BukkitTask api() {
            return api != null ? api : (api = Stub.of(BukkitTask.class, this));
        }

        synchronized BukkitWorker worker() {
            return worker != null ? worker : (worker = Stub.of(BukkitWorker.class, this));
        }

        synchronized io.papermc.paper.threadedregions.scheduler.ScheduledTask modern() {
            return modern != null ? modern : (modern = Stub.of(io.papermc.paper.threadedregions.scheduler.ScheduledTask.class, this));
        }

        public int getTaskId() {
            return id;
        }

        public Plugin getOwner() {
            return owner;
        }

        public boolean isSync() {
            return !async;
        }

        public boolean isCancelled() {
            return cancelled;
        }

        /** Both Bukkit's void cancel() and Paper's CancelledState cancel() go through here. */
        public synchronized io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState cancel() {
            if (cancelled) {
                return io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.CANCELLED_ALREADY;
            }
            boolean wasRunning = state == io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.RUNNING;
            cancelled = true;
            state = wasRunning ? io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.CANCELLED_RUNNING : io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.CANCELLED;
            if (tasks.remove(id) != null) {
                synchronized (waiting) {
                    waiting.remove(this);
                }
            }
            if (wasRunning) {
                return period > 0 ? io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.NEXT_RUNS_CANCELLED : io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.ALREADY_EXECUTED;
            }
            return io.papermc.paper.threadedregions.scheduler.ScheduledTask.CancelledState.CANCELLED_BY_CALLER;
        }

        public Plugin getOwningPlugin() {
            return owner;
        }

        public boolean isRepeatingTask() {
            return period > 0;
        }

        public io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState getExecutionState() {
            return state;
        }

        public boolean isCurrentlyRunning() {
            return state == io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.RUNNING;
        }

        public Thread getThread() {
            return thread;
        }

        void run() {
            synchronized (this) {
                if (cancelled) {
                    return;
                }
                state = io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.RUNNING;
            }
            try {
                if (modernWork != null) {
                    modernWork.accept(modern());
                    return;
                }
                work.accept(api());
            } catch (Throwable t) {
                Host.failed(owner, "a task", t);
            } finally {
                synchronized (this) {
                    if (!cancelled) {
                        state = period > 0 ? io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.IDLE : io.papermc.paper.threadedregions.scheduler.ScheduledTask.ExecutionState.FINISHED;
                    }
                }
            }
        }
    }

    private BukkitTask add(Plugin plugin, Consumer<BukkitTask> work, boolean async, long delay, long period) {
        Task task = new Task(plugin, work, async, delay, period);
        put(task);
        return task.api();
    }

    private void put(Task task) {
        tasks.put(task.id, task);
        await(task);
    }

    private void await(Task task) {
        synchronized (waiting) {
            waiting.add(task);
            soonest = Math.min(soonest, task.due);
        }
        // (Called off by another thread meanwhile: it is not to wait for ever.)
        if (task.cancelled) {
            synchronized (waiting) {
                waiting.remove(task);
            }
        }
    }

    /** One tick of the server. */
    void tick() {
        long tick = ++now;
        if (tick < soonest) {
            return;
        }
        synchronized (waiting) {
            for (Task t = waiting.peek(); t != null && t.due <= tick; t = waiting.peek()) {
                due.add(waiting.poll());
            }
            Task next = waiting.peek();
            soonest = next == null ? NEVER : next.due;
        }
        for (Task t : due) {
            if (t.cancelled) {
                continue;
            }
            if (t.period > 0) {
                t.due = tick + t.period;
                await(t);
            } else {
                tasks.remove(t.id);
            }
            if (t.async) {
                others.execute(() -> execute(t));
            } else {
                execute(t);
            }
        }
        due.clear();
    }

    /** Marks a task as running while its work is on the tick or on a worker thread. */
    private void execute(Task t) {
        t.thread = Thread.currentThread();
        running.put(t.id, t);
        try {
            t.run();
        } finally {
            running.remove(t.id);
            t.thread = null;
        }
    }

    /**
     * Paper's newer schedulers (made for servers that tick regions of the world apart). Titan
     * ticks the world as one, so they are all this scheduler: the tick for the ones tied to a
     * place or an entity, other threads for the one that asks for them.
     */
    public final class Modern {
        final io.papermc.paper.threadedregions.scheduler.AsyncScheduler async = Stub.of(io.papermc.paper.threadedregions.scheduler.AsyncScheduler.class, new Async());
        final io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler global = Stub.of(io.papermc.paper.threadedregions.scheduler.GlobalRegionScheduler.class, this);
        final io.papermc.paper.threadedregions.scheduler.RegionScheduler region = Stub.of(io.papermc.paper.threadedregions.scheduler.RegionScheduler.class, this);
        final io.papermc.paper.threadedregions.scheduler.EntityScheduler entity = Stub.of(io.papermc.paper.threadedregions.scheduler.EntityScheduler.class, this);

        io.papermc.paper.threadedregions.scheduler.ScheduledTask add(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> work, boolean other, long delay, long period) {
            Task task = new Task(p, t -> { }, other, delay, period);
            task.modernWork = work;
            put(task);
            return task.modern();
        }

        public void execute(Plugin p, Runnable r) { add(p, t -> r.run(), false, 0, 0); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask run(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c) { return add(p, c, false, 0, 0); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay) { return add(p, c, false, delay, 0); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay, long period) { return add(p, c, false, delay, Math.max(1, period)); }
        // The same, for a place in the world.
        public void execute(Plugin p, org.bukkit.World w, int cx, int cz, Runnable r) { execute(p, r); }
        public void execute(Plugin p, org.bukkit.Location at, Runnable r) { execute(p, r); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask run(Plugin p, org.bukkit.World w, int cx, int cz, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c) { return run(p, c); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask run(Plugin p, org.bukkit.Location at, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c) { return run(p, c); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(Plugin p, org.bukkit.World w, int cx, int cz, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay) { return runDelayed(p, c, delay); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(Plugin p, org.bukkit.Location at, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay) { return runDelayed(p, c, delay); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(Plugin p, org.bukkit.World w, int cx, int cz, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay, long period) { return runAtFixedRate(p, c, delay, period); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(Plugin p, org.bukkit.Location at, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay, long period) { return runAtFixedRate(p, c, delay, period); }
        // And for an entity, which may be gone by then (`retired` is what to do if it is; Titan's players are not).
        public boolean execute(Plugin p, Runnable r, Runnable retired, long delay) { add(p, t -> r.run(), false, delay, 0); return true; }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask run(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, Runnable retired) { return run(p, c); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, Runnable retired, long delay) { return runDelayed(p, c, delay); }
        public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, Runnable retired, long delay, long period) { return runAtFixedRate(p, c, delay, period); }
        public void cancelTasks(Plugin p) { Scheduler.this.cancelTasks(p); }

        /** The one that runs on other threads, and counts in real time, not ticks. */
        public final class Async {
            private long ticks(long time, java.util.concurrent.TimeUnit unit) { return Math.max(0, unit.toMillis(time) / 50); }
            public io.papermc.paper.threadedregions.scheduler.ScheduledTask runNow(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c) { return add(p, c, true, 0, 0); }
            public io.papermc.paper.threadedregions.scheduler.ScheduledTask runDelayed(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay, java.util.concurrent.TimeUnit unit) { return add(p, c, true, ticks(delay, unit), 0); }
            public io.papermc.paper.threadedregions.scheduler.ScheduledTask runAtFixedRate(Plugin p, Consumer<io.papermc.paper.threadedregions.scheduler.ScheduledTask> c, long delay, long period, java.util.concurrent.TimeUnit unit) { return add(p, c, true, ticks(delay, unit), Math.max(1, ticks(period, unit))); }
            public void cancelTasks(Plugin p) { Scheduler.this.cancelTasks(p); }
        }
    }

    final Modern modern = new Modern();

    void stop() {
        tasks.clear();
        running.clear();
        synchronized (waiting) {
            waiting.clear();
            soonest = NEVER;
        }
        others.shutdownNow();
    }

    public BukkitTask runTask(Plugin p, Runnable r) { return add(p, t -> r.run(), false, 0, 0); }
    public void runTask(Plugin p, Consumer<? super BukkitTask> c) { add(p, c::accept, false, 0, 0); }
    public BukkitTask runTaskLater(Plugin p, Runnable r, long delay) { return add(p, t -> r.run(), false, delay, 0); }
    public void runTaskLater(Plugin p, Consumer<? super BukkitTask> c, long delay) { add(p, c::accept, false, delay, 0); }
    public BukkitTask runTaskTimer(Plugin p, Runnable r, long delay, long period) { return add(p, t -> r.run(), false, delay, Math.max(1, period)); }
    public void runTaskTimer(Plugin p, Consumer<? super BukkitTask> c, long delay, long period) { add(p, c::accept, false, delay, Math.max(1, period)); }
    public BukkitTask runTaskAsynchronously(Plugin p, Runnable r) { return add(p, t -> r.run(), true, 0, 0); }
    public void runTaskAsynchronously(Plugin p, Consumer<? super BukkitTask> c) { add(p, c::accept, true, 0, 0); }
    public BukkitTask runTaskLaterAsynchronously(Plugin p, Runnable r, long delay) { return add(p, t -> r.run(), true, delay, 0); }
    public void runTaskLaterAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long delay) { add(p, c::accept, true, delay, 0); }
    public BukkitTask runTaskTimerAsynchronously(Plugin p, Runnable r, long delay, long period) { return add(p, t -> r.run(), true, delay, Math.max(1, period)); }
    public void runTaskTimerAsynchronously(Plugin p, Consumer<? super BukkitTask> c, long delay, long period) { add(p, c::accept, true, delay, Math.max(1, period)); }

    public BukkitTask runTask(Plugin p, BukkitRunnable r) { return runTask(p, (Runnable) r); }
    public BukkitTask runTaskLater(Plugin p, BukkitRunnable r, long delay) { return runTaskLater(p, (Runnable) r, delay); }
    public BukkitTask runTaskTimer(Plugin p, BukkitRunnable r, long delay, long period) { return runTaskTimer(p, (Runnable) r, delay, period); }
    public BukkitTask runTaskAsynchronously(Plugin p, BukkitRunnable r) { return runTaskAsynchronously(p, (Runnable) r); }
    public BukkitTask runTaskLaterAsynchronously(Plugin p, BukkitRunnable r, long delay) { return runTaskLaterAsynchronously(p, (Runnable) r, delay); }
    public BukkitTask runTaskTimerAsynchronously(Plugin p, BukkitRunnable r, long delay, long period) { return runTaskTimerAsynchronously(p, (Runnable) r, delay, period); }

    public int scheduleSyncDelayedTask(Plugin p, Runnable r, long delay) { return runTaskLater(p, r, delay).getTaskId(); }
    public int scheduleSyncDelayedTask(Plugin p, Runnable r) { return runTask(p, r).getTaskId(); }
    public int scheduleSyncRepeatingTask(Plugin p, Runnable r, long delay, long period) { return runTaskTimer(p, r, delay, period).getTaskId(); }
    public int scheduleAsyncDelayedTask(Plugin p, Runnable r, long delay) { return runTaskLaterAsynchronously(p, r, delay).getTaskId(); }
    public int scheduleAsyncDelayedTask(Plugin p, Runnable r) { return runTaskAsynchronously(p, r).getTaskId(); }
    public int scheduleAsyncRepeatingTask(Plugin p, Runnable r, long delay, long period) { return runTaskTimerAsynchronously(p, r, delay, period).getTaskId(); }

    public void cancelTask(int id) {
        Task t = tasks.get(id);
        if (t == null) {
            t = running.get(id);
        }
        if (t != null) {
            t.cancel();
        }
    }

    public void cancelTasks(Plugin plugin) {
        for (Task t : tasks.values()) {
            if (t.owner == plugin) {
                t.cancel();
            }
        }
        for (Task t : running.values()) {
            if (t.owner == plugin) {
                t.cancel();
            }
        }
    }

    public <T> java.util.concurrent.Future<T> callSyncMethod(Plugin p, java.util.concurrent.Callable<T> what) {
        java.util.concurrent.FutureTask<T> task = new java.util.concurrent.FutureTask<>(what);
        runTask(p, (Runnable) task);
        return task;
    }

    public java.util.concurrent.Executor getMainThreadExecutor(Plugin p) { return r -> runTask(p, r); }
    public List<BukkitWorker> getActiveWorkers() {
        List<BukkitWorker> out = new ArrayList<>();
        for (Task t : running.values()) {
            if (t.async) {
                out.add(t.worker());
            }
        }
        return out;
    }
    public int scheduleSyncDelayedTask(Plugin p, BukkitRunnable r, long delay) { return runTaskLater(p, r, delay).getTaskId(); }
    public int scheduleSyncDelayedTask(Plugin p, BukkitRunnable r) { return runTask(p, r).getTaskId(); }
    public int scheduleSyncRepeatingTask(Plugin p, BukkitRunnable r, long delay, long period) { return runTaskTimer(p, r, delay, period).getTaskId(); }

    public boolean isQueued(int id) {
        return tasks.containsKey(id);
    }

    public boolean isCurrentlyRunning(int id) {
        return running.containsKey(id);
    }

    public List<BukkitTask> getPendingTasks() {
        List<BukkitTask> out = new ArrayList<>();
        for (Task t : tasks.values()) {
            if (!t.cancelled) {
                out.add(t.api());
            }
        }
        return out;
    }
}
