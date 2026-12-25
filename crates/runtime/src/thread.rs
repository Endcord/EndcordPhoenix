//! Runs an `Engine` on its own thread so the client's threads only ever wait a bounded time.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use crate::engine::{CommandInfo, Engine, Error, Options, Outcome, PluginInfo, Wants};
use crate::host::Host;

const MAX_QUEUED_JOBS: usize = 256;
const DELETE_RESERVE: usize = 32;

type Job = Box<dyn FnOnce(&mut Engine) + Send>;

pub struct EngineThread {
    jobs: SyncSender<Job>,
    rejected: AtomicUsize,
    queued: Arc<AtomicUsize>,
    wants: Arc<Wants>,
    /// How long a hook call may take in all, every plugin included
    wait: Duration,
    start_wait: Duration,
}

impl EngineThread {
    pub fn spawn(host: Arc<dyn Host>, options: Options) -> Result<Self, Error> {
        let wait = options.budget * 8;
        // A start makes the runtime and evaluates the module, then calls start(), each with the start budget
        let start_wait = options.start_budget * 3;
        let (jobs, queue) = mpsc::sync_channel::<Job>(MAX_QUEUED_JOBS + DELETE_RESERVE);
        let queued = Arc::new(AtomicUsize::new(0));
        let pending = queued.clone();
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("endcord-runtime".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let mut engine = match Engine::new(host, options) {
                    Ok(engine) => engine,
                    Err(error) => {
                        _ = ready.send(Err(error));
                        return;
                    }
                };
                _ = ready.send(Ok(engine.wants()));
                // Jobs as they come, the plugins' timers when they are due, and a turn of their left-over promise jobs
                loop {
                    let wait =
                        if engine.jobs_pending() { Some(Duration::ZERO) } else { engine.next_timer().map(|due| due.saturating_duration_since(Instant::now())) };
                    let job = match wait {
                        Some(wait) => match queue.recv_timeout(wait) {
                            Ok(job) => Some(job),
                            Err(RecvTimeoutError::Timeout) => None,
                            Err(RecvTimeoutError::Disconnected) => break,
                        },
                        None => match queue.recv() {
                            Ok(job) => Some(job),
                            Err(_) => break,
                        },
                    };
                    if let Some(job) = job {
                        pending.fetch_sub(1, Ordering::Relaxed);
                        job(&mut engine);
                    }
                    if engine.next_timer().is_some_and(|due| due <= Instant::now()) {
                        engine.run_timers();
                    }
                    engine.run_jobs();
                }
            })
            .map_err(|error| Error::Engine(error.to_string()))?;
        let wants = started.recv().map_err(|_| Error::Engine("the engine thread stopped".into()))??;
        Ok(Self { jobs, wants, wait, start_wait, queued, rejected: AtomicUsize::new(0) })
    }

    /// What the running plugins listen to; ask this before handing the engine anything
    pub fn wants(&self) -> &Wants {
        &self.wants
    }

    fn submit(&self, job: Job) -> bool {
        self.submit_with_limit(job, MAX_QUEUED_JOBS)
    }

    fn submit_with_limit(&self, job: Job, limit: usize) -> bool {
        if self.queued.try_update(Ordering::Relaxed, Ordering::Relaxed, |count| (count < limit).then_some(count + 1)).is_ok() {
            if self.jobs.try_send(job).is_ok() {
                return true;
            }
            self.queued.fetch_sub(1, Ordering::Relaxed);
        }
        self.rejected.fetch_add(1, Ordering::Relaxed);
        false
    }

    /// The number of submissions rejected because the queue was full or disconnected.
    pub fn rejected_jobs(&self) -> usize {
        self.rejected.load(Ordering::Relaxed)
    }

    /// Never block a client thread waiting for capacity.
    pub fn post(&self, f: impl FnOnce(&mut Engine) + Send + 'static) {
        self.try_post(f);
    }

    /// Report whether the job was accepted without waiting for capacity.
    pub fn try_post(&self, f: impl FnOnce(&mut Engine) + Send + 'static) -> bool {
        self.submit(Box::new(f))
    }

    /// Skip work that expired in the queue. A handler already running retains its own execution budget.
    pub fn call<R: Send + 'static>(&self, timeout: Duration, f: impl FnOnce(&mut Engine) -> R + Send + 'static) -> Option<R> {
        let start = Instant::now();
        let (answer, answered) = mpsc::sync_channel(1);
        if !self.submit(Box::new(move |engine| {
            if start.elapsed() < timeout {
                let _ = answer.send(f(engine));
            }
        })) {
            return None;
        }
        answered.recv_timeout(timeout.saturating_sub(start.elapsed())).ok()
    }

    pub fn load(&self, id: String, source: String) -> Result<PluginInfo, Error> {
        self.call(self.start_wait, move |engine| engine.load(&id, &source)).unwrap_or_else(|| Err(Error::Engine("load timed out".into())))
    }

    pub fn start(&self, id: String) -> Result<(), Error> {
        self.call(self.start_wait, move |engine| engine.start(&id)).unwrap_or_else(|| Err(Error::Engine("start timed out".into())))
    }

    pub fn stop(&self, id: String) -> Result<(), Error> {
        self.call(self.start_wait, move |engine| engine.stop(&id)).unwrap_or_else(|| Err(Error::Engine("stop timed out".into())))
    }

    pub fn unload(&self, id: String) -> Result<(), Error> {
        self.call(self.start_wait, move |engine| engine.unload(&id)).unwrap_or_else(|| Err(Error::Engine("unload timed out".into())))
    }

    pub fn set_setting(&self, id: String, key: String, value_json: String) -> Result<(), Error> {
        self.call(self.start_wait, move |engine| engine.set_setting(&id, &key, &value_json)).unwrap_or_else(|| Err(Error::Engine("setting timed out".into())))
    }

    /// Every loaded plugin and whether it runs; empty if the engine is busy past the start budget
    pub fn plugins(&self) -> Vec<(PluginInfo, bool)> {
        self.call(self.start_wait, |engine| engine.plugins()).unwrap_or_default()
    }

    pub fn commands(&self) -> Vec<CommandInfo> {
        self.call(self.start_wait, |engine| engine.commands()).unwrap_or_default()
    }

    pub fn run_command(&self, name: String, args_json: String, where_json: String) -> Option<String> {
        self.call(self.wait, move |engine| engine.run_command(&name, &args_json, &where_json)).flatten()
    }

    /// Late counts as unchanged. READY, megabytes once a session, may take the start budget.
    pub fn gateway(&self, event: String, payload: String) -> Outcome {
        // Keep deletions in FIFO order behind their creates. Even after Phoenix has
        // stopped waiting, the logger still needs to persist the deleted message.
        if matches!(event.as_str(), "MESSAGE_DELETE" | "MESSAGE_DELETE_BULK") && self.wants().intercepted(&event) {
            let (answer, answered) = mpsc::sync_channel(1);
            let accepted = self.submit_with_limit(
                Box::new(move |engine| {
                    let _ = answer.send(engine.gateway(&event, &payload));
                }),
                MAX_QUEUED_JOBS + DELETE_RESERVE,
            );
            return if accepted { answered.recv_timeout(self.wait).unwrap_or(Outcome::Pass) } else { Outcome::Pass };
        }
        // Listeners can't change it, so it goes on at once and they see it right after
        if !self.wants().intercepted(&event) {
            self.post(move |engine| _ = engine.gateway(&event, &payload));
            return Outcome::Pass;
        }
        let wait = if event.starts_with("READY") { self.start_wait } else { self.wait };
        self.call(wait, move |engine| engine.gateway(&event, &payload)).unwrap_or(Outcome::Pass)
    }

    pub fn request(&self, request_json: String) -> Outcome {
        self.call(self.wait, move |engine| engine.request(&request_json)).unwrap_or(Outcome::Pass)
    }

    pub fn response(&self, response_json: String) -> Outcome {
        self.call(self.wait, move |engine| engine.response(&response_json)).unwrap_or(Outcome::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StandIn;

    #[test]
    fn expired_work_does_not_run_and_a_full_queue_never_blocks_the_caller() {
        let host = StandIn::new();
        let mut engine = EngineThread::spawn(host.clone(), Options::default()).unwrap();
        let source = r#"export default definePlugin({
            name: "History", description: "Test", authors: [],
            permissions: ["gateway"],
            start(ctx) {
                ctx.gateway.intercept("MESSAGE_DELETE", message => ctx.storage.set("deleted", message.id));
            }
        });"#;
        engine.load("history".into(), source.into()).unwrap();
        engine.start("history".into()).unwrap();
        engine.wait = Duration::from_millis(5);
        let (entered, started) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        engine.post(move |_| {
            entered.send(()).unwrap();
            paused.recv().unwrap();
        });
        started.recv_timeout(Duration::from_secs(2)).unwrap();

        let (effect, observed) = mpsc::channel();
        assert_eq!(engine.call(Duration::from_millis(5), move |_| effect.send(()).unwrap()), None);
        let (drained, done) = mpsc::channel();
        for _ in 1..MAX_QUEUED_JOBS - 1 {
            engine.post(|_| {});
        }
        engine.post(move |_| drained.send(()).unwrap());
        assert_eq!(engine.call(Duration::from_secs(10), |_| 1), None);
        assert!(!engine.try_post(|_| panic!("overflow job must never be accepted")));
        assert_eq!(engine.rejected_jobs(), 2);
        assert!(matches!(engine.gateway("MESSAGE_DELETE".into(), r#"{"id":"7"}"#.into()), Outcome::Pass));
        resume.send(()).unwrap();
        done.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(observed.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
        assert_eq!(engine.call(Duration::from_secs(2), |_| 7), Some(7));
        assert_eq!(host.stored("history", crate::Area::Data).as_deref(), Some(r#"{"deleted":"7"}"#));
    }
}
