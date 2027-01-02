// Endcord Phoenix plugin API.
// A plugin is an ES module whose default export is definePlugin({ ... }). Bundle TypeScript to one ES module first.

declare global {
    function definePlugin<const S extends SettingsSchema = {}>(plugin: PluginDefinition<S> & { settings?: CheckedSettings<S> }): PluginDefinition<S>;
    /** Cleared when the plugin stops */
    function setTimeout<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): number;
    function setInterval<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): number;
    function clearTimeout(id: number): void;
    function clearInterval(id: number): void;
    interface Console extends Log {
        log(...values: unknown[]): void;
        debug(...values: unknown[]): void;
    }
    var console: Console;
}

export interface Author {
    name: string;
    /** Discord user id */
    id?: string;
}

/** How the settings page shows a setting */
export interface SettingLayout {
    /** A line under the label */
    note?: string;
    /** Faint text in an empty field */
    placeholder?: string;
    /** A Discord icon by name, e.g. StaffBadge, NitroWheel, BoostGem, Bug, Gift, Quests, Orbs, Calendar */
    icon?: string;
    /** A lowercase page id (`rules`, `advanced`, etc.) names a dedicated page inside this plugin's settings. */
    page?: string;
    /** Section title on a dedicated page */
    section?: string;
    /** Position on the page. Settings otherwise come back sorted by key, so set this to keep the declared order */
    order?: number;
    /** A change takes full effect only after Discord restarts, so the page asks for one */
    restartNeeded?: boolean;
    /**
     * What a select's choices are called, for its search ("Search 708 decorations…"). On a page, a select shows as
     * buttons up to 4 choices, a drop-down up to 16, and a drop-down with a search above that.
     */
    noun?: string;
}

export type SettingDefinition = SettingLayout & (
    | { type: "boolean"; default: boolean; description: string }
    | { type: "number"; default: number; description: string; min?: number; max?: number }
    | { type: "select"; default: string | number | boolean; description: string; options: readonly { label: string; value: string | number | boolean }[] }
    /** `#rrggbb`, or "" for none. Shown as a field that opens a colour picker */
    | { type: "color"; default: string; description: string }
    /** `secret` masks the value in the settings UI, including while typing, and in the plugin's log lines. */
    | { type: "string"; default: string; description: string; secret?: boolean }
    /** Text with up to 20 lines and 2000 characters. Shift+Enter adds a line; Enter finishes typing. */
    | { type: "multiline"; default: string; description: string }
    /** Masked single-line text and log redaction. Stored in the plugin's settings file, not a credential vault. */
    | { type: "password"; default: string; description: string });

export type SettingsSchema = Record<string, SettingDefinition>;

export type SettingValue<T extends SettingDefinition> =
    T extends { type: "boolean" } ? boolean :
    T extends { type: "number" } ? number :
    T extends { type: "select"; options: readonly { value: infer V }[] } ? V : string;
export type CheckedSettings<S extends SettingsSchema> = {
    [K in keyof S]: S[K] extends { type: "select"; options: readonly { value: infer V }[]; default: infer D }
        ? D extends V ? S[K] : never
        : S[K]
};
export type SettingValues<S extends SettingsSchema> = { readonly [K in keyof S]: SettingValue<S[K]> };
export type SettingChange<S extends SettingsSchema> = { [K in keyof S & string]: [key: K, value: SettingValue<S[K]>] }[keyof S & string];

/**
 * What a plugin may reach beyond settings, storage, the log, timers and `discord.me`/`currentChannel`.
 * - `gateway-read`: `gateway.on`
 * - `gateway-write`: `gateway.intercept`, `gateway.onSend`
 * - `ui-actions`: commands, toasts, menus, settings actions, title, held keys, pets and sound playback
 * - `gateway`: legacy combined capability (API version 1 only)
 * - `state`: `state.get`, `state.list`, `state.info` (observed client metadata; no messages)
 * - `requests`: `http.onRequest`, `http.onResponse`
 * - `discord-api`: `discord.request` (built-in Custom Profile, explicit opt-in, #profiles only)
 * - `net`: `net.fetch`, `net.fetchSync`, `ui.playSound` (it downloads the sound)
 * - `users`: `ui.overrideUser`, `ui.image`
 * - `clipboard`: `ui.copy`
 * - `open`: `ui.open`
 */
