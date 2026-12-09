//! The plugin engine. Single-threaded like QuickJS itself; `EngineThread` runs one off the client's threads.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Module, Object, Runtime, Value};
use serde::{Deserialize, Serialize};

use crate::host::{ApiRequest, Area, Host, Level};

const PRELUDE: &str = include_str!("prelude.js");
/// URL, URLSearchParams, atob and btoa, which QuickJS doesn't have and Endcord's plugins use
const WEB: &str = include_str!("web.js");

#[derive(Debug, Clone)]
pub struct Options {
    /// Per plugin, per hook call
    pub budget: Duration,
    /// Loading, starting and stopping a plugin
    pub start_budget: Duration,
    /// For the whole runtime, all plugins together
    pub memory_limit: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { budget: Duration::from_millis(50), start_budget: Duration::from_secs(1), memory_limit: 64 << 20 }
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
    /// Turning it on or off shows fully only after Discord restarts
    #[serde(default, rename = "restartNeeded")]
    pub restart_needed: bool,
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
        self.events.read().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(name)
    }

    /// Whether some plugin intercepts `name`; an event only listened to can't change, so nobody needs to wait for it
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
    context: Context,
    running: bool,
    subscriptions: Rc<RefCell<Subscriptions>>,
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

/// A reply that goes back into Discord's traffic (an event, a request, a response) must be JSON: anything else
/// (`undefined` from a payload that wasn't one) would reach Discord as a broken frame. Such a reply counts as no change.
fn json_only(reply: Option<Reply>) -> Option<Reply> {
    let json = |text: &str| serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok();
    match reply {
        Some(Reply::Text(text)) if !json(&text) => Some(Reply::Same),
        Some(Reply::Retype(_, payload)) if !json(&payload) => Some(Reply::Same),
        other => other,
    }
}

