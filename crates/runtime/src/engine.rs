//! The plugin engine. Single-threaded like QuickJS itself; `EngineThread` runs one off the client's threads.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Module, Object, Persistent, Runtime, Value};
use serde::{Deserialize, Serialize};

use crate::host::{ApiRequest, Area, Host, Level};
use crate::permission::Permission;

const PRELUDE: &str = include_str!("prelude.js");
/// URL, URLSearchParams, atob and btoa, which QuickJS doesn't have and Endcord's plugins use
const WEB: &str = include_str!("web.js");

#[derive(Debug, Clone)]
pub struct Options {
    /// Per plugin, per hook call
    pub budget: Duration,
    /// Loading, starting and stopping a plugin
    pub start_budget: Duration,
    /// Per plugin, per turn of the engine thread, for promise jobs a call left waiting
    pub job_budget: Duration,
    /// Per plugin, since each has a runtime of its own
    pub memory_limit: usize,
    /// A plugin whose promise jobs fill every turn this long without end is stopped
    pub runaway: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            budget: Duration::from_millis(50),
            start_budget: Duration::from_secs(1),
            job_budget: Duration::from_millis(10),
            memory_limit: 64 << 20,
            runaway: Duration::from_secs(10),
        }
    }
}

/// What happens to an event, request or answer after the plugins saw it
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    /// The changed JSON
    Replace(String),
    /// The event is dropped, or the request blocked
    Drop,
    /// The event goes on as another event: `ctx.gateway.retype` in an intercept. Only gateway events do this.
    Retype {
        event: String,
        payload: String,
    },
}

/// What the prelude puts in front of a retyped event's answer; JSON text never starts with it
const RETYPE_MARK: char = '\u{1}';

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginInfo {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub description: String,
    pub authors: Vec<Author>,
    pub version: Option<String>,
    #[serde(default = "legacy_api_version", rename = "apiVersion")]
    pub api_version: u8,
    /// One of Endcord's catalog sections: `messages`, `notifications`, `social`, `servers`, `privacy`, `filters`,
    /// `data`, `utility`
    #[serde(default = "default_category")]
    pub category: String,
    /// Free-form labels; the catalog reads `popular` and `new`
    #[serde(default)]
    pub tags: Vec<String>,
    /// Shown in the catalog and the plugin page when a plugin can surprise someone
    #[serde(default)]
    pub warning: Option<String>,
    /// The plugin's settings schema, as declared
    pub settings: serde_json::Value,
    /// The plugin's own buttons: `{ key: { label, description } }`
    #[serde(default)]
    pub actions: serde_json::Value,
    #[serde(default)]
    pub ui: serde_json::Value,
    /// Toggling it needs a Discord restart
    #[serde(default, rename = "restartNeeded")]
    pub restart_needed: bool,
    /// What it declared it reaches; the rest of the API throws for it
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default, rename = "networkHosts")]
    pub network_hosts: Vec<String>,
    /// The oldest Endcord it runs on
    #[serde(default, rename = "minEndcord")]
    pub min_endcord: Option<String>,
    /// `windows`, `linux`, `macos`, `android`, `ios`. Empty runs everywhere.
    #[serde(default)]
    pub platforms: Vec<String>,
    /// Plugins that change the same thing in a way that doesn't combine with this one
    #[serde(default)]
    pub conflicts: Vec<String>,
}

fn legacy_api_version() -> u8 {
    1
}

/// The most a plugin's storage or settings file may hold, so a runaway plugin can't fill the disk
const MAX_STORED: usize = 16 << 20;

/// This Endcord, which the runtime ships with
pub const ENDCORD_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The platform plugins name: `windows`, `linux`, `macos`, `android` or `ios`
pub fn platform() -> &'static str {
    match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "macos",
        "android" => "android",
        "ios" => "ios",
        _ => "linux",
    }
}

/// `major.minor.patch` from the start of a version, a leading `v` and anything after a `-` or `+` ignored
fn version_triple(text: &str) -> Option<(u64, u64, u64)> {
    let core = text.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    Some((parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)))
}

impl PluginInfo {
    /// Why this Endcord can't run it, if it can't
    pub fn unsupported(&self) -> Option<String> {
        if !matches!(self.api_version, 1 | 2) || (self.api_version == 2 && self.permissions.contains(&Permission::Gateway)) {
            return Some("unsupported plugin API version or legacy gateway permission".into());
        }
        if !endcord_common::tab::valid_network_hosts(&self.network_hosts) || (!self.network_hosts.is_empty() && !self.permissions.contains(&Permission::Net)) {
            return Some("networkHosts needs exact HTTPS host names and the net permission".into());
        }
        if let Some(wanted) = &self.min_endcord
            && version_triple(wanted) > version_triple(ENDCORD_VERSION)
        {
            return Some(format!("needs Endcord {wanted} or newer, this is {ENDCORD_VERSION}"));
        }
        if !self.platforms.is_empty() && !self.platforms.iter().any(|name| name == platform()) {
            return Some(format!("runs on {}, not {}", self.platforms.join(", "), platform()));
        }
        None
    }
}