export type Permission = "gateway" | "gateway-read" | "gateway-write" | "ui-actions" | "state" | "requests" | "discord-api" | "net" | "users" | "clipboard" | "open";

export type PluginCategory = "messages" | "notifications" | "social" | "servers" | "privacy" | "filters" | "data" | "utility" | "appearance";

export type PluginUiNoticeStyle = "info" | "success" | "warning" | "error";
export type PluginUiNode =
    | { type: "heading" | "text" | "code"; text: string }
    | { type: "notice" | "badge"; text: string; style?: PluginUiNoticeStyle }
    | { type: "list"; items: readonly string[]; ordered?: boolean }
    | { type: "key-value"; rows: readonly { key: string; value: string }[] }
    | { type: "card"; title: string; nodes: readonly PluginUiNode[] }
    | { type: "setting" | "button"; key: string }
    | { type: "stepper"; key: string; step?: number }
    | { type: "button-group"; label: string; keys: readonly string[] };
export interface PluginUiPage {
    id: string;
    title: string;
    nodes: readonly PluginUiNode[];
}
export interface PluginUi {
    pages: readonly PluginUiPage[];
}

export interface PluginDefinition<S extends SettingsSchema = {}> {
    name: string;
    description: string;
    authors: Author[];
    version?: string;
    /** Use 2 for separate gateway and UI capabilities. Omit only for older plugins. */
    apiVersion?: 1 | 2;
    /** Bounded declarative layout for the plugin's own settings pages. */
    ui?: PluginUi;
    /** Catalog section. Defaults to `utility` */
    category?: PluginCategory;
    /** Free-form labels. The catalog marks `popular` and `new` */
    tags?: string[];
    /** Shown before the plugin is turned on, for a plugin that can surprise people */
    warning?: string;
    settings?: S;
    /**
     * Buttons in the plugin's settings. A press calls the handler given to `ctx.ui.onAction(key, …)`. `page` moves the
     * button to that plugin page's header (`alsoInSettings` keeps it in the settings too). `opens` navigates to a page
     * declared by this plugin. `primary` gives supported header buttons Discord's filled look; `order` keeps the
     * declared order. `saves` writes that plugin's drafts first, then the handler runs once the plugin has them.
     */
    actions?: Record<
        string,
        { label: string; description?: string; page?: string; opens?: string; alsoInSettings?: boolean; primary?: boolean; saves?: boolean; order?: number }
    >;
    /** Turning the plugin on or off takes full effect only after Discord restarts, so the Plugins page asks for one */
    restartNeeded?: boolean;
    /** Shown in the plugin's settings. Read when the plugin loads; without it the plugin gets only what needs none */
    permissions?: Permission[];
    /** Exact lowercase HTTPS host names for external net.fetch; no wildcards, URLs or IP literals. User approved. */
    networkHosts?: string[];
    /** The oldest Endcord it runs on, like "0.2.0". An older one refuses to load it */
    minEndcord?: string;
    /** Where it runs. Left out, everywhere */
    platforms?: ("windows" | "linux" | "macos" | "android" | "ios")[];
    /** Plugin ids that change the same thing in a way that doesn't combine with this one. Turning one on turns the others off */
    conflicts?: string[];
    /** Everything registered through `ctx` is removed when the plugin stops */
    start(ctx: PluginContext<S>): void;
    stop?(): void;
}

/** Undoes the registration that returned it */
export type Dispose = () => void;

