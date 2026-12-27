//! The loader once it is up, the same on every platform: the plugin engine and folder, `status.json`, the watch thread,
//! and what the rest of the loader asks of the plugins.
//! Windows and Linux x86-64 install native hooks; other targets are not supported here.
#![cfg_attr(not(windows), allow(dead_code))]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use endcord_common::{Config, Paths, Status};
use endcord_runtime::{ApiResponse, EngineThread, Options, Outcome};

use crate::gateway::{Plugins, Stats};
use crate::host::PhoenixHost;
use crate::log::{Log, unix_millis};
use crate::net::Answer;
use crate::plugins::Plugins as PluginFolder;

/// Everything the hooks and the watcher share, set once by init
pub(crate) struct Loader {
    pub paths: Paths,
    pub log: Arc<Log>,
    pub host: Arc<PhoenixHost>,
    pub engine: EngineThread,
    pub stats: Stats,
    pub status: Mutex<Status>,
    pub folder: Mutex<PluginFolder>,
}

static LOADER: OnceLock<Loader> = OnceLock::new();
/// Set in init, so hooks can log before `LOADER` exists
static LOG: OnceLock<Arc<Log>> = OnceLock::new();

pub(crate) fn loader() -> Option<&'static Loader> {
    LOADER.get()
}

pub(crate) fn early_log() -> Option<&'static Arc<Log>> {
    LOG.get()
}

/// Opens the log, kept for [`early_log`]
pub(crate) fn open_log(paths: &Paths) -> Arc<Log> {
    let log = Arc::new(Log::open(&paths.log()));
    let _ = log.retain(Config::load(paths).log_retention, SystemTime::now());
    _ = LOG.set(log.clone());
    log
}

pub(crate) fn starting_status(started: SystemTime) -> Status {
    Status {
        pid: std::process::id(),
        loader_version: env!("CARGO_PKG_VERSION").into(),
        started_at: unix_millis(started),
        updated_at: unix_millis(started),
        state: "starting".into(),
        ..Status::default()
    }
}

/// The plugin engine, every plugin in the folder loaded and the enabled ones started
pub(crate) struct Engine {
    pub host: Arc<PhoenixHost>,
    pub engine: EngineThread,
    pub folder: PluginFolder,
}

/// The engine's thread, with no plugin loaded yet. Made before anything in Discord is patched, so a failure here leaves
/// nothing to undo.
pub(crate) struct Spawned {
    host: Arc<PhoenixHost>,
    engine: EngineThread,
}

pub(crate) fn spawn_engine(paths: &Paths, log: &Arc<Log>) -> Result<Spawned, String> {
    let host = Arc::new(PhoenixHost::new(paths.clone(), log.clone()));
    let engine = EngineThread::spawn(host.clone(), Options::default()).map_err(|error| error.to_string())?;
    Ok(Spawned { host, engine })
}

/// Loads every plugin and starts the ones that are on, unless `start` holds them back
pub(crate) fn start_plugins(paths: &Paths, log: &Arc<Log>, spawned: Spawned, start: endcord_common::boot::Start, status: &mut Status) -> Engine {
    let Spawned { host, engine } = spawned;
    let mut folder = PluginFolder::new(paths.clone());
    if start.held {
        folder.hold_enabled();
    }
    // Only the plugins that are on, while Discord waits; the watch thread's first pass loads the rest
    folder.sync_enabled(&engine, log);
    if start.held {
        let held = folder.held();
        let names = folder.names();
        let suspects = endcord_common::boot::suspects(paths, &held)
            .into_iter()
            .map(|id| names.iter().find(|(known, _)| *known == id).map_or(id.clone(), |(_, name)| name.clone()))
            .collect();
        log.warn(&format!("Discord closed early {} times in a row, so the {} plugins that are on stay off this time", start.failed, held.len()));
        status.held = Some(endcord_common::Held { failed: start.failed, suspects });
    }
    // Started before READY, so they see it live
    folder.take_started();
    host.set_names(folder.names());
    status.plugins = folder.statuses();
    Engine { host, engine, folder }
}

/// Whether this start runs with plugins held back, so nothing should hide the card that says so
pub(crate) fn held() -> bool {
    loader().is_some_and(|loader| loader.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).held.is_some())
}

/// What a platform adds to the watch thread
pub(crate) struct Chores {
    /// Once, before the first tick
    pub start: fn(),
    /// Each tick, with the config as it stands after the plugin sync
    pub config: fn(&Config),
    /// Each tick, once held button presses have gone out
    pub tick: fn(),
}