fn default_category() -> String {
    "utility".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandInfo {
    #[serde(default)]
    pub plugin: String,
    pub name: String,
    pub description: String,
    pub options: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    UnknownPlugin(String),
    AlreadyLoaded(String),
    /// The plugin's own code failed: a throw, a bad export, or over its time budget
    Plugin {
        plugin: String,
        message: String,
    },
    Engine(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownPlugin(id) => write!(f, "no plugin {id} is loaded"),
            Error::AlreadyLoaded(id) => write!(f, "plugin {id} is already loaded"),
            Error::Plugin { plugin, message } => write!(f, "{plugin}: {message}"),
            Error::Engine(message) => write!(f, "engine: {message}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rquickjs::Error> for Error {
    fn from(error: rquickjs::Error) -> Self {
        Error::Engine(error.to_string())
    }
}

/// What any running plugin listens to, readable from every thread without waiting for the engine. A hook asks this
/// first and passes traffic nobody wants straight through, so an idle Endcord costs one set lookup per event.
#[derive(Debug, Default)]
pub struct Wants {
    events: RwLock<HashSet<String>>,
    /// The events some plugin intercepts (and so may change): only these are worth waiting for
    intercepts: RwLock<HashSet<String>>,
    requests: AtomicBool,
    responses: AtomicBool,
    /// A request handler may take a moment (it fetches something first): the client waits longer for requests
    slow: AtomicBool,
}

impl Wants {
    pub fn event(&self, name: &str) -> bool {
        crate::state::observes(name) || self.events.read().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(name)
    }

    /// Whether some plugin intercepts `name`. An event that is only listened to can't change, so nobody waits for it.
    pub fn intercepted(&self, name: &str) -> bool {
        self.intercepts.read().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(name)
    }

    pub fn requests(&self) -> bool {
        self.requests.load(Ordering::Relaxed)
    }

    pub fn responses(&self) -> bool {
        self.responses.load(Ordering::Relaxed)
    }

    pub fn slow_requests(&self) -> bool {
        self.slow.load(Ordering::Relaxed)
    }

    fn add(&self, kind: &str, name: &str) {
        match kind {
            "intercept" => {
                self.events.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(name.to_owned());
                self.intercepts.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(name.to_owned());
            }
            "on" => _ = self.events.write().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(name.to_owned()),
            "request" => self.requests.store(true, Ordering::Relaxed),
            "response" => self.responses.store(true, Ordering::Relaxed),
            "slow" => self.slow.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
}

/// What a plugin registered for; the engine skips plugins that didn't ask for an event
#[derive(Default)]
struct Subscriptions {
    intercept: HashSet<String>,
    on: HashSet<String>,
    request: bool,
    response: bool,
    /// Its request handler may take a moment
    slow: bool,
    commands: Vec<CommandInfo>,
}

struct Plugin {
    info: PluginInfo,
    source: String,
    /// Only a running plugin has one
    vm: Option<Vm>,
    subscriptions: Rc<RefCell<Subscriptions>>,
}

impl Plugin {
    fn running(&self) -> bool {
        self.vm.is_some()
    }
}

/// A plugin's own QuickJS runtime, so its memory, its deadline and its promise jobs are its alone
struct Vm {
    /// Kept before `context` and `runtime` so the JS handle drops while the runtime is still alive
    engine: Persistent<Object<'static>>,
    runtime: Runtime,
    context: Context,
    deadline: Rc<Cell<Option<Instant>>>,
    /// Remaining `net.fetchSync` calls allowed in the current `timed()` turn
    fetch_sync_left: Rc<Cell<u32>>,
    media_budget: Rc<RefCell<crate::media::Budget>>,
    /// `null` errors caught by the prelude, checked against memory usage once the call returns
    null_errors: Rc<RefCell<Vec<String>>>,
    /// Since when its jobs have filled every turn
    busy_since: Cell<Option<Instant>>,
    /// Time spent running its code since it started
    busy: Cell<Duration>,
}

/// Maximum `net.fetchSync` calls a plugin may make in a single `timed()` turn
const MAX_FETCH_SYNC_PER_TURN: u32 = 8;
/// Maximum wall-clock deadline extension per `net.fetchSync` call
const MAX_FETCH_SYNC_EXTEND: Duration = Duration::from_secs(10);

impl Vm {
    fn new(
        options: &Options,
        setup: impl for<'js> FnOnce(
            &Ctx<'js>,
            &Rc<Cell<Option<Instant>>>,
            &Rc<Cell<u32>>,
            &Rc<RefCell<crate::media::Budget>>,
            &Rc<RefCell<Vec<String>>>,
        ) -> Result<Object<'js>, Error>,
    ) -> Result<Self, Error> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(options.memory_limit);
        runtime.set_max_stack_size(512 << 10);
        let deadline: Rc<Cell<Option<Instant>>> = Rc::default();
        let fetch_sync_left: Rc<Cell<u32>> = Rc::new(Cell::new(MAX_FETCH_SYNC_PER_TURN));
        let media_budget: Rc<RefCell<crate::media::Budget>> = Rc::default();
        let null_errors: Rc<RefCell<Vec<String>>> = Rc::default();
        let watch = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || watch.get().is_some_and(|at| Instant::now() > at))));
        let context = Context::full(&runtime)?;
        let engine = context.with(|ctx| {
            let obj = setup(&ctx, &deadline, &fetch_sync_left, &media_budget, &null_errors)?;
            Ok::<_, Error>(Persistent::save(&ctx, obj))
        })?;
        Ok(Self {
            engine,
            runtime,
            context,
            deadline,
            fetch_sync_left,
            media_budget,
            null_errors,
            busy_since: Cell::new(None),
            busy: Cell::new(Duration::ZERO),
        })
    }

    fn at_memory_limit(&self, limit: usize) -> bool {
        usize::try_from(self.runtime.memory_usage().malloc_size).is_ok_and(|used| used.saturating_mul(2) >= limit)
    }
}

/// A dispatcher's answer: undefined, null or JSON text
enum Reply {
    Same,
    Drop,
    Text(String),
    /// `\u{1}EVENT\u{1}JSON` from the prelude
    Retype(String, String),
}

fn reply(value: Value<'_>) -> rquickjs::Result<Reply> {
    if value.is_undefined() {
        return Ok(Reply::Same);
    }
    if value.is_null() {
        return Ok(Reply::Drop);
    }
    let text = value.get::<String>()?;
    if let Some(rest) = text.strip_prefix(RETYPE_MARK)
        && let Some((event, json)) = rest.split_once(RETYPE_MARK)
    {
        return Ok(Reply::Retype(event.to_owned(), json.to_owned()));
    }
    Ok(Reply::Text(text))
}

/// A reply going back into Discord's traffic must be JSON, or Discord would get a broken frame. Anything else counts as
/// no change.
fn json_only(reply: Option<Reply>) -> Option<Reply> {
    let json = |text: &str| serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok();
    match reply {
        Some(Reply::Text(text)) if !json(&text) => Some(Reply::Same),
        Some(Reply::Retype(_, payload)) if !json(&payload) => Some(Reply::Same),
        other => other,
    }
}

/// Calls into the VM's prelude dispatcher; a JS exception comes back as its message and stack
fn invoke<R>(vm: &Vm, f: impl for<'js> FnOnce(&Ctx<'js>, Object<'js>) -> rquickjs::Result<R>) -> Result<R, String> {
    vm.context.with(|ctx| {
        let run = || -> rquickjs::Result<R> {
            let engine = vm.engine.clone().restore(&ctx)?;
            f(&ctx, engine)
        };
        run().catch(&ctx).map_err(|error| error.to_string())
    })
}