export interface PluginContext<S extends SettingsSchema = {}> {
    readonly id: string;
    /** Where it runs: "windows", "linux", "macos", "android" or "ios" */
    readonly platform: "windows" | "linux" | "macos" | "android" | "ios";
    /** This Endcord's version, like "0.1.0" */
    readonly endcordVersion: string;
    /** The language Endcord's pages are in ("en", "tr", "ru", "es" or "fr"), read each time so a change shows at once */
    readonly language: string;
    readonly settings: SettingValues<S>;
    onSettingsChange(listener: (...change: SettingChange<S>) => void): Dispose;
    readonly log: Log;
    readonly storage: Storage;
    readonly gateway: Gateway;
    readonly state: ClientState;
    readonly media: Media;
    readonly http: Http;
    readonly commands: Commands;
    readonly discord: DiscordApi;
    readonly ui: Ui;
    readonly net: Net;
}

/**
 * Requires `state`. Best-effort, bounded snapshots of gateway metadata seen by the engine before plugin interceptors,
 * including guild members and roles. State resets on a new READY; absent data is not proof of absence. No message
 * bodies, topics, permission bitfields, credentials or live API calls. Entries are independent copies and cannot modify
 * native Discord state.
 */
export interface ClientState {
    /** Presence and voice use `guildId:userId` keys, or `@me:userId` when no guild ID was supplied. */
    get<K extends StateKind>(kind: K, key: string): StateRecords[K] | null;
    /** Pages sorted by key; use the returned next cursor as after. Maximum 128 entries per page. */
    list<K extends StateKind>(kind: K, options?: { after?: string | null; limit?: number; guildId?: string }): StatePage<K>;
    info(): { ready: boolean; counts: Record<StateKind, number>; truncated: StateKind[] };
}
export type StateKind = keyof StateRecords;
export interface StatePage<K extends StateKind> { entries: StateRecords[K][]; next: string | null }
export interface StateRecords {
    guild: {
        key: string;
        id: string;
        name?: string | null;
        icon?: string | null;
        owner_id?: string | null;
        unavailable?: boolean;
        premium_tier?: number;
        verification_level?: number;
        nsfw_level?: number;
        default_message_notifications?: number;
        explicit_content_filter?: number;
        afk_timeout?: number;
        member_count?: number;
    };
    channel: {
        key: string;
        id: string;
        guild_id?: string | null;
        parent_id?: string | null;
        name?: string | null;
        type?: number;
        nsfw?: boolean;
        position?: number;
        rate_limit_per_user?: number;
        bitrate?: number;
        user_limit?: number;
        flags?: number;
        last_message_id?: string | null;
        archived?: boolean;
        locked?: boolean;
        pinned?: boolean;
    };
    user: {
        key: string;
        id: string;
        username?: string | null;
        global_name?: string | null;
        avatar?: string | null;
        discriminator?: string | null;
        banner?: string | null;
        bot?: boolean;
        system?: boolean;
        accent_color?: number;
        public_flags?: number;
        premium_type?: number;
    };
    relationship: { key: string; user_id: string; type: number };
    presence: { key: string; user_id: string; guild_id: string | null; status: "online" | "offline" | "idle" | "dnd" | "invisible" };
    voice: { key: string; user_id: string; guild_id: string | null; channel_id: string; mute?: boolean; deaf?: boolean; self_mute?: boolean; self_deaf?: boolean; self_video?: boolean; self_stream?: boolean; suppress?: boolean };
    /** Guild members use `guildId:userId` keys. `guildId` may filter list() results. */
    member: {
        key: string;
        user_id: string;
        guild_id: string;
        nick?: string | null;
        avatar?: string | null;
        roles?: string[];
        pending?: boolean;
        deaf?: boolean;
        mute?: boolean;
        flags?: number;
    };
    /** Guild roles use `guildId:roleId` keys. `guildId` may filter list() results. */
    role: {
        key: string;
        id: string;
        guild_id: string;
        name?: string | null;
        color?: number;
        position?: number;
        flags?: number;
        mentionable?: boolean;
        hoist?: boolean;
        managed?: boolean;
    };
}