/// Publishes the loader and starts the watch thread
pub(crate) fn run(paths: Paths, log: Arc<Log>, engine: Engine, status: Status, chores: Chores) -> Result<(), ()> {
    let loader =
        Loader { paths, log, host: engine.host, engine: engine.engine, stats: Stats::default(), status: Mutex::new(status), folder: Mutex::new(engine.folder) };
    if LOADER.set(loader).is_err() {
        return Ok(());
    }
    hand_over_early_answers();
    std::thread::Builder::new().name("endcord-watch".into()).spawn(move || watch(chores)).map_err(|_| ())?;
    Ok(())
}

/// For the in-Discord page. None while the folder is busy, so the UI thread never blocks.
pub(crate) fn plugin_catalog() -> Option<endcord_common::page::Catalog> {
    let loader = LOADER.get()?;
    // A watch thread panic poisons the lock but leaves the folder intact
    let folder = match loader.folder.try_lock() {
        Ok(folder) => folder,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(folder.catalog())
}

/// The signed-in user's id, from READY
static ME_ID: RwLock<Option<String>> = RwLock::new(None);

pub(crate) fn me_id() -> Option<String> {
    ME_ID.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub(crate) fn set_me_id(id: String) {
    *ME_ID.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(id);
}

/// The last READY payload, for plugins started after it
static LAST_READY: Mutex<Option<Arc<str>>> = Mutex::new(None);

pub(crate) fn set_last_ready(payload: Option<Arc<str>>) {
    *LAST_READY.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = payload;
}

/// Sends plugins an Endcord event (not from Discord's gateway) without waiting. Skipped when no plugin listens.
pub(crate) fn tell_plugins(event: &'static str, payload: String) {
    let Some(loader) = LOADER.get() else { return };
    if !loader.engine.wants().event(event) {
        return;
    }
    loader.engine.post(move |engine| _ = engine.gateway(event, &payload));
}

/// Runs a request `{ method, path, query, body }` past the plugins. None when none listens or they don't answer within
/// `wait`.
pub(crate) fn ask_request(request: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().requests() {
        return None;
    }
    let outcome = loader.engine.call(wait, move |engine| engine.request(&request));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: a request to the plugins: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome
}

/// [`ask_request`] for a response `{ status, body, request }`
pub(crate) fn ask_response(response: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().responses() {
        return None;
    }
    let outcome = loader.engine.call(wait, move |engine| engine.response(&response));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: an answer to the plugins: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome
}

/// `net.fetch` answers that arrive during startup (a plugin's start() may fetch), delivered once startup is done
static EARLY_ANSWERS: Mutex<Vec<(String, u32, Answer)>> = Mutex::new(Vec::new());

/// Hands a `net.fetch` answer back to the plugin that asked
pub(crate) fn fetched(plugin: String, request: u32, answer: Answer) {
    let Some(loader) = LOADER.get() else {
        EARLY_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, request, answer));
        // Startup may have finished meanwhile and delivered the early ones already
        if LOADER.get().is_some() {
            hand_over_early_answers();
        }
        return;
    };
    loader.engine.post(move |engine| match answer {
        Answer::Done { status, body } => engine.fetched(&plugin, request, status, &body, ""),
        Answer::Failed(error) => engine.fetched(&plugin, request, 0, "", &error),
    });
}

/// Async `discord.request` answers that arrive during startup
type ApiAnswer = Result<ApiResponse, String>;
static EARLY_API_ANSWERS: Mutex<Vec<(String, u32, ApiAnswer)>> = Mutex::new(Vec::new());

/// Hands a `discord.request` answer back to the plugin that asked
pub(crate) fn api_answered(plugin: String, request: u32, answer: ApiAnswer) {
    let Some(loader) = LOADER.get() else {
        EARLY_API_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, request, answer));
        if LOADER.get().is_some() {
            hand_over_early_answers();
        }
        return;
    };
    loader.engine.post(move |engine| match answer {
        Ok(response) => {
            let body = serde_json::to_string(&response.body).unwrap_or_else(|_| "null".into());
            engine.api_answered(&plugin, request, response.status, &body, "");
        }
        Err(error) => engine.api_answered(&plugin, request, 0, "", &error),
    });
}