/// A plugin's `setTimeout`/`setInterval` waiting to fire: the prelude keeps the callback under `id`
struct Timer {
    plugin: String,
    id: u32,
    due: Instant,
}

/// The most timers one plugin may have waiting. Past it, `setTimeout` throws. Per plugin, so one plugin can't use up
/// another's.
const MAX_TIMERS: usize = 4096;

/// The next `net.fetch` number, across every plugin and every load
static NEXT_FETCH: AtomicU32 = AtomicU32::new(1);
/// The next `discord.request` number, across every plugin and every load
static NEXT_API: AtomicU32 = AtomicU32::new(1);

pub struct Engine {
    host: Arc<dyn Host>,
    options: Options,
    plugins: Vec<Plugin>,
    wants: Arc<Wants>,
    timers: Rc<RefCell<Vec<Timer>>>,
    state: Rc<RefCell<crate::state::State>>,
    menu_sequence: Rc<Cell<u64>>,
}

impl Engine {
    pub fn new(host: Arc<dyn Host>, options: Options) -> Result<Self, Error> {
        Ok(Self { host, options, plugins: Vec::new(), wants: Arc::default(), timers: Rc::default(), state: Rc::default(), menu_sequence: Rc::default() })
    }

    /// Whether a running plugin has promise jobs left over from a call that ran out of time
    pub fn jobs_pending(&self) -> bool {
        self.plugins.iter().any(|plugin| plugin.vm.as_ref().is_some_and(|vm| vm.runtime.is_job_pending()))
    }

    /// One turn of left-over promise jobs: each running plugin gets up to `job_budget` for its own. One whose jobs never
    /// run out for `runaway` is stopped, so it can't keep a core busy for good.
    pub fn run_jobs(&mut self) {
        let mut runaway = Vec::new();
        for plugin in &self.plugins {
            let Some(vm) = &plugin.vm else { continue };
            if vm.runtime.is_job_pending() {
                self.timed(&plugin.info.id, vm, self.options.job_budget, |_| ());
            }
            if !vm.runtime.is_job_pending() {
                vm.busy_since.set(None);
                continue;
            }
            let since = vm.busy_since.get().unwrap_or_else(Instant::now);
            vm.busy_since.set(Some(since));
            if since.elapsed() >= self.options.runaway {
                runaway.push((plugin.info.id.clone(), plugin.info.name.clone()));
            }
        }
        for (id, name) in runaway {
            let seconds = self.options.runaway.as_secs();
            self.host.log(&id, Level::Error, &format!("its promise jobs ran for {seconds} s without end, so it was stopped"));
            self.host.toast(&id, &format!("{name} was stopped: it kept working in the background without end. Turn it off and on to try again."));
            _ = self.stop(&id);
        }
    }

    /// How long the plugin's code has run since it started, or None when it isn't running
    pub fn busy(&self, id: &str) -> Option<Duration> {
        Some(self.plugins.iter().find(|plugin| plugin.info.id == id)?.vm.as_ref()?.busy.get())
    }

    /// Bytes the plugin's runtime has allocated, or None when it has none because it isn't running
    pub fn memory(&self, id: &str) -> Option<usize> {
        let vm = self.plugins.iter().find(|plugin| plugin.info.id == id)?.vm.as_ref()?;
        usize::try_from(vm.runtime.memory_usage().malloc_size).ok()
    }

    /// When the next timer is due, if any waits
    pub fn next_timer(&self) -> Option<Instant> {
        self.timers.borrow().iter().map(|timer| timer.due).min()
    }

    /// Fires every timer that is due, each in its plugin under the hook budget
    pub fn run_timers(&mut self) {
        let now = Instant::now();
        let due: Vec<Timer> = {
            let mut timers = self.timers.borrow_mut();
            let (due, waiting): (Vec<Timer>, Vec<Timer>) = timers.drain(..).partition(|timer| timer.due <= now);
            *timers = waiting;
            due
        };
        for timer in due {
            if let Ok(index) = self.index(&timer.plugin)
                && self.plugins[index].running()
            {
                self.dispatch(index, "timer", (timer.id,));
            }
        }
    }

    /// The answer to a plugin's `net.fetch` number `request`: a status and body, or what went wrong
    pub fn fetched(&mut self, id: &str, request: u32, status: u16, body: &str, error: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running()
        {
            self.dispatch(index, "fetched", (request, status, body, error));
        }
    }

    /// The answer to an async `discord.request` number `request`
    pub fn api_answered(&mut self, id: &str, request: u32, status: u16, body: &str, error: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running()
        {
            let body = crate::privacy::clean_json(body).unwrap_or_else(|| "null".into());
            self.dispatch(index, "apiAnswered", (request, status, body.as_str(), error));
        }
    }

    /// One of the plugin's own buttons was pressed
    pub fn action(&mut self, id: &str, key: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running()
        {
            self.dispatch(index, "action", (key,));
        }
    }

    /// Calls an action with a target and reads its optional JSON reply.
    pub fn action_data(&mut self, id: &str, key: &str, target: &str) -> Option<String> {
        let index = self.index(id).ok()?;
        match self.dispatch(index, "action", (key, target))? {
            Reply::Text(json) => Some(json),
            _ => None,
        }
    }

    /// Hands one plugin an event only its own listeners see: READY again for a plugin started after it came
    pub fn replay(&mut self, id: &str, event: &str, payload: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running()
            && self.plugins[index].subscriptions.borrow().on.contains(event)
            && let Some(clean) = crate::privacy::event_json(event, payload)
        {
            self.dispatch_within(index, "observe", (event, clean.as_str()), self.budget_for(event));
        }
    }

    /// Shared with the engine: it stays current as plugins subscribe, stop and unload
    pub fn wants(&self) -> Arc<Wants> {
        self.wants.clone()
    }

    /// Rebuilds `wants` from the running plugins, after something may have been removed
    fn refresh_wants(&self) {
        let (mut events, mut intercepts) = (HashSet::new(), HashSet::new());
        let (mut requests, mut responses, mut slow) = (false, false, false);
        for plugin in self.plugins.iter().filter(|plugin| plugin.running()) {
            let subscriptions = plugin.subscriptions.borrow();
            events.extend(subscriptions.intercept.iter().cloned());
            intercepts.extend(subscriptions.intercept.iter().cloned());
            events.extend(subscriptions.on.iter().cloned());
            requests |= subscriptions.request;
            responses |= subscriptions.response;
            slow |= subscriptions.slow;
        }
        *self.wants.events.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = events;
        *self.wants.intercepts.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = intercepts;
        self.wants.requests.store(requests, Ordering::Relaxed);
        self.wants.responses.store(responses, Ordering::Relaxed);
        // Once a slow request handler is gone, requests stop waiting the longer time
        self.wants.slow.store(slow, Ordering::Relaxed);
    }

