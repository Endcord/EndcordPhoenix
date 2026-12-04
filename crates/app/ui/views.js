// The panel's secondary pages. They read the shared state object from app.js and return HTML strings; app.js attaches
// the event handlers once, through delegation, so nothing here touches the DOM directly.

const PACK_ICONS = { popular: "★", essentials: "◈", privacy: "◐", servers: "▤", power: "⚡", quiet: "◌" };

function renderPacks() {
    const packs = S.data?.packs ?? [];
    const built = `<div class="page">
        <div class="toolbar"><div class="filters"><span class="note">A pack turns its plugins on and leaves the rest alone. Nothing is turned off.</span></div></div>
        <div class="packs">${packs.map(pack => {
            const on = pack.plugins.filter(id => pluginById(id)?.enabled).length;
            const names = pack.plugins.map(id => pluginById(id)?.name ?? prettify(id));
            return `<div class="card pack">
                <h3><span class="icon">${PACK_ICONS[pack.id] ?? "◆"}</span>${esc(pack.name)}
                    <span class="badge cat">${on}/${pack.plugins.length}</span></h3>
                <p>${esc(pack.description || "")}</p>
                <div class="names">${names.slice(0, 8).map(esc).join(" · ")}${names.length > 8 ? ` · +${names.length - 8} more` : ""}</div>
                <div class="actions">
                    <button class="btn primary small" data-action="pack" data-id="${attr(pack.id)}" ${on === pack.plugins.length ? "disabled" : ""}>
                        ${on === pack.plugins.length ? "All on" : `Turn on ${pack.plugins.length}`}
                    </button>
                </div>
            </div>`;
        }).join("")}</div>
    </div>`;
    return built;
}

function renderNotifications() {
    const toasts = (S.data?.toasts ?? []).slice().reverse();
    if (!toasts.length) {
        return `<div class="page"><div class="card"><div class="empty">No notifications yet. They appear here as the plugins raise them, and stay in the log below.<br><br>
            <span class="note">Notifications are written by the loader as plain log lines, so this list is a view of the log, not a second file.</span></div></div></div>`;
    }
    return `<div class="page">
        <div class="toolbar"><div class="filters"><span class="note">${toasts.length} recent notification${toasts.length === 1 ? "" : "s"}, newest first. A notification is also a log line.</span></div></div>
        <div class="toasts">${toasts.map(toast => `<div class="toast">
            <div class="mark">✦</div>
            <div class="text">${esc(toast.text)}<div class="by">${esc(pluginById(toast.plugin)?.name ?? prettify(toast.plugin))} · ${esc(fmtTime(toast.at))}</div></div>
        </div>`).join("")}</div>
    </div>`;
}

function renderLog() {
    const lines = S.data?.log ?? [];
    const query = S.query.trim().toLowerCase();
    const shown = query ? lines.filter(line => line.toLowerCase().includes(query)) : lines;
    return `<div class="page">
        <div class="toolbar">
            <div class="filters"><span class="note">The loader's log, last ${lines.length} lines. Filtered by the search box.</span></div>
            <button class="btn small" data-action="reload">Refresh</button>
        </div>
        <div class="log"><pre>${shown.length ? shown.map(line => {
            const lower = line.toLowerCase();
            const cls = lower.includes(" error ") || lower.startsWith("error") ? "err" : lower.includes(" warn ") ? "warn" : "info";
            return `<span class="ln ${cls}">${esc(line)}</span>`;
        }).join("") : `<span class="ln">${query ? "No lines match the search." : "The log is empty. The loader writes to it while Discord runs."}</span>`}</pre></div>
    </div>`;
}

/* One labelled fact in the "This install" card. Long values such as paths get their own line and a copy button. */
function fact(label, value, copyable = false) {
    const text = value ? String(value) : "";
    return `<div class="fact">
        <div class="k">${esc(label)}</div>
        <div class="val">${text ? `<code>${esc(text)}</code>` : `<span class="note">not seen yet</span>`}${copyable && text ? `<button class="btn small ghost" data-action="copy" data-text="${attr(text)}">Copy</button>` : ""}</div>
    </div>`;
}

