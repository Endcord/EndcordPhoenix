//! Runs an `Engine` on its own thread so the client's threads only ever wait a bounded time.

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::engine::{CommandInfo, Engine, Error, Options, Outcome, PluginInfo, Wants};
use crate::host::Host;

type Job = Box<dyn FnOnce(&mut Engine) + Send>;

pub struct EngineThread {
    jobs: Sender<Job>,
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
        let (jobs, queue) = mpsc::channel::<Job>();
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
        Ok(Self { jobs, wants, wait, start_wait })
    }

    /// What the running plugins listen to; ask this before handing the engine anything
    pub fn wants(&self) -> &Wants {
        &self.wants
    }

    /// Runs `f` on the engine without waiting for it
    pub fn post(&self, f: impl FnOnce(&mut Engine) + Send + 'static) {
        _ = self.jobs.send(Box::new(f));
    }

    /// Runs `f` on the engine; None if it hasn't answered within `timeout` (it still runs later)
    pub fn call<R: Send + 'static>(&self, timeout: Duration, f: impl FnOnce(&mut Engine) -> R + Send + 'static) -> Option<R> {
        let (answer, answered) = mpsc::sync_channel(1);
        self.jobs.send(Box::new(move |engine| _ = answer.send(f(engine)))).ok()?;
        answered.recv_timeout(timeout).ok()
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