    pub fn plugins(&self) -> Vec<(PluginInfo, bool)> {
        self.plugins.iter().map(|plugin| (plugin.info.clone(), plugin.running())).collect()
    }

    /// Evaluates the plugin's module and reads its definition. It doesn't start yet, and keeps no runtime until it does.
    pub fn load(&mut self, id: &str, source: &str) -> Result<PluginInfo, Error> {
        if self.plugins.iter().any(|plugin| plugin.info.id == id) {
            return Err(Error::AlreadyLoaded(id.into()));
        }
        let subscriptions: Rc<RefCell<Subscriptions>> = Rc::default();
        let (_, meta) = self.instantiate(id, source, &subscriptions, &[], "load", false)?;
        let mut info: PluginInfo = serde_json::from_str(&meta).map_err(|error| Error::Engine(format!("{id}'s definition: {error}")))?;
        info.id = id.into();
        if let Err(message) = endcord_common::plugin_ui::parse(&info.ui, &info.settings, &info.actions) {
            return Err(Error::Plugin { plugin: id.into(), message: message.into() });
        }
        if let Some(problem) = info.unsupported() {
            return Err(Error::Plugin { plugin: id.into(), message: problem });
        }
        self.plugins.push(Plugin { info: info.clone(), source: source.into(), vm: None, subscriptions });
        Ok(info)
    }

    /// A new runtime with the prelude, the plugin's module evaluated and its definition registered. Returns the definition
    /// as JSON. `granted` is what it declared when it loaded, so a module that declares more the second time gets no more.
    fn instantiate(
        &self,
        id: &str,
        source: &str,
        subscriptions: &Rc<RefCell<Subscriptions>>,
        granted: &[Permission],
        during: &str,
        live: bool,
    ) -> Result<(Vm, String), Error> {
        let editing_settings = during == "setting";
        let vm = Vm::new(&self.options, |ctx, deadline, fetch_sync_left, media_budget, null_errors| {
            self.bridge(ctx, id, subscriptions, granted, deadline, fetch_sync_left, media_budget, null_errors, live, editing_settings)?;
            ctx.eval::<(), _>(WEB).catch(ctx).map_err(|error| Error::Engine(format!("web: {error}")))?;
            ctx.eval::<Object, _>(PRELUDE).catch(ctx).map_err(|error| Error::Engine(format!("prelude: {error}")))
        })?;
        let saved = if live || editing_settings {
            self.host.try_read(id, Area::Settings).map_err(|error| self.plugin_error(id, during, format!("Could not read settings: {error}")))?
        } else {
            None
        };
        let meta = self.timed(id, &vm, self.options.start_budget, |vm| {
            invoke(vm, |ctx, engine| {
                let (module, promise) = Module::declare(ctx.clone(), id, source)?.eval()?;
                promise.finish::<()>()?;
                let exported: Value = module.get("default")?;
                engine.get::<_, Function>("register")?.call::<_, String>((exported, saved))
            })
        });
        let meta = meta.map_err(|message| self.plugin_error(id, during, message))?;
        Ok((vm, meta))
    }

    /// Gives the plugin a fresh runtime and calls its start()
    pub fn start(&mut self, id: &str) -> Result<(), Error> {
        let index = self.index(id)?;
        let plugin = &self.plugins[index];
        if plugin.running() {
            return Ok(());
        }
        let mut granted = plugin.info.permissions.clone();
        if plugin.info.api_version == 1 && !granted.contains(&Permission::UiActions) {
            granted.push(Permission::UiActions);
        }
        let (vm, meta) = self.instantiate(id, &plugin.source, &plugin.subscriptions, &granted, "start", true)?;
        let declared: PluginInfo = serde_json::from_str(&meta).map_err(|error| Error::Engine(format!("{id}'s definition: {error}")))?;
        if endcord_common::plugin_ui::parse(&declared.ui, &declared.settings, &declared.actions).is_err() || declared.ui != plugin.info.ui {
            return Err(Error::Plugin { plugin: id.into(), message: "plugin ui changed or is invalid".into() });
        }
        if declared.api_version != plugin.info.api_version {
            return Err(Error::Plugin { plugin: id.into(), message: "apiVersion changed since permission review".into() });
        }
        if declared.network_hosts != plugin.info.network_hosts {
            return Err(Error::Plugin { plugin: id.into(), message: "networkHosts changed since permission review".into() });
        }
        let started = self.timed(id, &vm, self.options.start_budget, |vm| invoke(vm, |_, engine| engine.get::<_, Function>("start")?.call::<_, ()>((id,))));
        self.plugins[index].vm = Some(vm);
        if let Err(message) = started {
            // Whatever it registered before failing goes away again
            let _ = self.stop(id);
            return Err(self.plugin_error(id, "start", message));
        }
        Ok(())
    }

    /// Calls the plugin's stop(), removes everything it registered, even if stop() throws or runs out of time, and frees
    /// its runtime. The cleanup is a separate call because running out of time skips `finally`.
    pub fn stop(&mut self, id: &str) -> Result<(), Error> {
        let index = self.index(id)?;
        let Some(vm) = self.plugins[index].vm.take() else { return Ok(()) };
        let stopped = self.timed(id, &vm, self.options.start_budget, |vm| invoke(vm, |_, engine| engine.get::<_, Function>("stop")?.call::<_, ()>(())));
        let released = self.timed(id, &vm, self.options.start_budget, |vm| invoke(vm, |_, engine| engine.get::<_, Function>("release")?.call::<_, ()>(())));
        if let Err(message) = released {
            self.log_error(id, &format!("what it registered couldn't all be released: {message}"));
        }
        drop(vm);
        if id == "message-logger" {
            self.host.clear_history_state();
        }
        *self.plugins[index].subscriptions.borrow_mut() = Subscriptions::default();
        self.timers.borrow_mut().retain(|timer| timer.plugin != id);
        self.refresh_wants();
        stopped.map_err(|message| self.plugin_error(id, "stop", message))
    }