fn hand_over_early_answers() {
    let early = std::mem::take(&mut *EARLY_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for (plugin, request, answer) in early {
        fetched(plugin, request, answer);
    }
    let early = std::mem::take(&mut *EARLY_API_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for (plugin, request, answer) in early {
        api_answered(plugin, request, answer);
    }
}

/// What the plugin owning `/name` turns a `/name …` message into, if any
pub(crate) fn ask_command(text: String, channel: u64, wait: Duration) -> Option<String> {
    let loader = LOADER.get()?;
    let place = serde_json::json!({ "channelId": channel.to_string() }).to_string();
    loader.engine.call(wait, move |engine| engine.command_text(&text, &place)).flatten()
}

/// [`ask_request`] for an Endcord event, through the plugins' intercepts
pub(crate) fn ask_event(event: &'static str, payload: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().event(event) {
        return None;
    }
    loader.engine.call(wait, move |engine| engine.gateway(event, &payload))
}

/// True when a running plugin's request handler fetches first, so requests deserve a longer wait
pub(crate) fn slow_requests() -> bool {
    LOADER.get().is_some_and(|loader| loader.engine.wants().slow_requests())
}

/// Delivers a press of a plugin's own button without waiting
pub(crate) fn plugin_action(plugin: String, key: String) {
    let Some(loader) = LOADER.get() else { return };
    loader.engine.post(move |engine| engine.action(&plugin, &key));
}

/// Button presses held until the watch thread has applied the saved settings, so the plugin acts on what was saved
static AFTER_SAVE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Once `plugin` has its newly saved settings it gets `then` (one of its buttons), or `saved`
pub(crate) fn after_save(plugin: String, then: Option<String>) {
    let key = then.unwrap_or_else(|| "saved".to_owned());
    AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, key));
}

fn take_after_save() -> Vec<(String, String)> {
    std::mem::take(&mut *AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// Set by the settings page. The watch thread reloads every plugin on its next tick.
static RELOAD: AtomicBool = AtomicBool::new(false);
/// The config's Debug logging, kept current by the watch thread. Logs each event's name, size and outcome, never its
/// contents.
static DEBUG_LOG: AtomicBool = AtomicBool::new(false);

/// How long Discord's UI thread waits for the plugins to allow or block a request
const REQUEST_WAIT: Duration = Duration::from_millis(100);

/// Whether a plugin blocks the request (`http.onRequest` returning false). None when the engine is busy past
/// `REQUEST_WAIT`, so the caller can reuse its last answer.
pub(crate) fn request_blocked(method: &str, path: &str) -> Option<bool> {
    let Some(loader) = LOADER.get() else { return Some(false) };
    if !loader.engine.wants().requests() {
        return Some(false);
    }
    let request = serde_json::json!({ "method": method, "path": path, "query": {}, "body": null }).to_string();
    let outcome = loader.engine.call(REQUEST_WAIT, move |engine| engine.request(&request));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: request decision: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome.map(|outcome| matches!(outcome, Outcome::Drop))
}

fn event_for_log(event: &str) -> &str {
    if !event.is_empty() && event.len() <= 64 && event.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') {
        event
    } else {
        "unknown event"
    }
}

#[test]
fn only_protocol_shaped_event_names_are_logged() {
    assert_eq!(event_for_log("MESSAGE_CREATE"), "MESSAGE_CREATE");
    for event in ["", "user@example.test", "abc", "READY\nprivate", "https://example.test/?token=private"] {
        assert_eq!(event_for_log(event), "unknown event");
    }
    assert_eq!(event_for_log(&"A".repeat(65)), "unknown event");
}

#[test]
fn log_outcomes_never_include_replacement_content() {
    assert_eq!(describe(&Outcome::Replace("private message".into())), "replaced");
    assert_eq!(describe(&Outcome::Retype { event: "private event".into(), payload: "private payload".into() }), "retyped");
}

fn describe(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "unchanged",
        Outcome::Replace(_) => "replaced",
        Outcome::Retype { .. } => "retyped",
        Outcome::Drop => "dropped",
    }
}

/// Reloads every plugin from its file on the watch thread's next tick. Runs on Discord's UI thread, so it never waits
/// on the folder lock.
pub(crate) fn reload_plugins() {
    RELOAD.store(true, Ordering::Relaxed);
}

impl Plugins for EngineThread {
    fn wants(&self, event: &str) -> bool {
        self.wants().event(event)
    }

    fn gateway(&self, event: &str, payload: &str) -> Outcome {
        let outcome = EngineThread::gateway(self, event.to_owned(), payload.to_owned());
        if DEBUG_LOG.load(Ordering::Relaxed)
            && let Some(log) = LOG.get()
        {
            let event = event_for_log(event);
            log.info(&format!("debug: {event} ({} bytes): {}", payload.len(), describe(&outcome)));
        }
        outcome
    }
}

/// Seconds between samples of each plugin's memory
const MEMORY_EVERY: u64 = 30;