/** Bounded in-memory image work: static images up to 512×512, encoded data up to 2 MiB. */
export interface Media {
    decodePng(bytes: Uint8Array): RgbaImage;
    decodeJpeg(bytes: Uint8Array): RgbaImage;
    decodeWebp(bytes: Uint8Array): RgbaImage;
    /** A single static frame only. */
    decodeGif(bytes: Uint8Array): RgbaImage;
    encodePng(image: RgbaImage): Uint8Array;
    /** A single GIF frame with a bounded palette and binary transparency. */
    encodeGif(image: RgbaImage): Uint8Array;
    /** Returns a copy with the given rectangle painted in RGBA. */
    fillRect(image: RgbaImage, x: number, y: number, width: number, height: number, color: Uint8Array): RgbaImage;
    /** Printable ASCII, up to 64 characters, bitmap scale 1 to 8; returns a copy. */
    drawText(image: RgbaImage, x: number, y: number, text: string, scale: number, color: Uint8Array): RgbaImage;
}
export interface RgbaImage {
    width: number;
    height: number;
    /** Row-major, four bytes per pixel (red, green, blue, alpha). Owned by the calling plugin. */
    rgba: Uint8Array;
}

export interface FetchInit {
    method?: "GET" | "POST" | "HEAD";
    /** Only permitted non-credential headers; authorization, cookies, proxy and host overrides are refused. */
    headers?: Record<string, string>;
    body?: string;
}

/** Needs `net`. HTTPS only, through WinHTTP on Windows and curl elsewhere, never with Discord's cookies or credentials. Answers up to 8 MB */
export interface Net {
    fetch(url: string, init?: FetchInit): Promise<FetchResponse>;
    /**
     * Returns the answer directly, within 2.5 s, and throws on a timeout or failure. For request handlers, which can't
     * wait for a promise. Register the handler with `{ slow: true }` so the client waits for it.
     */
    fetchSync(url: string, init?: FetchInit): SyncFetchResponse;
}

export interface FetchResponse {
    readonly status: number;
    readonly ok: boolean;
    text(): Promise<string>;
    /** Parses JSON but does not validate its shape. */
    json<T = unknown>(): Promise<T>;
}
export interface SyncFetchResponse {
    readonly status: number;
    readonly ok: boolean;
    text(): string;
    /** Parses JSON but does not validate its shape. */
    json<T = unknown>(): T;
}

export interface Log {
    info(...values: unknown[]): void;
    warn(...values: unknown[]): void;
    error(...values: unknown[]): void;
}

/** Per-plugin JSON storage, kept across restarts */
export interface Storage {
    get<T = unknown>(key: string): T | undefined;
    set(key: string, value: unknown): void;
    delete(key: string): void;
    /** Remove every key, in memory and on disk. Restores the previous values if saving fails */
    clear(): void;
    keys(): string[];
}

export interface User {
    id: string;
    username: string;
    global_name?: string | null;
    avatar?: string | null;
    bot?: boolean;
    system?: boolean;
    discriminator?: string | null;
    banner?: string | null;
    accent_color?: number | null;
    public_flags?: number;
    premium_type?: number;
}

export interface Message {
    id: string;
    channel_id: string;
    guild_id?: string;
    author: User;
    content: string;
    timestamp: string;
    edited_timestamp?: string | null;
    attachments: unknown[];
    embeds: unknown[];
    [field: string]: unknown;
}

export interface ChannelEvent {
    id: string;
    guild_id?: string | null;
    parent_id?: string | null;
    name?: string | null;
    type?: number;
    [field: string]: unknown;
}
export interface RoleEvent {
    id: string;
    name?: string;
    color?: number;
    position?: number;
    [field: string]: unknown;
}
export interface GuildEvent {
    id: string;
    name?: string;
    unavailable?: boolean;
    channels?: ChannelEvent[];
    threads?: ChannelEvent[];
    roles?: RoleEvent[];
    [field: string]: unknown;
}
export interface GuildMember {
    user?: Pick<User, "id"> & Partial<User>;
    user_id?: string;
    nick?: string | null;
    roles?: string[];
    [field: string]: unknown;
}

export interface MemberEvent extends GuildMember {
    guild_id: string;
}

