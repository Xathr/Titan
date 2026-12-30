package titan.proxy;

import com.velocitypowered.api.scheduler.ScheduledTask;
import com.velocitypowered.api.scheduler.Scheduler;
import com.velocitypowered.api.scheduler.TaskStatus;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ScheduledFuture;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/** Work plugins ask to have done later or again and again: on a few threads of its own, as on Velocity. */
public final class Tasks {
    /** Work is done on as many threads as it needs at once (a task may wait on others), let go of when idle. */
    final java.util.concurrent.ExecutorService pool = Executors.newCachedThreadPool(work -> {
        Thread made = new Thread(work, "velocity plugins");
        made.setDaemon(true);
        return made;
    });
    /** One thread keeps the time, and hands each task over when it is due. */
    private final ScheduledExecutorService timer = Executors.newSingleThreadScheduledExecutor(work -> {
        Thread made = new Thread(work, "velocity plugins timer");
        made.setDaemon(true);
        return made;
    });
    private final List<Task> all = new CopyOnWriteArrayList<>();

    public final class Task {
        final Object plugin;
        final Consumer<ScheduledTask> work;
        long delay, repeat;
        volatile ScheduledFuture<?> running;
        volatile boolean cancelled;
        final ScheduledTask api = Stub.of(ScheduledTask.class, this);
        final Scheduler.TaskBuilder builder = Stub.of(Scheduler.TaskBuilder.class, this);

        Task(Object plugin, Consumer<ScheduledTask> work) {
            this.plugin = plugin;
            this.work = work;
        }

        public Scheduler.TaskBuilder delay(long time, TimeUnit unit) { delay = unit.toMillis(time); return builder; }
        public Scheduler.TaskBuilder delay(Duration time) { delay = time.toMillis(); return builder; }
        public Scheduler.TaskBuilder delayTicks(long ticks) { delay = ticks * 50L; return builder; }
        public Scheduler.TaskBuilder repeat(long time, TimeUnit unit) { repeat = unit.toMillis(time); return builder; }
        public Scheduler.TaskBuilder repeat(Duration time) { repeat = time.toMillis(); return builder; }
        public Scheduler.TaskBuilder repeatTicks(long ticks) { repeat = ticks * 50L; return builder; }
        public Scheduler.TaskBuilder clearDelay() { delay = 0; return builder; }
        public Scheduler.TaskBuilder clearRepeat() { repeat = 0; return builder; }

        public ScheduledTask schedule() {
            Runnable run = () -> {
                try {
                    work.accept(api);
                } catch (Throwable t) {
                    Host.failed(plugin, "a task", t);
                }
            };
            all.add(this);
            running = repeat > 0 ? timer.scheduleAtFixedRate(() -> pool.execute(run), delay, repeat, TimeUnit.MILLISECONDS) : timer.schedule(() -> pool.execute(() -> { run.run(); all.remove(this); }), delay, TimeUnit.MILLISECONDS);
            return api;
        }

        public Object plugin() { return plugin; }
        public TaskStatus status() { return cancelled ? TaskStatus.CANCELLED : running != null && running.isDone() ? TaskStatus.FINISHED : TaskStatus.SCHEDULED; }

        public void cancel() {
            cancelled = true;
            all.remove(this);
            if (running != null) {
                running.cancel(false);
            }
        }
    }

    public Scheduler.TaskBuilder buildTask(Object plugin, Runnable work) { return new Task(plugin, t -> work.run()).builder; }
    public Scheduler.TaskBuilder buildTask(Object plugin, Consumer<ScheduledTask> work) { return new Task(plugin, work).builder; }

    public Collection<ScheduledTask> tasksByPlugin(Object plugin) {
        List<ScheduledTask> out = new ArrayList<>();
        for (Task one : all) {
            if (one.plugin == plugin) {
                out.add(one.api);
            }
        }
        return out;
    }

    public void cancelTask(ScheduledTask task) {
        if (Stub.behind(task) instanceof Task mine) {
            mine.cancel();
        }
    }

    public void cancelTasks(Object plugin) {
        for (Task one : all) {
            if (one.plugin == plugin) {
                one.cancel();
            }
        }
    }

    void stop() {
        timer.shutdownNow();
        pool.shutdownNow();
    }
}