/// Applies folder changes every second, and every few seconds writes the status if anything changed
fn watch(chores: Chores) {
    let Some(loader) = LOADER.get() else { return };
    let mut ticks = 0u64;
    let mut retention = Config::load(&loader.paths).log_retention;
    // Once Discord has stayed up this long, the start was a good one (see `endcord_common::boot`)
    let (up, mut proved) = (std::time::Instant::now(), false);
    // Each running plugin's runtime memory in KiB and running time in milliseconds, as last sampled
    let mut memory: std::collections::HashMap<String, (u32, u32)> = std::collections::HashMap::new();
    (chores.start)();
    loop {
        std::thread::sleep(Duration::from_secs(1));
        ticks += 1;
        if !proved && up.elapsed() >= endcord_common::boot::HEALTHY_AFTER {
            let held = loader.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).held.is_some();
            let running = (!held).then(|| loader.folder.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).running());
            endcord_common::boot::confirm(&loader.paths, running);
            proved = true;
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let config = Config::load(&loader.paths);
            DEBUG_LOG.store(config.debug_log, Ordering::Relaxed);
            if config.log_retention != retention || ticks.is_multiple_of(3600) {
                retention = config.log_retention;
                let _ = loader.log.retain(retention, SystemTime::now());
            }
            // Saves made before this sync reach their plugins after it. One made during it waits for the next.
            let saved = take_after_save();
            // Hold the folder only for the sync. The settings page reads the catalog while drawing, and what follows
            // may wait on Discord's UI thread (the window title).
            let (changed, statuses) = {
                let mut folder = loader.folder.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if RELOAD.swap(false, Ordering::Relaxed) {
                    folder.forget();
                    loader.log.info("reloading every plugin, as the settings page asked");
                }
                let changed = folder.sync(&loader.engine, &loader.log);
                if changed {
                    loader.host.set_names(folder.names());
                }
                // A plugin started after READY gets it, as if it had been running then
                let ready = LAST_READY.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                for id in folder.take_started() {
                    if let Some(ready) = ready.clone() {
                        loader.engine.post(move |engine| engine.replay(&id, "READY", &ready));
                    }
                }
                (changed, folder.statuses())
            };
            // Read again, since a switch may have flipped during a slow sync
            let config = Config::load(&loader.paths);
            (chores.config)(&config);
            // Button presses held for a save. The plugins have the saved settings now.
            for (plugin, key) in saved {
                loader.engine.post(move |engine| engine.action(&plugin, &key));
            }
            (chores.tick)();
            crate::api::expire_idle();
            // Asked before the status is locked, since the engine may be busy for a moment
            let sampled = ticks.is_multiple_of(MEMORY_EVERY);
            if sampled {
                let ids: Vec<String> = statuses.iter().filter(|plugin| plugin.running).map(|plugin| plugin.id.clone()).collect();
                let sizes = loader.engine.call(Duration::from_millis(200), move |engine| {
                    ids.into_iter()
                        .map(|id| {
                            let kb = engine.memory(&id).map_or(0, |bytes| u32::try_from(bytes / 1024).unwrap_or(u32::MAX));
                            let ms = engine.busy(&id).map_or(0, |busy| u32::try_from(busy.as_millis()).unwrap_or(u32::MAX));
                            (id, (kb, ms))
                        })
                        .collect::<Vec<_>>()
                });
                if let Some(sizes) = sizes {
                    memory = sizes.into_iter().collect();
                }
            }
            let mut status = loader.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            static REPORTED_REJECTIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let rejected = loader.engine.rejected_jobs();
            if REPORTED_REJECTIONS.swap(rejected, std::sync::atomic::Ordering::Relaxed) != rejected {
                loader.log.warn(&format!("plugin engine: {rejected} jobs rejected by the bounded queue"));
            }
            let counters = loader.stats.snapshot();
            let counters_changed = counters != status.counters;
            let mut statuses = statuses;
            for plugin in &mut statuses {
                plugin.errors = loader.host.errors(&plugin.id);
                (plugin.memory_kb, plugin.busy_ms) = memory.get(&plugin.id).copied().unwrap_or((0, 0));
            }
            let errors_changed = statuses.iter().zip(&status.plugins).any(|(now, was)| now.errors != was.errors);
            if changed || sampled || (ticks.is_multiple_of(5) && (counters_changed || errors_changed)) {
                if counters_changed {
                    loader.log.info(&format!(
                        "gateway: {} frames, {} events to plugins, {} replaced, {} dropped",
                        counters.frames, counters.events, counters.replaced, counters.dropped
                    ));
                }
                status.plugins = statuses;
                status.counters = counters;
                status.updated_at = unix_millis(SystemTime::now());
                _ = status.save(&loader.paths);
            }
        }));
        if outcome.is_err() {
            loader.log.error("the watcher hit a bug and skipped a beat");
        }
    }
}