function renderSettings() {
    const status = S.data?.status;
    const profiles = S.data?.profiles ?? [];
    const categories = [...new Set((S.data?.plugins ?? []).map(plugin => plugin.category))].sort();
    return `<div class="page">
        <div class="cards settings-cards">
            <div class="card">
                <div class="head"><h3>Profiles</h3><div class="grow"></div><span class="note">${profiles.length} saved</span></div>
                <div class="body">
                    <div class="form">
                        <div class="row">
                            <input type="text" id="profile-name" placeholder="Name this set of plugins" maxlength="48">
                            <button class="btn" data-action="profile-save">Save current</button>
                        </div>
                        <span class="note">Saving snapshots which plugins are on right now. Applying a profile turns everything else off.</span>
                        <div class="profiles">${profiles.length ? profiles.map(profile => `<div class="profile">
                            <div class="grow"><div class="name">${esc(profile.name)}</div><div class="count">${profile.plugins.length} plugin${profile.plugins.length === 1 ? "" : "s"} · ${esc(fmtTime(profile.created_at))}</div></div>
                            <button class="btn small" data-action="profile-apply" data-id="${attr(profile.id)}">Apply</button>
                            <button class="btn small danger" data-action="profile-delete" data-id="${attr(profile.id)}">Delete</button>
                        </div>`).join("") : `<span class="note">No profiles yet. Turn on the plugins you want, then save the set here.</span>`}</div>
                    </div>
                </div>
            </div>
            <div class="card">
                <div class="head"><h3>This install</h3></div>
                <div class="body">
                    <div class="facts">
                        ${fact("Endcord home", S.data?.home, true)}
                        ${fact("Panel version", S.data?.version)}
                        ${fact("Discord", status?.discord?.path, true)}
                        ${fact("Client", status?.state)}
                        ${fact("Fingerprint", status?.discord?.fingerprint)}
                    </div>
                    <div class="row" style="margin-top:14px;display:flex;gap:8px;flex-wrap:wrap">
                        <button class="btn primary" data-action="launch">Start Discord with Endcord</button>
                        <button class="btn" data-action="open-home">Open home folder</button>
                    </div>
                    <p class="note" style="margin-top:12px">The panel only reads and writes files under this folder. It never talks to Discord, and it binds to 127.0.0.1 only.</p>
                </div>
            </div>
        </div>
        <div class="cards">
            <div class="card">
                <div class="head"><h3>Appearance</h3></div>
                <div class="body appear">
                    <div class="appear-row">
                        <div class="grow">
                            <div class="t">Theme</div>
                            <div class="h">Kept in this browser. Discord is not affected.</div>
                        </div>
                        <button class="btn" data-action="theme">Switch to ${S.theme === "dark" ? "light" : "dark"}</button>
                    </div>
                    <div class="appear-row">
                        <div class="grow">
                            <div class="t">Live refresh</div>
                            <div class="h">Reload this page's data every 3 seconds.</div>
                        </div>
                        <label class="switch" title="Live refresh"><input type="checkbox" id="opt-live" ${S.live ? "checked" : ""}><span class="slider"></span></label>
                    </div>
                </div>
            </div>
            <div class="card">
                <div class="head"><h3>Categories</h3></div>
                <div class="body">
                    <div class="hooks">${categories.map(category => `<span class="chip">${esc(CATEGORY_LABELS[category] ?? category)} · ${(S.data?.plugins ?? []).filter(plugin => plugin.category === category).length}</span>`).join("")}</div>
                    <p class="note" style="margin-top:12px">Categories come from each plugin's own definition. A plugin without one lands in Utility.</p>
                </div>
            </div>
        </div>
    </div>`;
}

/* ---------- themes ---------- */

/* A small drawing of a Discord window in a theme's colours, so a theme can be judged before it is applied. Tokens the
   theme leaves unset fall back to Discord's own dark or light values. */
const DISCORD_DEFAULTS = {
    dark: {
        "background-primary": "#313338", "background-secondary": "#2b2d31", "background-tertiary": "#1e1f22",
        "background-floating": "#111214", "background-modifier-selected": "#4e505866", "text-normal": "#dbdee1",
        "text-muted": "#949ba4", "header-primary": "#f2f3f5", "interactive-normal": "#b5bac1", "text-link": "#00a8fc",
        "brand": "#5865f2", "border": "#3f4147",
    },
    light: {
        "background-primary": "#ffffff", "background-secondary": "#f2f3f5", "background-tertiary": "#e3e5e8",
        "background-floating": "#ffffff", "background-modifier-selected": "#74777e3d", "text-normal": "#313338",
        "text-muted": "#5c5e66", "header-primary": "#060607", "interactive-normal": "#4e5058", "text-link": "#006ce7",
        "brand": "#5865f2", "border": "#e1e2e4",
    },
};