/// Calls into the context's `__endcord` dispatchers; a JS exception comes back as its message and stack
fn invoke<R>(context: &Context, f: impl for<'js> FnOnce(&Ctx<'js>, Object<'js>) -> rquickjs::Result<R>) -> Result<R, String> {
    context.with(|ctx| {
        let run = || -> rquickjs::Result<R> {
            let engine: Object = ctx.globals().get("__endcord")?;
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

/// The most timers one plugin may have waiting at once; past it, its `setTimeout` throws. Per plugin, so one plugin's
/// timers never leave another without any
const MAX_TIMERS: usize = 4096;

/// The next `net.fetch` number, across every plugin and every load
static NEXT_FETCH: AtomicU32 = AtomicU32::new(1);

pub struct Engine {
    runtime: Runtime,
    host: Arc<dyn Host>,
    options: Options,
    deadline: Rc<Cell<Option<Instant>>>,
    plugins: Vec<Plugin>,
    wants: Arc<Wants>,
    timers: Rc<RefCell<Vec<Timer>>>,
}

impl Engine {
    pub fn new(host: Arc<dyn Host>, options: Options) -> Result<Self, Error> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(options.memory_limit);
        runtime.set_max_stack_size(512 << 10);
        let deadline: Rc<Cell<Option<Instant>>> = Rc::default();
        let watch = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || watch.get().is_some_and(|at| Instant::now() > at))));
        Ok(Self { runtime, host, options, deadline, plugins: Vec::new(), wants: Arc::default(), timers: Rc::default() })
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
                && self.plugins[index].running
            {
                self.dispatch(index, "timer", (timer.id,));
            }
        }
    }

    /// The answer to a plugin's `net.fetch` number `request`: a status and body, or what went wrong
    pub fn fetched(&mut self, id: &str, request: u32, status: u16, body: &str, error: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running
        {
            self.dispatch(index, "fetched", (request, status, body, error));
        }
    }

    /// One of the plugin's own buttons was pressed
    pub fn action(&mut self, id: &str, key: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running
        {
            self.dispatch(index, "action", (key,));
        }
    }

    /// Hands one plugin an event only its own listeners see: READY again for a plugin started after it came
    pub fn replay(&mut self, id: &str, event: &str, payload: &str) {
        if let Ok(index) = self.index(id)
            && self.plugins[index].running
            && self.plugins[index].subscriptions.borrow().on.contains(event)
        {
            self.dispatch_within(index, "observe", (event, payload), self.budget_for(event));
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
        for plugin in self.plugins.iter().filter(|plugin| plugin.running) {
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
        // A slow request handler that stopped no longer makes every message wait the longer while
        self.wants.slow.store(slow, Ordering::Relaxed);
    }

    pub fn plugins(&self) -> Vec<(PluginInfo, bool)> {
        self.plugins.iter().map(|plugin| (plugin.info.clone(), plugin.running)).collect()
    }

    /// Evaluates the plugin's module and reads its definition. It doesn't start yet.
    pub fn load(&mut self, id: &str, source: &str) -> Result<PluginInfo, Error> {
        if self.plugins.iter().any(|plugin| plugin.info.id == id) {
            return Err(Error::AlreadyLoaded(id.into()));
        }
        let subscriptions: Rc<RefCell<Subscriptions>> = Rc::default();
        let context = Context::full(&self.runtime)?;
        context.with(|ctx| {
            self.bridge(&ctx, id, &subscriptions)?;
            ctx.eval::<(), _>(WEB).catch(&ctx).map_err(|error| Error::Engine(format!("web: {error}")))?;
            ctx.eval::<(), _>(PRELUDE).catch(&ctx).map_err(|error| Error::Engine(format!("prelude: {error}")))
        })?;

        let saved = self.host.read(id, Area::Settings);
        let meta = self.timed(self.options.start_budget, || {
            invoke(&context, |ctx, engine| {
                let (module, promise) = Module::declare(ctx.clone(), id, source)?.eval()?;
                promise.finish::<()>()?;
                let exported: Value = module.get("default")?;
                engine.get::<_, Function>("register")?.call::<_, String>((exported, saved))
            })
        });
        let meta = meta.map_err(|message| self.plugin_error(id, "load", message))?;
        let mut info: PluginInfo = serde_json::from_str(&meta).map_err(|error| Error::Engine(format!("{id}'s definition: {error}")))?;
        info.id = id.into();
        self.plugins.push(Plugin { info: info.clone(), context, running: false, subscriptions });
        Ok(info)
    }

    pub fn start(&mut self, id: &str) -> Result<(), Error> {
        let index = self.index(id)?;
        if self.plugins[index].running {
            return Ok(());
        }
        let context = self.plugins[index].context.clone();
        let started = self.timed(self.options.start_budget, || invoke(&context, |_, engine| engine.get::<_, Function>("start")?.call::<_, ()>((id,))));
        self.plugins[index].running = true;
        if let Err(message) = started {
            // Whatever it registered before failing goes away again
            let _ = self.stop(id);
            return Err(self.plugin_error(id, "start", message));
        }
        Ok(())
    }

    /// Calls the plugin's stop() and removes everything it registered, even if stop() throws or runs past its budget:
    /// that is a call of its own, since running out of time ends a call without its `finally`
    pub fn stop(&mut self, id: &str) -> Result<(), Error> {
        let index = self.index(id)?;
        if !self.plugins[index].running {
            return Ok(());
        }
        let context = self.plugins[index].context.clone();
        let stopped = self.timed(self.options.start_budget, || invoke(&context, |_, engine| engine.get::<_, Function>("stop")?.call::<_, ()>(())));
        let released = self.timed(self.options.start_budget, || invoke(&context, |_, engine| engine.get::<_, Function>("release")?.call::<_, ()>(())));
        if let Err(message) = released {
            self.host.log(id, Level::Error, &format!("what it registered couldn't all be released: {message}"));
        }
        let plugin = &mut self.plugins[index];
        plugin.running = false;
        *plugin.subscriptions.borrow_mut() = Subscriptions::default();
        self.timers.borrow_mut().retain(|timer| timer.plugin != id);
        self.refresh_wants();
        stopped.map_err(|message| self.plugin_error(id, "stop", message))
    }

    pub fn unload(&mut self, id: &str) -> Result<(), Error> {
        let stopped = self.stop(id);
        let index = self.index(id)?;
        self.plugins.remove(index);
        self.runtime.run_gc();
        stopped
    }

    pub fn set_setting(&mut self, id: &str, key: &str, value_json: &str) -> Result<(), Error> {
        let context = self.plugins[self.index(id)?].context.clone();
        let set = self.timed(self.options.budget, || invoke(&context, |_, engine| engine.get::<_, Function>("setSetting")?.call::<_, ()>((key, value_json))));
        set.map_err(|message| Error::Plugin { plugin: id.into(), message })
    }

    /// Runs a gateway event through every intercept, then every listener. A retype ends the intercepts, like a drop,
    /// and the new event's listeners see it.
    pub fn gateway(&mut self, event: &str, payload: &str) -> Outcome {
        let mut changed: Option<String> = None;
        let budget = self.budget_for(event);
        for index in self.wanting(|subscriptions| subscriptions.intercept.contains(event)) {
            let data = changed.as_deref().unwrap_or(payload);
            match json_only(self.dispatch_within(index, "intercept", (event, data), budget)) {
                Some(Reply::Drop) => return Outcome::Drop,
                Some(Reply::Text(json)) => changed = Some(json),
                Some(Reply::Retype(new_event, json)) => {
                    self.observe(&new_event, &json);
                    return Outcome::Retype { event: new_event, payload: json };
                }
                Some(Reply::Same) | None => {}
            }
        }
        self.observe(event, changed.as_deref().unwrap_or(payload));
        changed.map_or(Outcome::Pass, Outcome::Replace)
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
        let mut changed: Option<String> = None;
        for index in self.wanting(|subscriptions| subscriptions.request) {
            let data = changed.as_deref().unwrap_or(request_json);
            match json_only(self.dispatch(index, "request", (data,))) {
                Some(Reply::Drop) => return Outcome::Drop,
                Some(Reply::Text(json)) => changed = Some(json),
                Some(Reply::Same | Reply::Retype(..)) | None => {}
            }
        }
        changed.map_or(Outcome::Pass, Outcome::Replace)
    }

    /// `response_json` is `{ status, body, request: { method, path } }`. Never Drop.
    pub fn response(&mut self, response_json: &str) -> Outcome {
        let mut changed: Option<String> = None;
        for index in self.wanting(|subscriptions| subscriptions.response) {
            let data = changed.as_deref().unwrap_or(response_json);
            if let Some(Reply::Text(json)) = json_only(self.dispatch(index, "response", (data,))) {
                changed = Some(json);
            }
        }
        changed.map_or(Outcome::Pass, Outcome::Replace)
    }

    pub fn commands(&self) -> Vec<CommandInfo> {
        self.plugins.iter().filter(|plugin| plugin.running).flat_map(|plugin| plugin.subscriptions.borrow().commands.clone()).collect()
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

    /// Running plugins, in load order, whose subscriptions pass `filter`
    fn wanting(&self, filter: impl Fn(&Subscriptions) -> bool) -> std::vec::IntoIter<usize> {
        let indexes: Vec<usize> =
            (0..self.plugins.len()).filter(|&index| self.plugins[index].running && filter(&self.plugins[index].subscriptions.borrow())).collect();
        indexes.into_iter()
    }

    /// One dispatcher call under the time budget; a failure is logged under the plugin and counts as no answer
    fn dispatch<A>(&self, index: usize, name: &str, args: A) -> Option<Reply>
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
    {
        self.dispatch_within(index, name, args, self.options.budget)
    }

    /// As [`Self::dispatch`], with its own budget: READY is megabytes, and gets the start budget to be read in
    fn dispatch_within<A>(&self, index: usize, name: &str, args: A, budget: Duration) -> Option<Reply>
    where
        A: for<'js> rquickjs::function::IntoArgs<'js>,
    {
        let plugin = &self.plugins[index];
        let answer = self.timed(budget, || invoke(&plugin.context, |_, engine| reply(engine.get::<_, Function>(name)?.call(args)?)));
        match answer {
            Ok(reply) => Some(reply),
            Err(message) => {
                let error = self.plugin_error(&plugin.info.id, name, message);
                self.host.log(&plugin.info.id, Level::Error, &error.to_string());
                None
            }
        }
    }

    fn plugin_error(&self, id: &str, during: &str, message: String) -> Error {
        let message = if message.contains("interrupted") {
            let budget = if matches!(during, "load" | "start" | "stop") { self.options.start_budget } else { self.options.budget };
            format!("{during} took longer than {} ms and was stopped", budget.as_millis())
        } else {
            format!("{during}: {message}")
        };
        Error::Plugin { plugin: id.into(), message }
    }

    /// Runs `f` and the promise jobs it queued, with the interrupt armed for `budget`
    fn timed<R>(&self, budget: Duration, f: impl FnOnce() -> R) -> R {
        let deadline = Instant::now() + budget;
        self.deadline.set(Some(deadline));
        let out = f();
        while self.runtime.is_job_pending() && Instant::now() <= deadline {
            if let Err(error) = self.runtime.execute_pending_job() {
                self.host.log("runtime", Level::Error, &format!("a promise job failed: {error:?}"));
            }
        }
        self.deadline.set(None);
        out
    }

    fn index(&self, id: &str) -> Result<usize, Error> {
        self.plugins.iter().position(|plugin| plugin.info.id == id).ok_or_else(|| Error::UnknownPlugin(id.into()))
    }

    /// The `__native` object the prelude takes for this plugin
    fn bridge<'js>(&self, ctx: &Ctx<'js>, id: &str, subscriptions: &Rc<RefCell<Subscriptions>>) -> Result<(), Error> {
        let native = Object::new(ctx.clone())?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("log", Function::new(ctx.clone(), move |level: String, message: String| host.log(&plugin, Level::parse(&level), &message))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("read", Function::new(ctx.clone(), move |area: String| Area::parse(&area).and_then(|area| host.read(&plugin, area)))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "write",
            Function::new(ctx.clone(), move |area: String, json: String| {
                if let Some(area) = Area::parse(&area) {
                    host.write(&plugin, area, &json);
                }
            })?,
        )?;

        let host = self.host.clone();
        native.set("me", Function::new(ctx.clone(), move || host.me())?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("toast", Function::new(ctx.clone(), move |text: String| host.toast(&plugin, &text))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set(
            "api",
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, json: String| -> rquickjs::Result<String> {
                let request: ApiRequest = serde_json::from_str(&json).map_err(|error| Exception::throw_type(&ctx, &format!("discord.request: {error}")))?;
                let response = host.api(&plugin, &request).map_err(|message| Exception::throw_message(&ctx, &message))?;
                serde_json::to_string(&response).map_err(|error| Exception::throw_message(&ctx, &error.to_string()))
            })?,
        )?;

        let (watched, wants) = (subscriptions.clone(), self.wants.clone());
        native.set(
            "subscribe",
            Function::new(ctx.clone(), move |kind: String, name: String| {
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
            })?,
        )?;

        let (watched, plugin) = (subscriptions.clone(), id.to_owned());
        native.set(
            "command",
            Function::new(ctx.clone(), move |json: String| {
                if let Ok(mut command) = serde_json::from_str::<CommandInfo>(&json) {
                    command.plugin = plugin.clone();
                    watched.borrow_mut().commands.push(command);
                }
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

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("pet", Function::new(ctx.clone(), move |json: String| host.pet(&plugin, &json))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("copy", Function::new(ctx.clone(), move |text: String| host.copy(&plugin, &text))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("open", Function::new(ctx.clone(), move |url: String| host.open(&plugin, &url))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("sound", Function::new(ctx.clone(), move |url: String, volume: f64| host.play_sound(&plugin, &url, volume))?)?;

        let host = self.host.clone();
        native.set("currentChannel", Function::new(ctx.clone(), move || host.current_channel())?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("fetch", Function::new(ctx.clone(), move |request: u32, json: String| host.fetch(&plugin, request, &json))?)?;
        // Numbers unique across every plugin and every load, so an answer to a request made before a reload never
        // resolves one made after it
        native.set("fetchId", Function::new(ctx.clone(), || NEXT_FETCH.fetch_add(1, Ordering::Relaxed))?)?;

        let (host, plugin, deadline) = (self.host.clone(), id.to_owned(), self.deadline.clone());
        native.set(
            "fetchNow",
            Function::new(ctx.clone(), move |json: String| {
                // Waiting for the answer isn't the plugin's own time: its budget moves on by as long
                let asked = Instant::now();
                let answer = host.fetch_now(&plugin, &json);
                if let Some(until) = deadline.get() {
                    deadline.set(Some(until + asked.elapsed()));
                }
                answer
            })?,
        )?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("title", Function::new(ctx.clone(), move |title: String| host.title(&plugin, &title))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("blockKey", Function::new(ctx.clone(), move |key: String, on: bool| host.block_key(&plugin, &key, on))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("override", Function::new(ctx.clone(), move |user: String, fields: String| host.override_user(&plugin, &user, &fields))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unoverride", Function::new(ctx.clone(), move |handle: u32| host.unoverride(&plugin, handle))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("image", Function::new(ctx.clone(), move |url: String| host.image(&plugin, &url))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unimage", Function::new(ctx.clone(), move || host.unimage(&plugin))?)?;

        let (host, plugin) = (self.host.clone(), id.to_owned());
        native.set("unpet", Function::new(ctx.clone(), move |pet: u32| host.unpet(&plugin, pet))?)?;

        ctx.globals().set("__native", native)?;
        Ok(())
    }
}