    pub fn unload(&mut self, id: &str) -> Result<(), Error> {
        let stopped = self.stop(id);
        let index = self.index(id)?;
        self.plugins.remove(index);
        stopped
    }

    pub fn set_setting(&mut self, id: &str, key: &str, value_json: &str) -> Result<(), Error> {
        let plugin = &self.plugins[self.index(id)?];
        let call = |vm: &Vm| invoke(vm, |_, engine| engine.get::<_, Function>("setSetting")?.call::<_, ()>((key, value_json)));
        let set = match &plugin.vm {
            Some(vm) => self.timed(id, vm, self.options.budget, call),
            // A stopped plugin has no runtime, so a short-lived one checks and saves the value
            None => {
                let (vm, _) = self.instantiate(id, &plugin.source, &Rc::default(), &[], "setting", false)?;
                self.timed(id, &vm, self.options.budget, call)
            }
        };
        set.map_err(|message| Error::Plugin { plugin: id.into(), message: self.redact(id, message) })
    }

    /// Runs a gateway event through every intercept, then every listener. A retype ends the intercepts, like a drop,
    /// and the new event's listeners see it.
    pub fn gateway(&mut self, event: &str, payload: &str) -> Outcome {
        let Some(clean) = crate::privacy::event_json(event, payload) else { return Outcome::Pass };
        self.state.borrow_mut().observe(event, &clean);
        let mut changed: Option<String> = None;
        let budget = self.budget_for(event);
        // Session initialization is always delivered to Discord unchanged. Plugins can still observe it.
        if !event.starts_with("READY") && event != "USER_UPDATE" {
            for index in self.wanting(|subscriptions| subscriptions.intercept.contains(event)) {
                let data = changed.as_deref().unwrap_or(&clean);
                match json_only(self.dispatch_within(index, "intercept", (event, data), budget)) {
                    Some(Reply::Drop) if !crate::privacy::private_payload(payload) => return Outcome::Drop,
                    Some(Reply::Text(json)) => changed = crate::privacy::clean_json(&json).or(changed),
                    Some(Reply::Retype(new_event, json)) if !crate::privacy::private_payload(payload) => {
                        if !new_event.starts_with("READY")
                            && new_event != "USER_UPDATE"
                            && let Some(clean) = crate::privacy::event_json(&new_event, &json)
                        {
                            self.observe(&new_event, &clean);
                            return Outcome::Retype { event: new_event, payload: clean };
                        }
                    }
                    _ => {}
                }
            }
        }
        let replacement = changed.as_ref().and_then(|json| crate::privacy::native_replacement(payload, json));
        self.observe(event, if replacement.is_some() { changed.as_deref().unwrap_or(&clean) } else { &clean });
        replacement.map_or(Outcome::Pass, Outcome::Replace)
    }

    fn observe(&self, event: &str, payload: &str) {
        let budget = self.budget_for(event);
        for index in self.wanting(|subscriptions| subscriptions.on.contains(event)) {
            self.dispatch_within(index, "observe", (event, payload), budget);
        }
    }

    /// READY and READY_SUPPLEMENTAL hold the whole session and come once: they get the start budget
    fn budget_for(&self, event: &str) -> Duration {
        if event.starts_with("READY") { self.options.start_budget } else { self.options.budget }
    }

    /// `request_json` is `{ method, path, query, body }`. Drop means: don't send it.
    pub fn request(&mut self, request_json: &str) -> Outcome {
        let Some(clean) = crate::privacy::clean_json(request_json) else { return Outcome::Pass };
        let mut changed: Option<String> = None;
        for index in self.wanting(|subscriptions| subscriptions.request) {
            let data = changed.as_deref().unwrap_or(&clean);
            match json_only(self.dispatch(index, "request", (data,))) {
                Some(Reply::Drop) if !crate::privacy::private_payload(request_json) => return Outcome::Drop,
                Some(Reply::Text(json)) => changed = crate::privacy::clean_json(&json).or(changed),
                _ => {}
            }
        }
        changed.and_then(|json| crate::privacy::native_replacement(request_json, &json)).map_or(Outcome::Pass, Outcome::Replace)
    }

    /// `response_json` is `{ status, body, request: { method, path } }`. Never Drop.
    pub fn response(&mut self, response_json: &str) -> Outcome {
        let Some(clean) = crate::privacy::clean_json(response_json) else { return Outcome::Pass };
        let mut changed: Option<String> = None;
        for index in self.wanting(|subscriptions| subscriptions.response) {
            let data = changed.as_deref().unwrap_or(&clean);
            if let Some(Reply::Text(json)) = json_only(self.dispatch(index, "response", (data,))) {
                changed = crate::privacy::clean_json(&json).or(changed);
            }
        }
        changed.and_then(|json| crate::privacy::native_replacement(response_json, &json)).map_or(Outcome::Pass, Outcome::Replace)
    }

    pub fn commands(&self) -> Vec<CommandInfo> {
        self.plugins.iter().filter(|plugin| plugin.running()).flat_map(|plugin| plugin.subscriptions.borrow().commands.clone()).collect()
    }

    /// A message typed as `/name …`: the text the plugin with that command makes of it, if a running one has it.
    /// `where_json` is `{ channelId, guildId? }`.
    pub fn command_text(&mut self, text: &str, where_json: &str) -> Option<String> {
        let name = text.strip_prefix('/')?.split(char::is_whitespace).next()?;
        let index = self.wanting(|subscriptions| subscriptions.commands.iter().any(|command| command.name == name)).next()?;
        match self.dispatch(index, "commandText", (text, where_json))? {
            Reply::Text(text) => Some(text),
            Reply::Same | Reply::Drop | Reply::Retype(..) => None,
        }
    }

    /// The text to send, if the command returns any. The first running plugin with that command answers.
    pub fn run_command(&mut self, name: &str, args_json: &str, where_json: &str) -> Option<String> {
        let index = self.wanting(|subscriptions| subscriptions.commands.iter().any(|command| command.name == name)).next()?;
        match self.dispatch(index, "command", (name, args_json, where_json))? {
            Reply::Text(text) => Some(text),
            Reply::Same | Reply::Drop | Reply::Retype(..) => None,
        }
    }

