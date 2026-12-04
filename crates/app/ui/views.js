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