/** Known fields in gateway payloads, with private fields removed. Other events require narrowing their payload. */
export interface GatewayEvents {
    READY: { user?: User; guilds?: GuildEvent[]; private_channels?: ChannelEvent[]; [field: string]: unknown };
    RESUMED: { [field: string]: unknown };
    GUILD_CREATE: GuildEvent;
    GUILD_UPDATE: GuildEvent;
    GUILD_DELETE: { id: string; unavailable?: boolean };
    CHANNEL_CREATE: ChannelEvent;
    CHANNEL_UPDATE: ChannelEvent;
    CHANNEL_DELETE: ChannelEvent;
    THREAD_CREATE: ChannelEvent;
    THREAD_UPDATE: ChannelEvent;
    THREAD_DELETE: ChannelEvent;
    THREAD_LIST_SYNC: { guild_id: string; channel_ids?: string[]; threads: ChannelEvent[]; [field: string]: unknown };
    GUILD_MEMBER_ADD: MemberEvent;
    GUILD_MEMBER_UPDATE: MemberEvent;
    GUILD_MEMBER_REMOVE: MemberEvent;
    GUILD_MEMBERS_CHUNK: { guild_id: string; members: GuildMember[]; chunk_index?: number; chunk_count?: number; [field: string]: unknown };
    GUILD_ROLE_CREATE: { guild_id: string; role: RoleEvent };
    GUILD_ROLE_UPDATE: { guild_id: string; role: RoleEvent };
    GUILD_ROLE_DELETE: { guild_id: string; role_id: string };
    USER_UPDATE: User;
    VOICE_STATE_UPDATE: { user_id: string; guild_id?: string | null; channel_id?: string | null; mute?: boolean; deaf?: boolean; self_mute?: boolean; self_deaf?: boolean; self_video?: boolean; self_stream?: boolean; suppress?: boolean; [field: string]: unknown };
    MESSAGE_CREATE: Message;
    MESSAGE_UPDATE: Partial<Message> & { id: string; channel_id: string };
    MESSAGE_DELETE: { id: string; channel_id: string; guild_id?: string };
    MESSAGE_DELETE_BULK: { ids: string[]; channel_id: string; guild_id?: string };
    TYPING_START: { channel_id: string; guild_id?: string; user_id: string; timestamp: number };
    PRESENCE_UPDATE: { user?: Pick<User, "id">; user_id?: string; guild_id?: string | null; status: string; activities?: unknown[] };
    RELATIONSHIP_ADD: { id: string; type: number; user: User };
    RELATIONSHIP_UPDATE: { id: string; type: number; user?: User };
    RELATIONSHIP_REMOVE: { id: string; type?: number };
    /**
     * Endcord's own event: you did something in Discord yourself. `relationships` is adding, removing, blocking,
     * accepting or ignoring someone. `group_dms` is leaving or changing a group, or closing a DM. `leave_guild` is
     * leaving a server, sent once Phoenix confirms it, which can be just after the server's GUILD_DELETE. `at` is in ms.
     */
    ENDCORD_USER_ACTION: { kind: "relationships" | "group_dms" | "leave_guild"; at: number };
}

/** Returned from an intercept to send the event on as another one. Made by `gateway.retype` */
export interface Retyped {
    readonly type: string;
    readonly payload: unknown;
}

export interface OutboundGatewayEvents {
    VOICE_STATE_UPDATE: { self_mute: boolean; self_deaf: boolean; self_video: boolean };
    ATTACHMENT: { filename: string; uploaded_filename: string | null };
}
export type GatewayPayload<K extends string> = K extends keyof GatewayEvents ? GatewayEvents[K] : unknown;
export type OutboundPayload<K extends string> = K extends keyof OutboundGatewayEvents ? OutboundGatewayEvents[K] : unknown;