    /// Running plugins, by id, whose subscriptions pass `filter`. By id rather than load order, so which plugin goes
    /// first doesn't depend on which were on when Discord started.
    fn wanting(&self, filter: impl Fn(&Subscriptions) -> bool) -> std::vec::IntoIter<usize> {
        let mut indexes: Vec<usize> =
            (0..self.plugins.len()).filter(|&index| self.plugins[index].running() && filter(&self.plugins[index].subscriptions.borrow())).collect();
        indexes.sort_by(|&a, &b| self.plugins[a].info.id.cmp(&self.plugins[b].info.id));
        indexes.into_iter()
    }

    /// One dispatcher call under the time budget; a failure is logged under the plugin and counts as no answer
    fn dispatch<A>(&self, index: usize, name: &str, args: A) -> Option<Reply>
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
    {
        self.dispatch_within(index, name, args, self.options.budget)
    }

    /// Like [`Self::dispatch`] with its own budget, since READY is megabytes and gets the start budget
    fn dispatch_within<A>(&self, index: usize, name: &str, args: A, budget: Duration) -> Option<Reply>
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
    {
        let plugin = &self.plugins[index];
        let vm = plugin.vm.as_ref()?;
        let answer = self.timed(&plugin.info.id, vm, budget, |vm| invoke(vm, |_, engine| reply(engine.get::<_, Function>(name)?.call(args)?)));
        match answer {
            Ok(reply) => Some(reply),
            Err(message) => {
                let message = if message == "null" && vm.at_memory_limit(self.options.memory_limit) { "out of memory".to_owned() } else { message };
                let error = self.plugin_error(&plugin.info.id, name, message);
                self.log_error(&plugin.info.id, &error.to_string());
                None
            }
        }
    }

    fn plugin_error(&self, id: &str, during: &str, message: String) -> Error {
        let budget = if matches!(during, "load" | "start" | "stop" | "setting") { self.options.start_budget } else { self.options.budget };
        Error::Plugin { plugin: id.into(), message: self.redact(id, self.explain(during, budget, message)) }
    }

    /// An error line for the plugin, its secret settings cut out
    fn log_error(&self, id: &str, message: &str) {
        self.host.log(id, Level::Error, &self.redact(id, message.to_owned()));
    }

    /// `text` without the values of the plugin's secret settings, which a thrown error can carry like any string
    fn redact(&self, id: &str, text: String) -> String {
        let Some(plugin) = self.plugins.iter().find(|plugin| plugin.info.id == id) else { return text };
        let Some(schema) = plugin.info.settings.as_object() else { return text };
        let saved: serde_json::Value =
            self.host.read(id, Area::Settings).and_then(|json| serde_json::from_str(json.trim_start_matches('\u{feff}')).ok()).unwrap_or_default();
        let mut out = text;
        for (key, setting) in schema {
            let password = setting.get("type").and_then(serde_json::Value::as_str) == Some("password");
            let secret = password || setting.get("secret") == Some(&serde_json::Value::Bool(true));
            if !secret {
                continue;
            }
            for value in [saved.get(key), setting.get("default")].into_iter().flatten().filter_map(serde_json::Value::as_str) {
                if !value.is_empty() && (password || value.len() >= 4) {
                    out = out.replace(value, "••••••");
                }
            }
        }
        out
    }

    fn explain(&self, during: &str, budget: Duration, message: String) -> String {
        if message.contains("interrupted") {
            format!("{during} took longer than {} ms and was stopped", budget.as_millis())
        } else if message.contains("out of memory") {
            format!("{during} ran out of memory, past its {} MB", self.options.memory_limit >> 20)
        } else {
            format!("{during}: {message}")
        }
    }

    /// Runs `f` with the plugin's interrupt armed for `budget`, then its promise jobs until then. Jobs still waiting at
    /// the deadline wait for its next call or the next turn.
    fn timed<R>(&self, id: &str, vm: &Vm, budget: Duration, f: impl FnOnce(&Vm) -> R) -> R {
        let started = Instant::now();
        let deadline = started + budget;
        vm.deadline.set(Some(deadline));
        vm.fetch_sync_left.set(MAX_FETCH_SYNC_PER_TURN);
        vm.media_budget.borrow_mut().begin_turn();
        let out = f(vm);
        while vm.runtime.is_job_pending() && Instant::now() <= deadline {
            // A job started in time gets at least the hook budget. Cut short, it would reject its promise without a word.
            let began = Instant::now();
            let allowed = deadline.max(began + self.options.budget) - began;
            vm.deadline.set(Some(began + allowed));
            if let Err(error) = vm.runtime.execute_pending_job() {
                let mut message =
                    error.0.with(|ctx| Err::<(), _>(rquickjs::Error::Exception).catch(&ctx).err().map(|caught| caught.to_string())).unwrap_or_default();
                if message == "null" && vm.at_memory_limit(self.options.memory_limit) {
                    message = "out of memory".to_owned();
                }
                self.log_error(id, &self.explain("a promise job", allowed, message));
            }
        }
        vm.deadline.set(None);
        vm.busy.set(vm.busy.get() + started.elapsed());
        if !vm.null_errors.borrow().is_empty() {
            let oom = vm.at_memory_limit(self.options.memory_limit);
            for during in vm.null_errors.borrow_mut().drain(..) {
                let message = if oom { "out of memory".to_owned() } else { "null".to_owned() };
                self.log_error(id, &self.explain(&during, budget, message));
            }
        }
        out
    }

    fn index(&self, id: &str) -> Result<usize, Error> {
        self.plugins.iter().position(|plugin| plugin.info.id == id).ok_or_else(|| Error::UnknownPlugin(id.into()))
    }