function themeColor(theme, token) {
    const base = DISCORD_DEFAULTS[theme?.base === "light" ? "light" : "dark"];
    const value = theme?.colors?.[token];
    return /^#[0-9a-fA-F]{3}([0-9a-fA-F]{3}([0-9a-fA-F]{2})?)?$/.test(value ?? "") ? value : base[token];
}

function themePreview(theme) {
    const c = token => attr(themeColor(theme, token));
    return `<div class="tprev" style="background:${c("background-tertiary")}">
        <div class="tprev-rail">${[0, 1, 2].map(i => `<i style="background:${i === 0 ? c("brand") : c("background-primary")}"></i>`).join("")}</div>
        <div class="tprev-side" style="background:${c("background-secondary")}">
            <b style="background:${c("header-primary")}"></b>
            <span style="background:${c("background-modifier-selected")}"><em style="background:${c("text-normal")}"></em></span>
            <span><em style="background:${c("interactive-normal")}"></em></span>
            <span><em style="background:${c("interactive-normal")}"></em></span>
        </div>
        <div class="tprev-chat" style="background:${c("background-primary")}">
            ${[0, 1].map(i => `<div class="msg"><i style="background:${i ? c("text-link") : c("brand")}"></i><div>
                <b style="background:${c("header-primary")}"></b><em style="background:${c("text-normal")}"></em><em class="short" style="background:${c(i ? "text-link" : "text-muted")}"></em>
            </div></div>`).join("")}
            <div class="tprev-input" style="background:${c("background-secondary")};border-color:${c("border")}"><em style="background:${c("text-muted")}"></em><u style="background:${c("brand")}"></u></div>
        </div>
    </div>`;
}

function themeLoaderNote() {
    const hook = (S.data?.status?.hooks ?? []).find(h => h.name === "theme.colors");
    if (!S.data?.status) return "Applied when Discord starts with Endcord.";
    if (!hook) return "This Discord build hasn't reported theme support yet. The theme is kept and applied once it does.";
    return hook.active ? "Applied by the loader at Discord's start. Restart Discord to switch." : `Not applied: ${hook.problem || "the loader couldn't map the colours on this build"}.`;
}

function renderThemes() {
    const state = S.data?.themes ?? { list: [], tokens: [] };
    const active = state.active;
    const cards = [{ id: null, name: "Discord", description: "Discord's own colours. Nothing is changed.", base: "dark", colors: {}, builtin: true, problems: [] }, ...state.list];
    return `<div class="page">
        <div class="toolbar">
            <div class="filters"><span class="note">${esc(themeLoaderNote())}</span></div>
            <button class="btn small" data-action="theme-import">Import theme…</button>
            <button class="btn small ghost" data-action="theme-folder">Open folder</button>
        </div>
        <div class="themes">${cards.map(theme => {
            const on = (theme.id ?? null) === (active ?? null);
            const set = Object.keys(theme.colors ?? {}).length;
            return `<div class="card theme ${on ? "on" : ""}">
                ${themePreview(theme)}
                <div class="tbody">
                    <div class="tname">${esc(theme.name)} ${on ? `<span class="badge">Active</span>` : ""} ${theme.builtin ? "" : `<span class="badge user">Yours</span>`}</div>
                    <div class="tdesc">${esc(theme.description || (theme.author ? `By ${theme.author}` : ""))}</div>
                    <div class="tmeta">${theme.id === null ? "No changes" : `${set} colour${set === 1 ? "" : "s"} · ${esc(theme.base)} base`}${theme.author && theme.description ? ` · by ${esc(theme.author)}` : ""}</div>
                    ${(theme.problems ?? []).length ? `<div class="warnline tight">${theme.problems.map(esc).join("<br>")}</div>` : ""}
                    <div class="actions">
                        <button class="btn small ${on ? "" : "primary"}" data-action="theme-select" data-id="${attr(theme.id ?? "")}" ${on ? "disabled" : ""}>${on ? "In use" : "Use"}</button>
                        ${theme.builtin ? "" : `<button class="btn small danger" data-action="theme-delete" data-id="${attr(theme.id)}">Delete</button>`}
                    </div>
                </div>
            </div>`;
        }).join("")}</div>
        <div class="card" style="margin-top:18px">
            <div class="head"><h3>Writing a theme</h3></div>
            <div class="body">
                <p class="note" style="margin-top:0">A theme is a JSON file in the themes folder: a name, a <code>base</code> of <code>dark</code> or <code>light</code>, and colours for any of these tokens as <code>#rrggbb</code> or <code>#rrggbbaa</code>. Tokens left out keep Discord's colour.</p>
                <div class="tokens">${(state.tokens ?? []).map(token => `<div><code>${esc(token.name)}</code><span>${esc(token.about)}</span></div>`).join("")}</div>
            </div>
        </div>
    </div>`;
}