/** Observation needs gateway-read; intercept/onSend need gateway-write (legacy gateway grants both). */
export interface Gateway {
    /** Sees each event after every intercept has run */
    on<K extends string>(type: K, listener: (payload: GatewayPayload<K>) => void): Dispose;
    /**
     * Return nothing to keep the payload, a new payload to replace it, null to drop the event, or `retype(...)` to send
     * it on as another event. A retype or a drop ends the intercepts, and nothing after it sees the event.
     */
    intercept<K extends string>(type: K, handler: (payload: GatewayPayload<K>) => GatewayPayload<NoInfer<K>> | Retyped | null | void): Dispose;
    /**
     * Inside an intercept, sends the event on as `type` with `payload`. The client and `on` listeners then see `type`.
     * Turning a MESSAGE_DELETE into a MESSAGE_UPDATE this way keeps a deleted message on screen.
     */
    retype<K extends string>(type: K, payload: GatewayPayload<NoInfer<K>> & object): Retyped;
    /**
     * What the client is about to send, as `@send:TYPE`. `VOICE_STATE_UPDATE` carries `{ self_mute, self_deaf,
     * self_video }`, and a changed `self_mute` goes out. `ATTACHMENT` carries `{ filename, uploaded_filename }`, and a
     * changed `filename` is the name the file is posted under. Return a changed payload, or nothing.
     */
    onSend<K extends string>(type: K, handler: (payload: OutboundPayload<K>) => Partial<OutboundPayload<NoInfer<K>>> | void): Dispose;
}

/**
 * "/channels/:id/messages", "/channels/:id/messages/:id", "/guilds/*", a RegExp, or one of those with a method.
 * New messages use `POST /channels/:id/messages`; edits use `PATCH /channels/:id/messages/:id`. Set `slow: true` on
 * a request route whose handler fetches something first (`net.fetchSync`), and the client waits up to 3 s for it
 * instead of 250 ms.
 */
export type Route = string | RegExp | { method?: string; path: string | RegExp; slow?: boolean };

/** Paths have no /api/vN prefix. Plugins never see headers */
export interface RequestView {
    method: string;
    path: string;
    query: Record<string, string>;
    body: unknown;
}

export interface ResponseView {
    status: number;
    body: unknown;
    request: { method: string; path: string };
}

/** Needs `requests` */
export interface Http {
    /**
     * Return nothing to send it as is, a changed request to send that instead, or false/null to block it. A new message
     * (`POST /channels/:id/messages`) can be held back; an edit (`PATCH /channels/:id/messages/:id`) is left unchanged,
     * since its content is already being built for Discord.
     */
    onRequest(route: Route, handler: (request: RequestView) => RequestView | false | null | void): Dispose;
    /** Return nothing to keep the answer, or the fields to change. Currently runs for opened profiles only */
    onResponse(route: Route, handler: (response: ResponseView) => Partial<Omit<ResponseView, "request">> | void): Dispose;
}

export interface CommandOption {
    name: string;
    description: string;
    type: "string" | "number" | "boolean" | "user" | "channel";
    required?: boolean;
}

export type CommandValue<T extends CommandOption["type"]> = T extends "number" ? number : T extends "boolean" ? boolean : string;
export type CommandArgs<O extends readonly CommandOption[]> =
    { [P in O[number] as P extends { required: true } ? P["name"] : never]: CommandValue<P["type"]> } &
    { [P in O[number] as P extends { required: true } ? never : P["name"]]?: CommandValue<P["type"]> };
export interface CommandLocation {
    channelId: string;
    guildId?: string;
}
export interface Command<O extends readonly CommandOption[] = readonly CommandOption[]> {
    name: string;
    description: string;
    options?: O;
    /**
     * Typed as "/name words". The words fill the options in order, and the last string option takes the rest. Returned
     * text is sent as the message. Return an empty string to hold it back, or nothing to send the text as typed.
     */
    execute(args: CommandArgs<O>, where: CommandLocation): string | { content: string } | null | void;
}

export interface Commands {
    register<const O extends readonly CommandOption[] = readonly []>(command: Command<O>): Dispose;
}

export interface DiscordApi {
    /** The signed-in user, or null until READY */
    me(): User | null;
    /** The channel you last typed in, Endcord's best guess at the one you're looking at */
    currentChannel(): string | null;
    /** Needs `discord-api`, limited to the built-in Custom Profile and the Endcord #profiles channel with explicit consent */
    request(request: { method?: string; path: string; body?: unknown }): Promise<{ status: number; body: unknown }>;
}