    /// The `__native` object the prelude takes for this plugin. What needs a permission is checked here, where plugin
    /// code can't reach.
    #[allow(clippy::too_many_arguments)]
    fn bridge<'js>(
        &self,
        ctx: &Ctx<'js>,
        id: &str,
        subscriptions: &Rc<RefCell<Subscriptions>>,
        granted: &[Permission],
        deadline: &Rc<Cell<Option<Instant>>>,
        fetch_sync_left: &Rc<Cell<u32>>,
        media_budget: &Rc<RefCell<crate::media::Budget>>,
        null_errors: &Rc<RefCell<Vec<String>>>,
        live: bool,
        editing_settings: bool,
    ) -> Result<(), Error> {
        let native = Object::new(ctx.clone())?;
        let granted: Rc<[Permission]> = granted.into();

        crate::media::register(ctx, &native, media_budget, deadline, live)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "log",
            Function::new(ctx.clone(), move |level: String, message: String| {
                if live {
                    host.log(&plugin, Level::parse(&level), &message);
                }
            })?,
        )?;

        let null_errors = null_errors.clone();
        native.set("nullError", Function::new(ctx.clone(), move |during: String| null_errors.borrow_mut().push(during))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "read",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, area: String| -> rquickjs::Result<Option<String>> {
                if !live {
                    return Ok(None);
                }
                let Some(area) = Area::parse(&area) else { return Ok(None) };
                host.try_read(&plugin, area).map_err(|error| Exception::throw_message(&ctx, &format!("couldn't read {area:?}: {error}")))
            })?,
        )?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "write",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, area: String, json: String| -> rquickjs::Result<()> {
                if !live && !(editing_settings && area == "settings") {
                    return Ok(());
                }
                if json.len() > MAX_STORED {
                    return Err(Exception::throw_range(&ctx, &format!("a plugin keeps at most {} MB in its storage and settings", MAX_STORED >> 20)));
                }
                if let Some(area) = Area::parse(&area) {
                    host.try_write(&plugin, area, &json).map_err(|error| Exception::throw_message(&ctx, &format!("couldn't save {area:?}: {error}")))?;
                }
                Ok(())
            })?,
        )?;

        let host = self.host.clone();
        native.set("me", Function::new(ctx.clone(), move || live.then(|| host.me()).flatten().and_then(|json| crate::privacy::public_user(&json)))?)?;
        let (state, allowed) = (self.state.clone(), granted.clone());
        native.set(
            "stateGet",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, kind: String, key: String| -> rquickjs::Result<Option<String>> {
                check(&ctx, &allowed, Permission::State, "state.get")?;
                state.borrow().get(&kind, &key).map_err(|error| Exception::throw_type(&ctx, error))
            })?,
        )?;
        let (state, allowed) = (self.state.clone(), granted.clone());
        native.set(
            "stateList",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, kind: String, options: String| -> rquickjs::Result<String> {
                check(&ctx, &allowed, Permission::State, "state.list")?;
                state.borrow().list(&kind, &options).map_err(|error| Exception::throw_type(&ctx, error))
            })?,
        )?;
        let (state, allowed) = (self.state.clone(), granted.clone());
        native.set(
            "stateInfo",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>| -> rquickjs::Result<String> {
                check(&ctx, &allowed, Permission::State, "state.info")?;
                Ok(state.borrow().info())
            })?,
        )?;
        native.set("platform", Function::new(ctx.clone(), platform)?)?;
        native.set("version", Function::new(ctx.clone(), || ENDCORD_VERSION)?)?;
        let host = self.host.clone();
        native.set("language", Function::new(ctx.clone(), move || host.language())?)?;

        let allowed = granted.clone();
        native.set("uiCheck", Function::new(ctx.clone(), move |ctx: Ctx<'js>, api: String| check(&ctx, &allowed, Permission::UiActions, &api))?)?;
        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "toast",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, text: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::UiActions, "ui.toast")?;
                if live {
                    host.toast(&plugin, &text);
                }
                Ok(())
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "api",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, request_id: u32, json: String| -> rquickjs::Result<Option<String>> {
                check(&ctx, &allowed, Permission::DiscordApi, "discord.request")?;
                let request: ApiRequest = serde_json::from_str(&json).map_err(|error| Exception::throw_type(&ctx, &format!("discord.request: {error}")))?;
                request.validate_profiles_route().map_err(|message| Exception::throw_message(&ctx, message))?;
                if host.api_async(&plugin, request_id, &request) {
                    return Ok(None);
                }
                let mut response = host.api(&plugin, &request).map_err(|message| Exception::throw_message(&ctx, &message))?;
                crate::privacy::sanitize(&mut response.body);
                serde_json::to_string(&response).map(Some).map_err(|error| Exception::throw_message(&ctx, &error.to_string()))
            })?,
        )?;
        native.set("apiId", Function::new(ctx.clone(), || NEXT_API.fetch_add(1, Ordering::Relaxed))?)?;

        let (watched, wants, allowed) = (subscriptions.clone(), self.wants.clone(), granted.clone());
        native.set(
            "subscribe",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, kind: String, name: String| -> rquickjs::Result<()> {
                let (permission, api) = match kind.as_str() {
                    "on" => (Permission::GatewayRead, "gateway.on"),
                    "intercept" if name.starts_with("@send:") => (Permission::GatewayWrite, "gateway.onSend"),
                    "intercept" => (Permission::GatewayWrite, "gateway.intercept"),
                    "response" => (Permission::Requests, "http.onResponse"),
                    _ => (Permission::Requests, "http.onRequest"),
                };
                check(&ctx, &allowed, permission, api)?;
                wants.add(&kind, &name);
                let mut subscriptions = watched.borrow_mut();
                match kind.as_str() {
                    "intercept" => _ = subscriptions.intercept.insert(name),
                    "on" => _ = subscriptions.on.insert(name),
                    "request" => subscriptions.request = true,
                    "response" => subscriptions.response = true,
                    "slow" => subscriptions.slow = true,
                    _ => {}
                }
                Ok(())
            })?,
        )?;

        let (watched, plugin, allowed) = (subscriptions.clone(), id.to_owned(), granted.clone());
        native.set(
            "command",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, json: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::UiActions, "commands.register")?;
                if let Ok(mut command) = serde_json::from_str::<CommandInfo>(&json) {
                    command.plugin = plugin.clone();
                    watched.borrow_mut().commands.push(command);
                }
                Ok(())
            })?,
        )?;

        let watched = subscriptions.clone();
        native.set("uncommand", Function::new(ctx.clone(), move |name: String| watched.borrow_mut().commands.retain(|command| command.name != name))?)?;

        let (timers, plugin) = (self.timers.clone(), id.to_owned());
        native.set(
            "timer",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, timer: u32, delay: f64| -> rquickjs::Result<()> {
                let mut timers = timers.borrow_mut();
                if timers.iter().filter(|waiting| waiting.plugin == plugin).count() >= MAX_TIMERS {
                    return Err(Exception::throw_range(&ctx, "too many timers are waiting"));
                }
                let delay = if delay.is_finite() { delay.clamp(0.0, 1e9) } else { 0.0 };
                timers.push(Timer { plugin: plugin.clone(), id: timer, due: Instant::now() + Duration::from_secs_f64(delay / 1000.0) });
                Ok(())
            })?,
        )?;

        let (timers, plugin) = (self.timers.clone(), id.to_owned());
        native.set(
            "untimer",
            Function::new(ctx.clone(), move |timer: u32| timers.borrow_mut().retain(|waiting| waiting.plugin != plugin || waiting.id != timer))?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "pet",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, json: String| {
                check(&ctx, &allowed, Permission::UiActions, "ui.pet")?;
                Ok::<_, rquickjs::Error>(host.pet(&plugin, &json))
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "copy",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, text: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::Clipboard, "ui.copy")?;
                host.copy(&plugin, &text);
                Ok(())
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "open",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::Open, "ui.open")?;
                host.open(&plugin, &url);
                Ok(())
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "sound",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: String, volume: f64| -> rquickjs::Result<bool> {
                check(&ctx, &allowed, Permission::Net, "ui.playSound")?;
                check(&ctx, &allowed, Permission::UiActions, "ui.playSound")?;
                Ok(host.play_sound(&plugin, &url, volume))
            })?,
        )?;

        let host = self.host.clone();
        native.set("currentChannel", Function::new(ctx.clone(), move || live.then(|| host.current_channel()).flatten())?)?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "fetch",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, request: u32, json: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::Net, "net.fetch")?;
                host.fetch(&plugin, request, &json);
                Ok(())
            })?,
        )?;
        // Numbers unique across every plugin and every load, so an answer to a request made before a reload never
        // resolves one made after it
        native.set("fetchId", Function::new(ctx.clone(), || NEXT_FETCH.fetch_add(1, Ordering::Relaxed))?)?;

        let (host, plugin, deadline, fetch_sync_left, allowed) = (self.host.clone(), id.to_owned(), deadline.clone(), fetch_sync_left.clone(), granted.clone());
        native.set(
            "fetchNow",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, json: String| -> rquickjs::Result<String> {
                check(&ctx, &allowed, Permission::Net, "net.fetchSync")?;
                let left = fetch_sync_left.get();
                if left == 0 {
                    return Err(Exception::throw_range(&ctx, "net.fetchSync call limit reached for this turn"));
                }
                fetch_sync_left.set(left - 1);
                // Waiting for the answer doesn't count against the plugin's budget, up to a cap per call
                let asked = Instant::now();
                let answer = host.fetch_now(&plugin, &json);
                if let Some(until) = deadline.get() {
                    deadline.set(Some(until + asked.elapsed().min(MAX_FETCH_SYNC_EXTEND)));
                }
                Ok(answer)
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "title",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, title: String| -> rquickjs::Result<()> {
                check(&ctx, &allowed, Permission::UiActions, "ui.setTitle")?;
                if live {
                    host.title(&plugin, &title);
                }
                Ok(())
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "blockKey",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, key: String, on: bool| {
                check(&ctx, &allowed, Permission::UiActions, "ui.blockKey")?;
                Ok::<_, rquickjs::Error>(live && host.block_key(&plugin, &key, on))
            })?,
        )?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        let menu_sequence = self.menu_sequence.clone();
        native.set(
            "menuItem",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, label: String, channel_json: String| -> rquickjs::Result<Option<String>> {
                check(&ctx, &allowed, Permission::UiActions, "ui.contextMenu")?;
                Ok((|| {
                    if !live {
                        return None;
                    }
                    let channels: Vec<String> = serde_json::from_str(&channel_json).ok()?;
                    if channels.len() > 128 {
                        return None;
                    }
                    let channels: Vec<u64> = channels.iter().map(|id| id.parse::<u64>().ok().filter(|&n| n != 0)).collect::<Option<_>>()?;
                    let sequence = menu_sequence.get();
                    menu_sequence.set(sequence.checked_add(1)?);
                    let key = format!("menu:{sequence:x}");
                    host.message_menu_item(&plugin, &key, &label, &channels).then_some(key)
                })())
            })?,
        )?;
        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "unmenuItem",
            Function::new(ctx.clone(), move |key: String| {
                if live {
                    host.unmessage_menu_item(&plugin, &key);
                }
            })?,
        )?;

        if id == "message-logger" {
            let host = self.host.clone();
            native.set(
                "historyState",
                Function::new(ctx.clone(), move |id: String, channel: String, gone: bool, edited: bool| {
                    if live {
                        host.history_state(&id, &channel, gone, edited);
                    }
                })?,
            )?;
            let host = self.host.clone();
            native.set("markDeleted", Function::new(ctx.clone(), move |id: String, on: bool| live && host.mark_deleted(&id, on))?)?;
            let host = self.host.clone();
            native.set(
                "changeLoggedMessage",
                Function::new(ctx.clone(), move |delete: bool, json: String| live.then(|| host.change_logged_message(delete, &json)).flatten())?,
            )?;
        }

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted.clone());
        native.set(
            "override",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, user: String, fields: String| -> rquickjs::Result<u32> {
                check(&ctx, &allowed, Permission::Users, "ui.overrideUser")?;
                Ok(host.override_user(&plugin, &user, &fields))
            })?,
        )?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unoverride", Function::new(ctx.clone(), move |handle: u32| host.unoverride(&plugin, handle))?)?;

        let (host, plugin, allowed) = (self.host.clone(), id.to_owned(), granted);
        native.set(
            "image",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, url: String| -> rquickjs::Result<Option<String>> {
                check(&ctx, &allowed, Permission::Users, "ui.image")?;
                Ok(host.image(&plugin, &url))
            })?,
        )?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unimage", Function::new(ctx.clone(), move || host.unimage(&plugin))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unpet", Function::new(ctx.clone(), move |pet: u32| host.unpet(&plugin, pet))?)?;

        ctx.globals().set("__native", native)?;
        Ok(())
    }
}

/// Throws unless the plugin declared `permission`
fn check(ctx: &Ctx<'_>, granted: &[Permission], permission: Permission, api: &str) -> rquickjs::Result<()> {
    if granted.contains(&permission) || (matches!(permission, Permission::GatewayRead | Permission::GatewayWrite) && granted.contains(&Permission::Gateway)) {
        return Ok(());
    }
    Err(Exception::throw_message(ctx, &format!("{api} needs \"{}\" in the plugin's permissions", permission.name())))
}
