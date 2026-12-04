// The control panel's one script: load the state, draw a page, and send the small set of actions back. The pages
// themselves are in views.js. Nothing here runs in Discord; this is only the local page.

const CATEGORY_LABELS = {
    messages: "Messages",
    notifications: "Notifications",
    social: "Social",
    servers: "Servers",
    privacy: "Privacy",
    filters: "Filters",
    data: "Data",
    utility: "Utility",
};

const S = {
    tab: "overview",
    query: "",
    category: "all",
    sort: "name",
    enabledOnly: false,
    data: null,
    open: new Set(),
    drafts: {},
    saved: new Set(),
    theme: localStorage.getItem("endcord.theme") || "dark",
    live: localStorage.getItem("endcord.live") !== "off",
    loading: false,
    error: null,
    importNote: null,
};

document.documentElement.dataset.theme = S.theme;

/* ---------- small helpers ---------- */

function esc(value) {
    return String(value ?? "").replace(/[&<>"']/g, char => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[char]));
}
function attr(value) {
    return esc(value).replace(/`/g, "&#96;");
}
function prettify(id) {
    return String(id ?? "").split("-").filter(Boolean).map(word => word.charAt(0).toUpperCase() + word.slice(1)).join(" ");
}
function humanize(key) {
    return String(key ?? "")
        .replace(/[_-]+/g, " ")
        .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
        .replace(/\s+/g, " ")
        .trim()
        .replace(/^./, char => char.toUpperCase());
}
function pluginById(id) {
    return (S.data?.plugins ?? []).find(plugin => plugin.id === id);
}
function fmtTime(value) {
    if (!value) return "—";
    const date = typeof value === "number" ? new Date(value) : new Date(value.replace ? value.replace(" ", "T") : value);
    if (Number.isNaN(date.getTime())) return String(value);
    return date.toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}
function fmtBytes(bytes) {
    if (!bytes) return "no data yet";
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
function flash(text, bad = false) {
    const node = document.getElementById("flash");
    node.textContent = text;
    node.classList.toggle("bad", Boolean(bad));
    node.classList.add("show");
    clearTimeout(flash.timer);
    flash.timer = setTimeout(() => node.classList.remove("show"), 2600);
}

async function api(path, body) {
    const response = await fetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body ?? {}),
    });
    let answer = {};
    try { answer = await response.json(); } catch { /* an empty body is fine for some routes */ }
    if (!response.ok || answer.ok === false) {
        const error = new Error(answer.error || `request failed (${response.status})`);
        error.status = response.status;
        throw error;
    }
    return answer;
}

/* ---------- state loading ---------- */

async function load(force = false) {
    if (S.loading && !force) return;
    S.loading = true;
    // Only redraw the page when something it shows has changed. The page is rebuilt from scratch on each draw, and
    // its fade-in replays every time, so redrawing every 3 seconds made the whole view flicker.
    let changed = true;
    try {
        const response = await fetch("/api/state", { cache: "no-store" });
        if (!response.ok) throw new Error(`the panel answered ${response.status}`);
        const next = await response.json();
        const strip = value => JSON.stringify({ ...value, generatedAt: 0 });
        changed = S.error !== null || !S.data || strip(next) !== strip(S.data);
        S.data = next;
        S.error = null;
        followRequest(next.request);
        for (const id of [...S.open]) if (!pluginById(id)) S.open.delete(id);
        for (const id of Object.keys(S.drafts)) if (!pluginById(id)) delete S.drafts[id];
    } catch (error) {
        changed = true;
        S.error = String(error.message || error);
    } finally {
        S.loading = false;
    }
    renderChrome();
    if (changed && !editing()) renderPage();
}

/* Discord's Endcord entries ask for a page by writing a request with a time. Each one is followed once, and only while
   it is fresh, so an old request doesn't move the panel the next time it opens. */
function followRequest(request) {
    if (!request || !request.page || !request.at) return;
    const last = Number(localStorage.getItem("endcord.request") || 0);
    if (request.at <= last) return;
    localStorage.setItem("endcord.request", String(request.at));
    if (Date.now() - request.at > 60000) return;
    S.tab = request.page;
    if (S.tab !== "plugins" && S.tab !== "log") S.query = "";
}

function editing() {
    const active = document.activeElement;
    return Boolean(active && active !== document.body && active.closest && active.closest(".settings, #profile-name, #update-repo"));
}

/* ---------- chrome ---------- */

function renderChrome() {
    const plugins = S.data?.plugins ?? [];
    const summary = S.data?.summary ?? {};
    const status = S.data?.status;
    const running = status?.state === "running";
    const pill = document.getElementById("status-pill");
    if (S.error) {
        pill.textContent = "Panel offline";
        pill.className = "pill offline";
    } else if (running) {
        pill.textContent = "Connected";
        pill.className = "pill running";
    } else if (status?.state) {
        pill.textContent = status.state === "refused" ? "Not hooked" : status.state[0].toUpperCase() + status.state.slice(1);
        pill.className = "pill refused";
    } else {
        pill.textContent = "Discord not running";
        pill.className = "pill offline";
    }

    for (const button of document.querySelectorAll(".nav button[data-tab]")) {
        button.classList.toggle("on", button.dataset.tab === S.tab);
        const count = button.querySelector(".count");
        if (!count) continue;
        const tab = button.dataset.tab;
        if (tab === "plugins") count.textContent = plugins.length || "";
        else if (tab === "notifications") count.textContent = (S.data?.toasts ?? []).length || "";
        else if (tab === "updates") count.textContent = S.data?.update?.staged || S.data?.update?.check?.available ? "1" : "";
        else count.textContent = "";
    }

    const subtitle = document.getElementById("page-sub");
    if (subtitle) {
        subtitle.textContent = S.data
            ? `${summary.running ?? 0} running · ${summary.enabled ?? 0} on · ${summary.plugins ?? plugins.length} available`
            : "Loading the file contract…";
    }
    const dot = document.querySelector(".sidebar .foot .dot");
    if (dot) dot.classList.toggle("live", running);
    const footer = document.getElementById("foot-text");
    if (footer) footer.textContent = running ? "Loader attached to Discord" : "Waiting for Discord";

    const live = document.getElementById("opt-live");
    if (live) live.checked = S.live;
}

function renderPage() {
    const view = document.getElementById("view");
    const titles = {
        overview: ["Overview", "What the loader found, hooked, and runs."],
        plugins: ["Plugins", "Turn plugins on and off, and shape what they do."],
        packs: ["Packs", "A quick set of plugins for a way of using Discord."],
        themes: ["Themes", "Discord's colours, your way. Applied natively when Discord starts."],
        updates: ["Updates", "Keep Endcord current, and see how it fits this Discord build."],
        notifications: ["Notifications", "What the plugins have flagged lately."],
        log: ["Log", "The loader's own record, newest last."],
        settings: ["Settings", "Profiles, folders, and this panel."],
    };
    const [title, sub] = titles[S.tab] ?? titles.overview;
    document.getElementById("page-title").textContent = title;
    document.getElementById("page-sub").textContent = S.error ? S.error : sub;

    const scroller = document.querySelector(".content");
    const top = scroller ? scroller.scrollTop : 0;

    if (!S.data) {
        view.innerHTML = `<div class="page"><div class="card"><div class="empty">Reading ${esc("config.json, status.json, plugins")}…</div></div></div>`;
    } else if (S.tab === "plugins") {
        view.innerHTML = renderPlugins();
    } else if (S.tab === "packs") {
        view.innerHTML = renderPacks();
    } else if (S.tab === "themes") {
        view.innerHTML = renderThemes();
    } else if (S.tab === "updates") {
        view.innerHTML = renderUpdates();
    } else if (S.tab === "notifications") {
        view.innerHTML = renderNotifications();
    } else if (S.tab === "log") {
        view.innerHTML = renderLog();
    } else if (S.tab === "settings") {
        view.innerHTML = renderSettings();
    } else {
        view.innerHTML = renderOverview();
    }
    if (scroller) scroller.scrollTop = top;
}

/* ---------- overview ---------- */

function renderOverview() {
    const data = S.data;
    const summary = data.summary ?? {};
    const status = data.status;
    const plugins = data.plugins ?? [];
    const running = summary.running ?? 0;
    const popular = plugins.filter(plugin => plugin.tags?.includes("popular"));
    const errors = plugins.filter(plugin => plugin.error);
    const hooks = status?.hooks ?? [];
    const locators = status?.locators ?? [];
    const attached = (status?.plugins?.length ?? 0) > 0;
    const stale = attached && status.plugins.length < plugins.length;
    const recent = (data.toasts ?? []).slice(-6).reverse();
    const categories = Object.entries(plugins.reduce((map, plugin) => {
        map[plugin.category] = (map[plugin.category] ?? 0) + 1;
        return map;
    }, {})).sort((a, b) => b[1] - a[1]);

    return `<div class="page">
        <div class="stats">
            <div class="stat accent"><div class="k">Plugins</div><div class="v">${summary.plugins ?? plugins.length}</div><div class="h">${pluginCountLabel(summary.plugins ?? plugins.length)} in the catalog</div></div>
            <div class="stat"><div class="k">Running</div><div class="v">${running}</div><div class="h">inside Discord right now</div></div>
            <div class="stat"><div class="k">On</div><div class="v">${summary.enabled ?? 0}</div><div class="h">enabled in the config</div></div>
            <div class="stat ${status?.state === "running" ? "ok" : "warn"}"><div class="k">Loader</div><div class="v">${status?.state ? esc(status.state) : "idle"}</div><div class="h">${status?.fromCache ? "from the build cache" : status?.scanMs ? `${status.scanMs} ms scan` : "no scan yet"}</div></div>
        </div>

        <div class="cards">
            <div class="card">
                <div class="head"><h3>Client</h3><div class="grow"></div><span class="chip ${status?.state === "running" ? "on" : ""}">${status?.state ? esc(status.state) : "no status"}</span></div>
                <div class="body">
                    <div class="kv">
                        <span class="k">Discord</span><span class="v">${status?.discord?.path ? `<code>${esc(status.discord.path)}</code>` : "not found yet"}</span>
                        <span class="k">Build</span><span class="v">${status?.discord?.fingerprint ? `<code>${esc(status.discord.fingerprint)}</code>` : "—"}</span>
                        <span class="k">Uptime</span><span class="v">${status?.startedAt ? esc(fmtTime(status.startedAt)) + " (started)" : "—"}</span>
                        <span class="k">Plugin engine</span><span class="v">${attached ? "attached" : "not attached"}</span>
                    </div>
                    ${status?.problem ? `<div class="warnline" style="margin:12px 0 0"><span>⚠</span><span>${esc(status.problem)}</span></div>` : ""}
                    ${stale ? `<div class="warnline" style="margin:12px 0 0"><span>⚠</span><span>The running loader knows ${status.plugins.length} of ${plugins.length} plugins. Restart Discord with Endcord to load this build.</span></div>` : ""}
                    <div class="hooks">${hooks.length ? hooks.map(hook => `<span class="chip ${hook.active ? "on" : "bad"}">${esc(hook.name)}${hook.problem ? ` · ${esc(hook.problem)}` : hook.active ? " · active" : ""}</span>`).join("") : `<span class="chip">No hooks reported yet</span>`}</div>
                    ${locators.length ? `<div class="hooks">${locators.map(locator => `<span class="chip ${locator.found ? "on" : "bad"}">${esc(locator.name)}${locator.found ? "" : " · missing"}</span>`).join("")}</div>` : ""}
                </div>
            </div>
            <div class="card">
                <div class="head"><h3>Needs a look</h3><div class="grow"></div><span class="note">${errors.length} error${errors.length === 1 ? "" : "s"}</span></div>
                <div class="body">
                    ${errors.length ? `<div class="toasts">${errors.slice(0, 4).map(plugin => `<div class="toast"><div class="mark" style="background:var(--err-soft);color:var(--err)">!</div><div class="text">${esc(plugin.name)}<div class="by">${esc(plugin.error)}</div></div></div>`).join("")}</div>` : `<p class="note" style="margin:0">No plugin errors. A plugin that fails to load shows its error here and on its row in Plugins.</p>`}
                    <div class="hooks" style="margin-top:14px">${categories.slice(0, 8).map(([category, count]) => `<span class="chip">${esc(CATEGORY_LABELS[category] ?? category)} · ${count}</span>`).join("")}</div>
                </div>
            </div>
        </div>

        <div class="cards">
            <div class="card">
                <div class="head"><h3>Recent notifications</h3><div class="grow"></div><button class="btn small ghost" data-tab-link="notifications">All</button></div>
                <div class="body">${recent.length ? `<div class="toasts">${recent.map(toast => `<div class="toast"><div class="mark">✦</div><div class="text">${esc(toast.text)}<div class="by">${esc(pluginById(toast.plugin)?.name ?? prettify(toast.plugin))} · ${esc(fmtTime(toast.at))}</div></div></div>`).join("")}</div>` : `<div class="empty" style="padding:18px">Quiet. Notifications appear here as the plugins raise them.</div>`}</div>
            </div>
            <div class="card">
                <div class="head"><h3>Popular</h3><div class="grow"></div><span class="note">${popular.filter(plugin => plugin.enabled).length}/${popular.length} on</span></div>
                <div class="body">
                    <p class="note" style="margin-top:0">The plugins people turn on first. The same list is the Popular pack.</p>
                    <div class="hooks">${popular.slice(0, 14).map(plugin => `<button class="chipbtn ${plugin.enabled ? "on" : ""}" data-toggle-id="${attr(plugin.id)}">${esc(plugin.name)}${plugin.enabled ? " · on" : ""}</button>`).join("")}</div>
                    <div style="margin-top:14px;display:flex;gap:8px;flex-wrap:wrap">
                        <button class="btn primary small" data-action="pack" data-id="popular">Turn on Popular</button>
                        <button class="btn small" data-action="tab" data-tab="packs">All packs</button>
                    </div>
                </div>
            </div>
        </div>
    </div>`;
}

function pluginCountLabel(count) {
    return count === 50 ? "fifty" : String(count);
}

/* ---------- plugins ---------- */

function visiblePlugins() {
    const plugins = S.data?.plugins ?? [];
    const query = S.query.trim().toLowerCase();
    let list = plugins.filter(plugin => {
        if (S.category !== "all" && plugin.category !== S.category && !(S.category === "popular" && plugin.tags?.includes("popular"))) return false;
        if (S.enabledOnly && !plugin.enabled) return false;
        if (!query) return true;
        return [plugin.name, plugin.id, plugin.description, plugin.category, ...(plugin.tags ?? [])].join(" ").toLowerCase().includes(query);
    });
    const rank = plugin => (plugin.tags?.includes("popular") ? 0 : 1);
    if (S.sort === "category") list = list.slice().sort((a, b) => a.category.localeCompare(b.category) || a.name.localeCompare(b.name));
    else if (S.sort === "status") list = list.slice().sort((a, b) => Number(b.running) - Number(a.running) || Number(b.enabled) - Number(a.enabled) || a.name.localeCompare(b.name));
    else if (S.sort === "popular") list = list.slice().sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name));
    else list = list.slice().sort((a, b) => a.name.localeCompare(b.name));
    return list;
}

function renderPlugins() {
    const plugins = S.data?.plugins ?? [];
    const list = visiblePlugins();
    const counts = { all: plugins.length, popular: plugins.filter(plugin => plugin.tags?.includes("popular")).length };
    for (const plugin of plugins) counts[plugin.category] = (counts[plugin.category] ?? 0) + 1;
    const categories = ["all", "popular", ...Object.keys(CATEGORY_LABELS).filter(category => counts[category])];

    const note = S.importNote
        ? `<div class="warnline" style="margin:0 0 14px"><span>⚠</span><span>${esc(S.importNote.name)} is in your plugins and starts off. ${esc(S.importNote.note)}</span><button class="btn small ghost" data-action="dismiss-import" style="margin-left:auto">Dismiss</button></div>`
        : "";
    return `<div class="page">
        ${note}
        <div class="toolbar">
            <div class="filters">${categories.map(category => `<button class="chipbtn ${S.category === category ? "on" : ""}" data-action="category" data-category="${attr(category)}">${esc(category === "all" ? "All" : category === "popular" ? "Popular" : CATEGORY_LABELS[category] ?? category)}<span class="n">${counts[category] ?? 0}</span></button>`).join("")}</div>
        </div>
        <div class="toolbar">
            <button class="chipbtn ${S.enabledOnly ? "on" : ""}" data-action="enabled-only">On only</button>
            <select class="chipbtn" id="sort" style="padding-right:8px">
                <option value="name" ${S.sort === "name" ? "selected" : ""}>Name A–Z</option>
                <option value="popular" ${S.sort === "popular" ? "selected" : ""}>Popular first</option>
                <option value="category" ${S.sort === "category" ? "selected" : ""}>Category</option>
                <option value="status" ${S.sort === "status" ? "selected" : ""}>Running first</option>
            </select>
            <span class="grow" style="flex:1"></span>
            <span class="note">${list.length} shown</span>
            <button class="btn small" data-action="import">Import plugin…</button>
            <button class="btn small danger" data-action="all-off">Turn all off</button>
        </div>
        ${list.length ? `<div class="plist">${list.map(renderPlugin).join("")}</div>` : `<div class="card"><div class="empty">Nothing matches. Clear the search or pick another category.</div></div>`}
    </div>`;
}

function renderPlugin(plugin) {
    const open = S.open.has(plugin.id);
    const popular = plugin.tags?.includes("popular");
    const isNew = plugin.tags?.includes("new");
    const data = plugin.data ?? {};
    const tags = [];
    if (popular) tags.push(`<span class="badge">Popular</span>`);
    if (isNew) tags.push(`<span class="badge new">New</span>`);
    if (!plugin.builtin) tags.push(`<span class="badge user">Yours</span>`);
    const settingsCount = Object.keys(plugin.schema ?? {}).length;
    return `<div class="card plugin" data-plugin-row="${attr(plugin.id)}">
        <div class="row">
            <span class="dot ${plugin.error ? "err" : plugin.running ? "on" : ""}" title="${plugin.error ? "error" : plugin.running ? "running" : plugin.enabled ? "on, waiting for Discord" : "off"}"></span>
            <div class="info">
                <div class="name">${esc(plugin.name)} ${tags.join(" ")} <span class="badge cat">${esc(CATEGORY_LABELS[plugin.category] ?? plugin.category)}</span></div>
                <div class="desc">${esc(plugin.description || "No description.")}</div>
                ${plugin.error ? `<div class="err">${esc(plugin.error)}</div>` : ""}
                <div class="meta">
                    <span>${settingsCount ? `${settingsCount} setting${settingsCount === 1 ? "" : "s"}` : "no settings"}</span>
                    <span>${data.exists ? fmtBytes(data.bytes) : "no data yet"}</span>
                    ${data.updatedAt ? `<span>updated ${esc(fmtTime(data.updatedAt))}</span>` : ""}
                    ${plugin.version ? `<span>v${esc(plugin.version)}</span>` : ""}
                </div>
            </div>
            <button class="gear" data-action="open" data-id="${attr(plugin.id)}" aria-expanded="${open}">${open ? "Hide" : settingsCount ? "Settings" : "Info"}</button>
            <label class="switch" title="${plugin.enabled ? "Turn off" : "Turn on"}">
                <input type="checkbox" data-toggle="${attr(plugin.id)}" ${plugin.enabled ? "checked" : ""}>
                <span class="slider"></span>
            </label>
        </div>
        ${plugin.warning ? `<div class="warnline"><span>⚠</span><span>${esc(plugin.warning)}</span></div>` : ""}
        ${open ? renderSettingsPanel(plugin) : ""}
    </div>`;
}

function settingValue(plugin, key, definition) {
    const draft = S.drafts[plugin.id];
    if (draft && Object.prototype.hasOwnProperty.call(draft, key)) return draft[key];
    if (Object.prototype.hasOwnProperty.call(plugin.settings ?? {}, key)) return plugin.settings[key];
    return definition.default;
}

function renderSettingsPanel(plugin) {
    const schema = plugin.schema ?? {};
    const keys = Object.keys(schema);
    const body = keys.length
        ? keys.map(key => {
            const definition = schema[key] ?? {};
            const value = settingValue(plugin, key, definition);
            return `<div class="field">
                <div class="label">${esc(humanize(key))}<div class="help">${esc(definition.description ?? "")}</div></div>
                <div class="control">${renderControl(plugin.id, key, definition, value)}</div>
            </div>`;
        }).join("")
        : `<p class="note">This plugin has no settings. Turning it on is the whole choice.</p>`;
    const saved = S.saved.has(plugin.id);
    return `<div class="settings open" data-settings="${attr(plugin.id)}">
        ${body}
        <div class="actions">
            ${keys.length ? `<button class="btn primary small" data-action="save-settings" data-id="${attr(plugin.id)}">Save settings</button>
            <button class="btn small" data-action="reset-settings" data-id="${attr(plugin.id)}">Reset to defaults</button>` : ""}
            ${saved ? `<span class="saved">Saved</span>` : ""}
            <span class="grow" style="flex:1"></span>
            <span class="note">${plugin.running ? "Applied live" : "Applied when the plugin runs"}</span>
        </div>
    </div>`;
}

function renderControl(pluginId, key, definition, value) {
    const type = definition.type ?? "string";
    if (type === "boolean") {
        return `<label class="switch"><input type="checkbox" data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="boolean" ${value ? "checked" : ""}><span class="slider"></span></label>`;
    }
    if (type === "number") {
        const min = definition.min !== undefined ? `min="${attr(definition.min)}"` : "";
        const max = definition.max !== undefined ? `max="${attr(definition.max)}"` : "";
        return `<input type="number" ${min} ${max} step="any" value="${attr(value ?? 0)}" data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="number">`;
    }
    if (type === "select") {
        const options = definition.options ?? [];
        return `<select data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="string">${options.map(option => `<option value="${attr(option.value)}" ${String(option.value) === String(value) ? "selected" : ""}>${esc(option.label ?? option.value)}</option>`).join("")}</select>`;
    }
    const text = String(value ?? "");
    if (definition.secret) {
        return `<input type="text" value="${attr(text)}" data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="string" placeholder="(secret)">`;
    }
    if (text.includes("\n") || definition.multiline) {
        return `<textarea data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="string">${esc(text)}</textarea>`;
    }
    return `<input type="text" value="${attr(text)}" data-set="${attr(pluginId)}" data-key="${attr(key)}" data-type="string">`;
}

/* ---------- actions ---------- */

function draftFor(pluginId) {
    if (!S.drafts[pluginId]) S.drafts[pluginId] = {};
    return S.drafts[pluginId];
}

async function saveSettings(pluginId) {
    const plugin = pluginById(pluginId);
    if (!plugin) return;
    const schema = plugin.schema ?? {};
    const values = {};
    for (const key of Object.keys(schema)) {
        const raw = settingValue(plugin, key, schema[key]);
        values[key] = schema[key]?.type === "number" ? Number(raw) : raw;
    }
    await api("/api/settings", { id: pluginId, values });
    delete S.drafts[pluginId];
    S.saved.add(pluginId);
    flash(`${plugin.name}: settings saved`);
    setTimeout(() => {
        S.saved.delete(pluginId);
        if (!editing()) renderPage();
    }, 3000);
    await load(true);
}

async function togglePlugin(pluginId, enabled) {
    const plugin = pluginById(pluginId);
    try {
        await api("/api/plugin", { id: pluginId, enabled });
        if (plugin) plugin.enabled = enabled;
        renderChrome();
        if (!editing()) renderPage();
        flash(`${plugin?.name ?? pluginId} turned ${enabled ? "on" : "off"}`);
        await load(true);
    } catch (error) {
        flash(String(error.message || error), true);
        await load(true);
    }
}

async function act(action, element) {
    const id = element.dataset.id;
    try {
        if (action === "tab") {
            S.tab = element.dataset.tab || "overview";
            renderChrome();
            renderPage();
        } else if (action === "open") {
            if (S.open.has(id)) S.open.delete(id);
            else S.open.add(id);
            renderPage();
        } else if (action === "category") {
            S.category = element.dataset.category || "all";
            renderPage();
        } else if (action === "enabled-only") {
            S.enabledOnly = !S.enabledOnly;
            renderPage();
        } else if (action === "save-settings") {
            await saveSettings(id);
        } else if (action === "reset-settings") {
            await api("/api/settings/reset", { id });
            delete S.drafts[id];
            flash("Defaults restored");
            await load(true);
        } else if (action === "pack") {
            await api("/api/pack", { id });
            flash(`Pack applied: ${pluginById(id)?.name ?? id}`);
            await load(true);
        } else if (action === "all-off") {
            if (!confirm("Turn every plugin off? Your settings are kept.")) return;
            const ids = (S.data?.plugins ?? []).filter(plugin => plugin.enabled).map(plugin => plugin.id);
            if (!ids.length) return flash("Everything is already off");
            await api("/api/bulk", { ids, enabled: false });
            flash(`Turned off ${ids.length} plugin${ids.length === 1 ? "" : "s"}`);
            await load(true);
        } else if (action === "profile-save") {
            const input = document.getElementById("profile-name");
            const name = input ? input.value.trim() : "";
            if (!name) return flash("Give the profile a name first", true);
            await api("/api/profile", { name });
            if (input) input.value = "";
            flash(`Profile “${name}” saved`);
            await load(true);
        } else if (action === "profile-apply") {
            await api("/api/profile/apply", { id });
            flash("Profile applied");
            await load(true);
        } else if (action === "profile-delete") {
            if (!confirm("Delete this profile? The plugins stay as they are.")) return;
            await api("/api/profile/delete", { id });
            flash("Profile deleted");
            await load(true);
        } else if (action === "launch") {
            await api("/api/launch", {});
            flash("Starting Discord with Endcord…");
        } else if (action === "copy") {
            await navigator.clipboard.writeText(element.dataset.text ?? "");
            flash("Copied to the clipboard");
        } else if (action === "open-home") {
            await api("/api/open-home", {});
        } else if (action === "import") {
            document.getElementById("import-file").click();
        } else if (action === "dismiss-import") {
            S.importNote = null;
            renderPage();
        } else if (action === "reload") {
            await load(true);
            flash("Reloaded");
        } else if (action === "theme-select") {
            const themeId = element.dataset.id || null;
            await api("/api/theme", { id: themeId });
            flash(themeId ? "Theme selected. Restart Discord to see it." : "Discord's own colours are back after a restart.");
            await load(true);
        } else if (action === "theme-delete") {
            if (!confirm("Delete this theme file?")) return;
            await api("/api/theme/delete", { id });
            flash("Theme deleted");
            await load(true);
        } else if (action === "theme-import") {
            document.getElementById("import-theme").click();
        } else if (action === "theme-folder") {
            await api("/api/theme/open-folder", {});
        } else if (action === "update-check") {
            element.disabled = true;
            element.textContent = "Checking…";
            const answer = await api("/api/update/check", {});
            const check = answer.check || {};
            flash(check.available ? `${check.latest} is available` : check.problem ? check.problem : "You're up to date", Boolean(check.problem && !check.available));
            await load(true);
        } else if (action === "update-download") {
            element.disabled = true;
            element.textContent = "Downloading…";
            const answer = await api("/api/update/download", {});
            flash(`Version ${answer.staged?.version ?? ""} is staged. Restart Discord with Endcord to install it.`);
            await load(true);
        } else if (action === "update-settings") {
            const repository = document.getElementById("update-repo")?.value ?? "";
            const prerelease = Boolean(document.getElementById("update-pre")?.checked);
            await api("/api/update/settings", { repository, prerelease });
            flash("Saved");
            await load(true);
        } else if (action === "theme") {
            S.theme = S.theme === "dark" ? "light" : "dark";
            document.documentElement.dataset.theme = S.theme;
            localStorage.setItem("endcord.theme", S.theme);
            renderPage();
        }
    } catch (error) {
        flash(String(error.message || error), true);
    }
}

/* ---------- import ---------- */

/* The same limit the panel enforces on the server; a plugin is a few tens of KB. */
const IMPORT_LIMIT = 256 << 10;

/* Sends the chosen .js file to the plugins folder. A file that is already there is replaced only after the user says so. */
async function importFile(input) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    try {
        if (!file.name.toLowerCase().endsWith(".js")) throw new Error("Pick a .js plugin file");
        if (file.size > IMPORT_LIMIT) throw new Error("That file is over 256 KB. A plugin is a few tens of KB.");
        const source = await file.text();
        let answer;
        try {
            answer = await api("/api/plugin/import", { name: file.name, source });
        } catch (error) {
            if (error.status !== 409 || !confirm(`${error.message}\n\nReplace it with this file?`)) throw error;
            answer = await api("/api/plugin/import", { name: file.name, source, overwrite: true });
        }
        S.importNote = answer.note ? { name: answer.name, note: answer.note } : null;
        S.tab = "plugins";
        renderChrome();
        renderPage();
        flash(`${answer.name} is in your plugins. It starts off until you turn it on.`);
        await load(true);
    } catch (error) {
        flash(String(error.message || error), true);
    }
}

/* Sends a chosen theme .json to the themes folder, asking before it replaces one with the same name. */
async function importTheme(input) {
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    try {
        if (!file.name.toLowerCase().endsWith(".json")) throw new Error("Pick a .json theme file");
        if (file.size > 64 << 10) throw new Error("That file is over 64 KB. A theme is a few KB.");
        const source = await file.text();
        let answer;
        try {
            answer = await api("/api/theme/import", { name: file.name, source });
        } catch (error) {
            if (error.status !== 409 || !confirm(`${error.message}\n\nReplace it with this file?`)) throw error;
            answer = await api("/api/theme/import", { name: file.name, source, overwrite: true });
        }
        S.tab = "themes";
        renderChrome();
        flash(`${answer.name} is in your themes`);
        await load(true);
    } catch (error) {
        flash(String(error.message || error), true);
    }
}

/* ---------- wiring ---------- */

document.addEventListener("click", event => {
    const tabLink = event.target.closest("[data-tab-link]");
    if (tabLink) {
        S.tab = tabLink.dataset.tabLink;
        renderChrome();
        renderPage();
        return;
    }
    const chip = event.target.closest("[data-toggle-id]");
    if (chip) {
        const plugin = pluginById(chip.dataset.toggleId);
        if (plugin) togglePlugin(plugin.id, !plugin.enabled);
        return;
    }
    const element = event.target.closest("[data-action]");
    if (!element) return;
    const action = element.dataset.action;
    if (action === "open" || action === "category") {
        event.preventDefault();
    }
    act(action, element);
});

document.addEventListener("change", event => {
    const input = event.target;
    if (input.dataset && input.dataset.toggle) {
        togglePlugin(input.dataset.toggle, input.checked);
        return;
    }
    if (input.id === "sort") {
        S.sort = input.value;
        renderPage();
        return;
    }
    if (input.id === "opt-live") {
        S.live = input.checked;
        localStorage.setItem("endcord.live", S.live ? "on" : "off");
        return;
    }
    if (input.dataset && input.dataset.set) {
        const pluginId = input.dataset.set;
        const key = input.dataset.key;
        const type = input.dataset.type;
        const draft = draftFor(pluginId);
        draft[key] = type === "boolean" ? input.checked : type === "number" ? input.value : input.value;
        S.saved.delete(pluginId);
    }
});

document.addEventListener("input", event => {
    const input = event.target;
    if (input.id === "search") {
        S.query = input.value;
        if (S.tab !== "plugins" && S.tab !== "log") {
            S.tab = "plugins";
            renderChrome();
        }
        renderPage();
        return;
    }
    if (input.dataset && input.dataset.set) {
        const pluginId = input.dataset.set;
        const key = input.dataset.key;
        const type = input.dataset.type;
        const draft = draftFor(pluginId);
        draft[key] = type === "boolean" ? input.checked : type === "number" ? input.value : input.value;
        S.saved.delete(pluginId);
    }
});

document.getElementById("search-clear").addEventListener("click", () => {
    const search = document.getElementById("search");
    search.value = "";
    S.query = "";
    renderPage();
    search.focus();
});

document.getElementById("nav").addEventListener("click", event => {
    const button = event.target.closest("button[data-tab]");
    if (!button) return;
    S.tab = button.dataset.tab;
    if (S.tab !== "plugins" && S.tab !== "log" && S.query) {
        S.query = "";
        document.getElementById("search").value = "";
    }
    renderChrome();
    renderPage();
});

document.getElementById("theme").addEventListener("click", () => act("theme", document.getElementById("theme")));

document.getElementById("import-file").addEventListener("change", event => importFile(event.target));
document.getElementById("import-theme").addEventListener("change", event => importTheme(event.target));

document.addEventListener("keydown", event => {
    if (event.key === "/" && !["INPUT", "TEXTAREA", "SELECT"].includes(document.activeElement?.tagName)) {
        event.preventDefault();
        document.getElementById("search").focus();
    } else if (event.key === "Escape" && document.activeElement?.id === "search") {
        document.getElementById("search").value = "";
        S.query = "";
        renderPage();
        document.activeElement.blur();
    }
});

load(true);
setInterval(() => {
    renderChrome();
    if (S.live && !editing()) load();
}, 3000);