/* ---------- updates ---------- */

function renderUpdates() {
    const update = S.data?.update ?? {};
    const check = update.check;
    const staged = update.staged;
    const status = S.data?.status;
    const locators = status?.locators ?? [];
    const missing = locators.filter(locator => !locator.found);
    const loaderVersion = status?.loaderVersion;
    const mismatch = loaderVersion && loaderVersion !== update.current;
    let result;
    if (staged) {
        result = `<div class="upd ok"><div class="big">Version ${esc(staged.version)} is ready</div>
            <p>It goes in the next time Endcord starts Discord. Your plugins, settings and themes are kept.</p>
            <button class="btn primary" data-action="launch">Restart Discord with Endcord</button></div>`;
    } else if (!check) {
        result = `<div class="upd"><div class="big">Not checked yet</div><p>Check to see whether a newer Endcord is out.</p></div>`;
    } else if (check.problem && !check.available) {
        result = `<div class="upd warn"><div class="big">Couldn't check</div><p>${esc(check.problem)}</p><p class="note">Checked ${esc(fmtTime(check.checkedAt))}</p></div>`;
    } else if (check.available) {
        result = `<div class="upd new"><div class="big">${esc(check.latest)} is available</div>
            <p class="note">You have ${esc(check.current)}. Checked ${esc(fmtTime(check.checkedAt))}.</p>
            ${check.notes ? `<pre class="notes">${esc(check.notes)}</pre>` : ""}
            ${check.problem ? `<div class="warnline tight">${esc(check.problem)}</div>` : ""}
            <div class="row-actions">
                <button class="btn primary" data-action="update-download" ${check.archive ? "" : "disabled"}>Download and stage</button>
                ${check.page ? `<button class="btn ghost" data-action="copy" data-text="${attr(check.page)}">Copy release link</button>` : ""}
            </div></div>`;
    } else {
        result = `<div class="upd ok"><div class="big">You're up to date</div><p class="note">${esc(check.current)} is the newest release. Checked ${esc(fmtTime(check.checkedAt))}.</p></div>`;
    }
    return `<div class="page">
        <div class="cards settings-cards">
            <div class="card">
                <div class="head"><h3>Endcord</h3><div class="grow"></div><button class="btn small" data-action="update-check">Check now</button></div>
                <div class="body">${result}</div>
            </div>
            <div class="card">
                <div class="head"><h3>This Discord build</h3></div>
                <div class="body">
                    <div class="facts">
                        ${fact("Panel", update.current)}
                        ${fact("Loader in Discord", loaderVersion)}
                        ${fact("Fingerprint", status?.discord?.fingerprint)}
                        ${fact("Locators", status ? `${locators.length - missing.length} of ${locators.length} found` : "")}
                    </div>
                    ${mismatch ? `<div class="warnline tight" style="margin:12px 0 0">The loader in Discord is ${esc(loaderVersion)} and the panel is ${esc(update.current)}. Restart Discord with Endcord so both are the same.</div>` : ""}
                    ${missing.length ? `<div class="warnline tight" style="margin:12px 0 0">Discord changed since this Endcord was made: ${missing.map(locator => esc(locator.name)).join(", ")} not found. Endcord leaves those parts off rather than guess; an update usually fixes it.</div>` : ""}
                </div>
            </div>
        </div>
        <div class="card" style="margin-top:16px">
            <div class="head"><h3>Where updates come from</h3></div>
            <div class="body">
                <div class="form">
                    <div class="row">
                        <input type="text" id="update-repo" value="${attr(update.repository ?? "")}" placeholder="owner/name on GitHub" spellcheck="false">
                        <button class="btn" data-action="update-settings">Save</button>
                    </div>
                    <div class="appear"><div class="appear-row">
                        <div class="grow"><div class="t">Pre-releases</div><div class="h">Offer betas and release candidates too. Saved with the button above.</div></div>
                        <label class="switch"><input type="checkbox" id="update-pre" ${update.prerelease ? "checked" : ""}><span class="slider"></span></label>
                    </div></div>
                    <span class="note">The panel asks GitHub's public release list over HTTPS with a generic user agent. Downloads are unpacked into the Endcord folder and only Endcord's own files are taken from them.</span>
                </div>
            </div>
        </div>
    </div>`;
}