/** A pet drawn on a 16-pixel grid, one letter per colour and "." for see-through, facing right */
export interface PixelPet {
    kind: "pixel";
    /** Other pets follow it by this id */
    id: string;
    palette: Record<string, string>;
    frames: Record<"run1" | "run2" | "sit" | "sleep1" | "sleep2", string[]>;
    /** Ids of pets to follow. The first one showing wins, and the pointer when none is */
    follows: string[];
    /** Page pixels per tick, at ten ticks a second */
    speed: number;
    /** Ticks of sitting before it falls asleep */
    sleepAfter: number;
}

/** oneko.js's cat (id `oneko`), from its sprite sheet */
export interface OnekoPet {
    kind: "oneko";
}

export interface CosmeticDecoration {
    asset?: string | null;
    sku_id?: string | null;
    expires_at?: string | null;
}
export interface CosmeticNameplate extends CosmeticDecoration {
    label?: string | null;
    palette?: string | null;
}
export interface CosmeticUserFields {
    username?: string | null;
    global_name?: string | null;
    avatar?: string | null;
    banner?: string | null;
    accent_color?: number | null;
    public_flags?: number;
    member_since?: number;
    premium_type?: 0 | 1 | 2 | 3;
    avatar_decoration_data?: CosmeticDecoration | null;
    collectibles?: { nameplate?: CosmeticNameplate | null } | null;
    display_name_styles?: { font_id?: number; effect_id?: number; colors?: readonly number[] } | null;
}
export type MessageMenuTarget = { id: string; channelId: string };

export interface Ui {
    /** A desktop notification titled with the plugin's name; its text is not logged. */
    toast(text: string): void;
    /** A pet that walks over Discord's window while the plugin runs, on supported Windows builds */
    pet(spec: PixelPet | OnekoPet): Dispose;
    /** Needs `clipboard`. Puts text on the clipboard */
    copy(text: string): void;
    /**
     * Legacy convenience API for the native message menu on supported Windows/Linux builds. Returns a no-op disposer if unavailable.
     */
    messageMenu(label: string, handler: (message: MessageMenuTarget) => void): Dispose;
    /** Null when the native menu isn't available. Optional channels limit where the item appears. */
    contextMenu(surface: "message", item: { label: string; channels?: string[] }, handler: (message: MessageMenuTarget) => void): Dispose | null;
    /** These surfaces have no verified native builder. The handler is never called. */
    contextMenu(surface: "user" | "channel" | "guild" | "server" | "role" | "image" | "attachment" | "activity" | "picker", item: { label: string }, handler: (target: never) => void): null;
    /** Needs `open`. Opens an https link or an app's own link, never a file, script or shell location */
    open(url: string): void;
    /** Needs `net`. Plays the sound at an https address, volume 0 to 100 */
    playSound(url: string, volume?: number): void;
    /** Sets Discord's window title on supported Windows builds. "" gives Discord's back */
    setTitle(title: string): void;
    /** Keeps F1 to F12 from reaching Discord's window while the plugin runs. Throws for any other key */
    blockKey(key: string): Dispose;
    /**
     * Needs `users`. Overrides only allowlisted cosmetic fields on each user object with this id ("@me" for you) that Discord receives, and on profiles.
     * `member_since` (Unix ms) isn't a Discord field: it changes the Member Since date on the user's profile.
     */
    overrideUser(user: string, fields: CosmeticUserFields): Dispose;
    /**
     * Needs `users`. A stand-in hash for a picture at an https address. Put it where Discord expects an avatar, banner or badge icon
     * hash and the picture loads there. Null for an address that can't be one. Forgotten when the plugin stops.
     */
    image(url: string): string | null;
    /**
     * Called when the button `key` from `actions` is pressed. `"saved"` is called after a page that waits for Save
     * (Custom Profile) has saved the plugin's settings, once the plugin has them.
     */
    onAction(key: string, handler: () => void): Dispose;
}
