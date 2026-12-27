// Runs in every plugin's context before its module. `__native` is the engine's bridge for this plugin only. It's taken
// off the global object here so plugins reach the client only through `ctx`.
(() => {
    "use strict";
    const native = globalThis.__native;
    delete globalThis.__native;

    const describe = value => {
        if (typeof value === "string") return value;
        if (value instanceof Error) return `${value.name}: ${value.message}${value.stack ? `\n${value.stack}` : ""}`;
        try {
            return JSON.stringify(value) ?? String(value);
        } catch {
            return String(value);
        }
    };
    // A secret setting's value never reaches the log, even when the plugin logs it
    const redact = line => {
        let out = line;
        for (const [key, setting] of Object.entries(schema)) {
            const secret = values[key];
            if ((setting?.secret === true || setting?.type === "password") && typeof secret === "string" && secret.length) {
                const escaped = JSON.stringify(secret).slice(1, -1);
                if (escaped !== secret) out = out.split(escaped).join("••••••");
                out = out.split(secret).join("••••••");
            }
        }
        return out;
    };
    const text = parts => redact(parts.map(describe).join(" "));
    const log = Object.freeze({
        info: (...values) => native.log("info", text(values)),
        warn: (...values) => native.log("warn", text(values)),
        error: (...values) => native.log("error", text(values))
    });
    const report = (where, error) => {
        // QuickJS throws null when OOM prevents allocating InternalError itself
        if (error === null) return native.nullError(where);
        log.error(`${where}: ${describe(error)}`);
    };

    globalThis.console = Object.freeze({ log: log.info, info: log.info, debug: log.info, warn: log.warn, error: log.error });
    globalThis.definePlugin = definition => definition;

    // As in permission.rs. The engine enforces them; this only names a mistake early.
    const PERMISSIONS = ["gateway", "gateway-read", "gateway-write", "ui-actions", "state", "requests", "discord-api", "net", "users", "clipboard", "open"];

    // What ctx.gateway.retype returns. Only the prelude can make one, so a plugin can't forge the marker.
    const retyped = new WeakSet();
    const RETYPE = "\u0001";

    let definition = null;
    let schema = {};
    let values = {};
    // Set while the plugin runs. stop() drops it, and with it every registration.
    let hooks = null;
    let stored = null;
    // Whether this plugin set the window's title, so stopping puts Discord's back
    let titled = false;
    // net.fetch and discord.request promises waiting for their answer, by number
    const fetching = new Map();
    const asking = new Map();

    const valid = (setting, value) => {
        switch (setting.type) {
            case "boolean": return typeof value === "boolean";
            case "number":
                return typeof value === "number" && Number.isFinite(value)
                    && (setting.min === undefined || value >= setting.min) && (setting.max === undefined || value <= setting.max);
            case "select": return (setting.options ?? []).some(option => option.value === value);
            case "color": return typeof value === "string" && /^(#?[0-9a-fA-F]{6})?$/.test(value.trim());
            case "multiline":
                return typeof value === "string" && value.length <= 4000 && [...value].length <= 2000
                    && value.split("\n").length <= 20 && !/[\u0000-\u0009\u000b-\u001f\u007f-\u009f]/.test(value);
            case "password":
                return typeof value === "string" && value.length <= 4000 && [...value].length <= 2000
                    && !/[\u0000-\u001f\u007f-\u009f]/.test(value);
            default: return typeof value === "string";
        }
    };

    // "/channels/:id/messages" (":x" is one non-empty segment), "/guilds/*" (anything after), or a RegExp
    function matcher(route) {
        const spec = typeof route === "string" || route instanceof RegExp ? { path: route } : route ?? {};
        const method = spec.method ? String(spec.method).toUpperCase() : null;
        let test;
        if (spec.path instanceof RegExp) {
            test = path => spec.path.test(path);
        } else {
            const want = String(spec.path ?? "").split("/");
            test = path => {
                const got = path.split("/");
                for (let i = 0; i < want.length; i++) {
                    if (want[i] === "*") return true;
                    if (i >= got.length) return false;
                    if (want[i].startsWith(":") ? !got[i] : want[i] !== got[i]) return false;
                }
                return got.length === want.length;
            };
        }
        return (requestMethod, path) => (!method || method === requestMethod) && test(path);
    }

    function running(what) {
        if (!hooks) throw new Error(`${what} only works while the plugin runs`);
        return hooks;
    }
    function add(list, item) {
        list.push(item);
        return () => {
            const at = list.indexOf(item);
            if (at >= 0) list.splice(at, 1);
        };
    }
    function addTo(map, key, item) {
        if (!map.has(key)) map.set(key, []);
        return add(map.get(key), item);
    }

    // setTimeout and setInterval, while the plugin runs: the callbacks stay here, the engine says when one is due
    let nextTimer = 0;
    const later = (callback, delay, args, repeat) => {
        const timers = running(repeat ? "setInterval" : "setTimeout").timers;
        if (typeof callback !== "function") throw new TypeError("a timer needs a function");
        const wait = Math.max(0, Number(delay) || 0);
        const id = ++nextTimer;
        native.timer(id, repeat ? Math.max(wait, 10) : wait);
        timers.set(id, { callback, args, every: repeat ? Math.max(wait, 10) : null });
        return id;
    };
    const cancel = id => {
        if (hooks?.timers.delete(id)) native.untimer(id);
    };
    globalThis.setTimeout = (callback, delay, ...args) => later(callback, delay, args, false);
    globalThis.setInterval = (callback, delay, ...args) => later(callback, delay, args, true);
    globalThis.clearTimeout = cancel;
    globalThis.clearInterval = cancel;

    const store = () => (stored ??= JSON.parse(native.read("data") ?? "{}"));
    const save = () => native.write("data", JSON.stringify(stored));

    function registerMenu(item, handler) {
        const hooked = running("ui.contextMenu");
        if (typeof handler !== "function") throw new TypeError("ui.contextMenu needs a handler");
        const label = String(item?.label ?? "").trim();
        if (!label) throw new TypeError("ui.contextMenu needs a label");
        const scope = item?.channels;
        if (scope !== undefined && (!Array.isArray(scope) || !scope.length || scope.length > 128
            || scope.some(id => typeof id !== "string" || !/^[1-9]\d{0,19}$/.test(id)))) {
            throw new TypeError("ui.contextMenu channels must be a non-empty list of channel IDs");
        }
        const channels = [...new Set(scope ?? [])];
        const key = native.menuItem(label, JSON.stringify(channels));
        if (!key) return null;
        const callback = target => {
            if (!channels.length || channels.includes(target?.channelId)) return handler(target);
        };
        hooked.actions.set(key, callback);
        hooked.menus.push(key);
        return () => {
            if (!hooks || !hooks.menus.includes(key)) return;
            hooks.menus = hooks.menus.filter(other => other !== key);
            if (hooks.actions.get(key) === callback) hooks.actions.delete(key);
            native.unmenuItem(key);
        };
    }

    function context(id) {
        const settings = {};
        for (const key of Object.keys(schema)) Object.defineProperty(settings, key, { enumerable: true, get: () => values[key] });
        return Object.freeze({
            id,
            platform: native.platform(),
            endcordVersion: native.version(),
            get language() {
                return native.language();
            },
            settings: Object.freeze(settings),
            onSettingsChange: listener => add(running("onSettingsChange").settings, listener),
            log,
            storage: Object.freeze({
                get: key => store()[key],
                set: (key, value) => {
                    const data = store();
                    const had = Object.hasOwn(data, key);
                    const before = data[key];
                    // Primitives need no copy, and large strings stay fast
                    data[key] = value === null || typeof value !== "object" ? value : JSON.parse(JSON.stringify(value) ?? "null");
                    try {
                        save();
                    } catch (error) {
                        // A rejected write leaves the previous value available.
                        if (had) data[key] = before;
                        else delete data[key];
                        throw error;
                    }
                },
                delete: key => {
                    const data = store();
                    if (!Object.hasOwn(data, key)) return;
                    const before = data[key];
                    delete data[key];
                    try {
                        save();
                    } catch (error) {
                        data[key] = before;
                        throw error;
                    }
                },
                clear: () => {
                    const data = store();
                    const before = { ...data };
                    for (const key of Object.keys(data)) delete data[key];
                    try {
                        save();
                    } catch (error) {
                        for (const key of Object.keys(data)) delete data[key];
                        Object.assign(data, before);
                        throw error;
                    }
                },
                keys: () => Object.keys(store())
            }),
            gateway: Object.freeze({
                // The engine is asked first, so a call it refuses leaves nothing registered
                on: (type, listener) => {
                    const hooked = running("gateway.on");
                    native.subscribe("on", String(type));
                    return addTo(hooked.on, String(type), listener);
                },
                intercept: (type, handler) => {
                    const hooked = running("gateway.intercept");
                    native.subscribe("intercept", String(type));
                    return addTo(hooked.intercept, String(type), handler);
                },
                // What Discord sends: Endcord's own events under "@send:"
                onSend: (type, handler) => {
                    const hooked = running("gateway.onSend");
                    const name = `@send:${String(type)}`;
                    native.subscribe("intercept", name);
                    return addTo(hooked.intercept, name, handler);
                },
                retype: (type, payload) => {
                    const name = String(type);
                    if (!/^[A-Z0-9_]{1,64}$/.test(name)) throw new TypeError(`${name} isn't a gateway event name`);
                    if (!payload || typeof payload !== "object") throw new TypeError(`retype("${name}") needs the new event's data, an object`);
                    const out = Object.freeze({ type: name, payload });
                    retyped.add(out);
                    return out;
                }
            }),
            http: Object.freeze({
                onRequest: (route, handler) => {
                    const hooked = running("http.onRequest");
                    const match = matcher(route);
                    native.subscribe("request", "");
                    // { slow: true }: the handler fetches something first, so the client waits a little longer
                    if (route && route.slow === true) native.subscribe("slow", "");
                    return add(hooked.request, { match, handler });
                },
                onResponse: (route, handler) => {
                    const hooked = running("http.onResponse");
                    const match = matcher(route);
                    native.subscribe("response", "");
                    return add(hooked.response, { match, handler });
                }
            }),
            commands: Object.freeze({
                register: command => {
                    const commands = running("commands.register").commands;
                    if (!command || typeof command.name !== "string" || !/^[\w-]{1,32}$/.test(command.name)) throw new TypeError("a command needs a name of 1-32 letters, digits, - or _");
                    if (typeof command.execute !== "function") throw new TypeError(`command ${command.name} needs execute()`);
                    if (commands.has(command.name)) throw new Error(`command ${command.name} is already registered`);
                    native.command(JSON.stringify({ name: command.name, description: String(command.description ?? ""), options: command.options ?? [] }));
                    commands.set(command.name, command);
                    return () => {
                        if (commands.get(command.name) !== command) return;
                        commands.delete(command.name);
                        native.uncommand(command.name);
                    };
                }
            }),
            media: Object.freeze({
                decodePng: bytes => {
                    running("media.decodePng");
                    return native.pngDecode(bytes);
                },
                encodePng: image => {
                    running("media.encodePng");
                    return native.pngEncode(image.width, image.height, image.rgba);
                },
                decodeJpeg: bytes => {
                    running("media.decodeJpeg");
                    return native.jpegDecode(bytes);
                },
                decodeWebp: bytes => {
                    running("media.decodeWebp");
                    return native.webpDecode(bytes);
                },
                decodeGif: bytes => {
                    running("media.decodeGif");
                    return native.gifDecode(bytes);
                },
                encodeGif: image => {
                    running("media.encodeGif");
                    return native.gifEncode(image.width, image.height, image.rgba);
                },
                fillRect: (image, x, y, width, height, color) => {
                    running("media.fillRect");
                    return native.fillRect([image.width, image.height, x, y, width, height], image.rgba, color);
                },
                drawText: (image, x, y, text, scale, color) => {
                    running("media.drawText");
                    if (typeof text !== "string" || text.length > 64) throw new RangeError("bitmap text is limited to 64 characters");
                    return native.drawText([image.width, image.height, x, y, scale], image.rgba, text, color);
                }
            }),
            state: Object.freeze({
                get: (kind, key) => {
                    running("state.get");
                    const value = native.stateGet(String(kind), String(key));
                    return value ? JSON.parse(value) : null;
                },
                list: (kind, options = {}) => {
                    running("state.list");
                    return JSON.parse(native.stateList(String(kind), JSON.stringify(options)));
                },
                info: () => {
                    running("state.info");
                    return JSON.parse(native.stateInfo());
                }
            }),
            discord: Object.freeze({
                me: () => {
                    const json = native.me();
                    return json ? JSON.parse(json) : null;
                },
                // The channel you last typed in, the best guess at the one you're viewing
                currentChannel: () => native.currentChannel() ?? null,
                request: request => new Promise((resolve, reject) => {
                    try {
                        const id = native.apiId();
                        const answer = native.api(id, JSON.stringify(request));
                        if (answer === undefined || answer === null) asking.set(id, { resolve, reject });
                        else resolve(JSON.parse(answer));
                    } catch (error) {
                        reject(error);
                    }
                })
            }),
            net: Object.freeze({
                // Answers within a couple of seconds, for request handlers that can't wait for a promise
                fetchSync: (url, init = {}) => {
                    running("net.fetchSync");
                    const answer = JSON.parse(native.fetchNow(JSON.stringify({
                        url: String(url),
                        method: String(init.method ?? "GET"),
                        headers: Object.entries(init.headers ?? {}).map(([name, value]) => [String(name), String(value)]),
                        body: init.body === undefined || init.body === null ? null : String(init.body)
                    })));
                    if (answer.error) throw new Error(answer.error);
                    const { status, body } = answer;
                    return Object.freeze({ status, ok: status >= 200 && status < 300, text: () => body, json: () => JSON.parse(body) });
                },
                fetch: (url, init = {}) => new Promise((resolve, reject) => {
                    running("net.fetch");
                    const id = native.fetchId();
                    native.fetch(id, JSON.stringify({
                        url: String(url),
                        method: String(init.method ?? "GET"),
                        headers: Object.entries(init.headers ?? {}).map(([name, value]) => [String(name), String(value)]),
                        body: init.body === undefined || init.body === null ? null : String(init.body)
                    }));
                    fetching.set(id, { resolve, reject });
                })
            }),
            ui: Object.freeze({
                toast: message => native.toast(String(message)),
                open: url => native.open(String(url)),
                playSound: (url, volume = 100) => native.sound(String(url), Number(volume) || 0),
                setTitle: title => {
                    running("ui.setTitle");
                    const next = title !== null && title !== undefined && String(title) !== "";
                    native.title(next ? String(title) : "");
                    titled = next;
                },
                blockKey: key => {
                    const keys = running("ui.blockKey").keys;
                    const name = String(key).toUpperCase();
                    if (!native.blockKey(name, true)) throw new TypeError(`${name} isn't a key Endcord can hold back`);
                    keys.push(name);
                    return () => {
                        const at = keys.indexOf(name);
                        if (at < 0) return;
                        keys.splice(at, 1);
                        native.blockKey(name, false);
                    };
                },
                copy: text => native.copy(String(text)),
                ...(native.markDeleted && {
                    markDeleted: (id, on = true) => {
                        running("ui.markDeleted");
                        return native.markDeleted(String(id), Boolean(on));
                    },
                    historyState: (id, channel, gone, edited) => {
                        running("ui.historyState");
                        native.historyState(String(id), String(channel), Boolean(gone), Boolean(edited));
                    },
                    changeLoggedMessage: (deleteMessage, message) => {
                        running("ui.changeLoggedMessage");
                        return native.changeLoggedMessage(Boolean(deleteMessage), JSON.stringify(message));
                    }
                }),
                image: url => {
                    const hooked = running("ui.image");
                    const key = native.image(String(url));
                    if (key) hooked.images = true;
                    return key ?? null;
                },
                overrideUser: (user, fields) => {
                    const overrides = running("ui.overrideUser").overrides;
                    const handle = native.override(String(user), JSON.stringify(fields ?? {}));
                    if (!handle) return () => {};
                    overrides.add(handle);
                    return () => {
                        if (!overrides.delete(handle)) return;
                        native.unoverride(handle);
                    };
                },
                onAction: (key, handler) => {
                    const actions = running("ui.onAction").actions;
                    native.uiCheck("ui.onAction");
                    actions.set(String(key), handler);
                    return () => {
                        if (actions.get(String(key)) === handler) actions.delete(String(key));
                    };
                },
                messageMenu: (label, handler) => registerMenu({ label }, handler) ?? (() => {}),
                contextMenu: (surface, item, handler) => surface === "message" ? registerMenu(item, handler) : null,
                pet: spec => {
                    const pets = running("ui.pet").pets;
                    const id = native.pet(JSON.stringify(spec));
                    if (!id) return () => {};
                    pets.push(id);
                    return () => {
                        const at = pets.indexOf(id);
                        if (at < 0) return;
                        pets.splice(at, 1);
                        native.unpet(id);
                    };
                }
            })
        });
    }

    // Each dispatcher takes and gives JSON text. undefined = unchanged, null = drop/block, a string = the replacement.
    const engine = {
        register(exported, savedSettings) {
            if (!exported || typeof exported !== "object" || typeof exported.start !== "function") {
                throw new TypeError("the module's default export must be definePlugin({ name, description, authors, start })");
            }
            for (const key of ["name", "description"]) {
                if (typeof exported[key] !== "string" || !exported[key]) throw new TypeError(`definePlugin needs a ${key}`);
            }
            const apiVersion = exported.apiVersion ?? 1;
            if (apiVersion !== 1 && apiVersion !== 2) throw new TypeError("apiVersion must be 1 or 2");
            const permissions = exported.permissions ?? [];
            if (!Array.isArray(permissions)) throw new TypeError("definePlugin's permissions must be a list of names");
            for (const name of permissions) {
                if (!PERMISSIONS.includes(name)) throw new TypeError(`${name} isn't a permission. They are ${PERMISSIONS.join(", ")}`);
            }
            if (apiVersion === 2 && permissions.includes("gateway")) throw new TypeError("apiVersion 2 needs gateway-read or gateway-write instead of gateway");
            const list = (key, what) => {
                const value = exported[key] ?? [];
                if (!Array.isArray(value) || value.some(item => typeof item !== "string" || !item)) throw new TypeError(`definePlugin's ${key} must be a list of ${what}`);
                return [...new Set(value)];
            };
            const platforms = list("platforms", "platform names");
            const networkHosts = list("networkHosts", "exact HTTPS host names").sort();
            const conflicts = list("conflicts", "plugin ids");
            if (exported.minEndcord !== undefined && (typeof exported.minEndcord !== "string" || !/^\d+\.\d+\.\d+/.test(exported.minEndcord))) {
                throw new TypeError("definePlugin's minEndcord must be a version like 0.2.0");
            }
            definition = exported;
            schema = exported.settings ?? {};
            const actions = exported.actions && typeof exported.actions === "object" && !Array.isArray(exported.actions) ? exported.actions : {};
            if (!schema || typeof schema !== "object" || Array.isArray(schema)) throw new TypeError("definePlugin's settings must be an object");
            const ui = exported.ui ?? null;
            const pages = new Set();
            if (ui !== null) {
                if (!ui || !Array.isArray(ui.pages) || ui.pages.length > 16) throw new TypeError("invalid plugin ui pages");
                for (const page of ui.pages) {
                    if (typeof page?.id !== "string" || !/^[a-z0-9][a-z0-9-]{0,63}$/.test(page.id)) throw new TypeError("invalid plugin ui page id");
                    pages.add(page.id);
                }
            }
            for (const [key, entry] of [...Object.entries(schema), ...Object.entries(actions)]) {
                if (!entry || typeof entry !== "object" || Array.isArray(entry)) throw new TypeError(`settings or action ${key} must be an object`);
                if (entry.page !== undefined && entry.page !== "") {
                    if (typeof entry.page !== "string" || !/^[a-z0-9][a-z0-9-]{0,63}$/.test(entry.page)) {
                        throw new TypeError(`settings page for ${key} needs a lowercase page id`);
                    }
                    pages.add(entry.page);
                }
            }
            if (pages.size > 16) throw new TypeError("a plugin can declare at most 16 settings pages");
            for (const [key, action] of Object.entries(actions)) {
                if (action.opens !== undefined && action.opens !== "" && !pages.has(action.opens)) {
                    throw new TypeError(`action ${key} opens an undeclared plugin page`);
                }
            }
            for (const [key, setting] of Object.entries(schema)) {
                if ((setting.type === "multiline" || setting.type === "password") && !valid(setting, setting.default)) {
                    throw new TypeError(`invalid default for setting ${key}`);
                }
            }
            // A broken hand-edited settings file leaves every setting at its default instead of failing the load. A
            // leading byte-order mark is fine.
            let saved = {};
            try {
                const parsed = savedSettings ? JSON.parse(savedSettings.replace(/^\uFEFF/, "")) : {};
                if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) saved = parsed;
            } catch {
                log.warn("its settings file doesn't read as JSON, so its settings start from their defaults");
            }
            values = {};
            for (const [key, setting] of Object.entries(schema)) values[key] = valid(setting, saved[key]) ? saved[key] : setting.default;
            return JSON.stringify({
                name: exported.name,
                description: exported.description,
                authors: Array.isArray(exported.authors) ? exported.authors : [],
                version: typeof exported.version === "string" ? exported.version : null,
                apiVersion,
                category: typeof exported.category === "string" && exported.category ? exported.category.toLowerCase() : "utility",
                tags: Array.isArray(exported.tags) ? exported.tags.filter(tag => typeof tag === "string" && tag) : [],
                warning: typeof exported.warning === "string" && exported.warning ? exported.warning : null,
                settings: schema,
                actions,
                ui,
                restartNeeded: exported.restartNeeded === true,
                permissions: [...new Set(permissions)],
                networkHosts,
                minEndcord: exported.minEndcord ?? null,
                platforms,
                conflicts
            });
        },
        start(id) {
            hooks = { intercept: new Map(), on: new Map(), request: [], response: [], commands: new Map(), settings: [], timers: new Map(), pets: [], actions: new Map(), menus: [], overrides: new Set(), keys: [] };
            definition.start(context(id));
        },
        stop() {
            definition.stop?.();
        },
        // Runs after stop() as a separate call, since a call that runs out of time skips its finally
        release() {
            for (const pet of hooks?.pets.splice(0) ?? []) native.unpet(pet);
            if (hooks?.overrides) {
                for (const handle of hooks.overrides) native.unoverride(handle);
                hooks.overrides.clear();
            }
            for (const key of hooks?.keys.splice(0) ?? []) native.blockKey(key, false);
            for (const key of hooks?.menus.splice(0) ?? []) native.unmenuItem(key);
            if (hooks?.images) native.unimage();
            if (titled) native.title("");
            titled = false;
            for (const waiting of fetching.values()) waiting.reject(new Error("the plugin stopped"));
            fetching.clear();
            for (const waiting of asking.values()) waiting.reject(new Error("the plugin stopped"));
            asking.clear();
            hooks = null;
        },
        apiAnswered(id, status, body, error) {
            const waiting = asking.get(id);
            if (!waiting) return undefined;
            asking.delete(id);
            if (error) {
                waiting.reject(new Error(error));
            } else {
                let parsed = null;
                try {
                    parsed = JSON.parse(body);
                } catch {}
                waiting.resolve(Object.freeze({ status, body: parsed }));
            }
            return undefined;
        },
        fetched(id, status, body, error) {
            const waiting = fetching.get(id);
            if (!waiting) return undefined;
            fetching.delete(id);
            if (error) {
                waiting.reject(new Error(error));
            } else {
                waiting.resolve(Object.freeze({
                    status,
                    ok: status >= 200 && status < 300,
                    text: async () => body,
                    json: async () => JSON.parse(body)
                }));
            }
            return undefined;
        },
        action(key, target) {
            const handler = hooks?.actions.get(key);
            if (!handler) return undefined;
            try {
                if (target !== undefined) return JSON.stringify(handler(JSON.parse(target)));
                handler();
            } catch (error) {
                report(`ui.onAction(${key})`, error);
            }
            return undefined;
        },
        timer(id) {
            const timer = hooks?.timers.get(id);
            if (!timer) return undefined;
            if (timer.every === null) {
                hooks.timers.delete(id);
            } else {
                // Re-armed before the callback runs, so a callback that runs out of time can't end the interval. If
                // re-arming fails, this run still happens.
                try {
                    native.timer(id, timer.every);
                } catch (error) {
                    hooks.timers.delete(id);
                    report("setInterval", error);
                }
            }
            try {
                timer.callback(...timer.args);
            } catch (error) {
                report(timer.every === null ? "setTimeout" : "setInterval", error);
            }
            return undefined;
        },
        intercept(type, payload) {
            const handlers = hooks?.intercept.get(type);
            if (!handlers?.length) return undefined;
            let data = JSON.parse(payload);
            let changed = false;
            for (const handler of [...handlers]) {
                let out;
                try {
                    out = handler(data);
                } catch (error) {
                    report(`gateway.intercept(${type})`, error);
                    continue;
                }
                if (out === null) return null;
                if (retyped.has(out)) return `${RETYPE}${out.type}${RETYPE}${JSON.stringify(out.payload)}`;
                if (out !== undefined) {
                    data = out;
                    changed = true;
                }
            }
            return changed ? JSON.stringify(data) : undefined;
        },
        observe(type, payload) {
            const listeners = hooks?.on.get(type);
            if (!listeners?.length) return;
            const data = JSON.parse(payload);
            for (const listener of [...listeners]) {
                try {
                    listener(data);
                } catch (error) {
                    report(`gateway.on(${type})`, error);
                }
            }
        },
        request(payload) {
            if (!hooks?.request.length) return undefined;
            let request = JSON.parse(payload);
            let changed = false;
            for (const { match, handler } of [...hooks.request]) {
                if (!match(request.method, request.path)) continue;
                let out;
                try {
                    out = handler(request);
                } catch (error) {
                    report(`http.onRequest(${request.method} ${request.path})`, error);
                    continue;
                }
                if (out === false || out === null) return null;
                if (out !== undefined) {
                    request = out;
                    changed = true;
                }
            }
            return changed ? JSON.stringify(request) : undefined;
        },
        response(payload) {
            if (!hooks?.response.length) return undefined;
            let response = JSON.parse(payload);
            let changed = false;
            for (const { match, handler } of [...hooks.response]) {
                if (!match(response.request.method, response.request.path)) continue;
                let out;
                try {
                    out = handler(response);
                } catch (error) {
                    report(`http.onResponse(${response.request.method} ${response.request.path})`, error);
                    continue;
                }
                if (out && typeof out === "object") {
                    response = { ...response, ...out, request: response.request };
                    changed = true;
                }
            }
            return changed ? JSON.stringify(response) : undefined;
        },
        // A message typed as "/name what follows": the words go to the command's options in order, the last string
        // option taking the rest. Returns the text to send instead, or undefined for no such command here.
        commandText(text, where) {
            const match = /^\/([\w-]{1,32})(?:\s+([\s\S]*))?$/.exec(text);
            const command = match && hooks?.commands.get(match[1]);
            if (!command) return undefined;
            let rest = (match[2] ?? "").trim();
            const args = {};
            const options = command.options ?? [];
            options.forEach((option, index) => {
                const last = index === options.length - 1;
                let word;
                if (last && option.type === "string") {
                    word = rest;
                    rest = "";
                } else {
                    const split = /^(\S+)\s*([\s\S]*)$/.exec(rest);
                    word = split ? split[1] : "";
                    rest = split ? split[2] : "";
                }
                if (word === "") return;
                if (option.type === "number") {
                    const number = Number(word);
                    if (Number.isFinite(number)) args[option.name] = number;
                } else if (option.type === "boolean") {
                    args[option.name] = /^(true|yes|on|1)$/i.test(word);
                } else if (option.type === "user" || option.type === "channel") {
                    args[option.name] = word.replace(/^<[@#]!?(\d+)>$/, "$1");
                } else {
                    args[option.name] = word;
                }
            });
            const missing = options.find(option => option.required && !(option.name in args));
            if (missing) return undefined;
            const out = command.execute(args, JSON.parse(where));
            if (out === undefined || out === null) return undefined;
            return typeof out === "string" ? out : String(out.content ?? "");
        },
        command(name, args, where) {
            const command = hooks?.commands.get(name);
            if (!command) return undefined;
            const out = command.execute(JSON.parse(args), JSON.parse(where));
            if (out === undefined || out === null) return undefined;
            return typeof out === "string" ? out : String(out.content ?? "");
        },
        setSetting(key, value) {
            const setting = schema[key];
            if (!setting) throw new TypeError(`${definition.name} has no setting ${key}`);
            const parsed = JSON.parse(value);
            if (!valid(setting, parsed)) throw new TypeError(`${key} doesn't accept ${value}`);
            native.write("settings", JSON.stringify({ ...values, [key]: parsed }));
            values[key] = parsed;
            for (const listener of [...(hooks?.settings ?? [])]) {
                try {
                    listener(key, parsed);
                } catch (error) {
                    report("onSettingsChange", error);
                }
            }
        }
    };

    return Object.freeze(engine);
})();
