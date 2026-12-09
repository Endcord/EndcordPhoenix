// Endcord Phoenix plugin API.
// A plugin is an ES module whose default export is definePlugin({ ... }). Bundle TypeScript to one ES module first.

declare global {
    function definePlugin<S extends SettingsSchema = {}>(plugin: PluginDefinition<S>): PluginDefinition<S>;
    /** While the plugin runs; stopping it clears every timer it set */
    function setTimeout<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): number;
    function setInterval<A extends unknown[]>(callback: (...args: A) => void, delay?: number, ...args: A): number;
    function clearTimeout(id: number): void;
    function clearInterval(id: number): void;
}

export interface Author {
    name: string;
    /** Discord user id */
    id?: string;
}

/** What any setting may also say about how the settings page shows it */
export interface SettingLayout {
    /** A line under the label */
    note?: string;
    /** Faint text in an empty field */
    placeholder?: string;
    /** One of Discord's icons by name (StaffBadge, NitroWheel, BoostGem, Bug, Gift, Quests, Orbs, Calendar, …) */
    icon?: string;
    /** Shown on that page of Endcord's instead of in the plugin's settings (`"profile"`: the Custom Profile page) */
    page?: string;
    /** The section title it goes under on that page */
    section?: string;
    /** Its place: settings come back to the page sorted by key, so give each its place to keep the declared order */
    order?: number;
    /** A change shows fully only after Discord restarts: the page asks for one */
    restartNeeded?: boolean;
    /**
     * What a select's choices are, in the search of a drop-down with many of them ("Search 708 decorations…"). A select
     * on a page shows as buttons up to 4 choices, a drop-down up to 16, and a drop-down with a search above that.
     */
    noun?: string;
}

export type SettingDefinition = SettingLayout & (
    | { type: "boolean"; default: boolean; description: string }
    | { type: "number"; default: number; description: string; min?: number; max?: number }
    | { type: "select"; default: string | number | boolean; description: string; options: { label: string; value: string | number | boolean }[] }
    /** `#rrggbb`, or "" for none: a field that opens a colour picker (a square of shades, a hue bar, an eyedropper, RGB, HSL
     *  and hex numbers, and colours to pick with one click) */
    | { type: "color"; default: string; description: string }
    /** `secret` hides the value in the settings page */
    | { type: "string"; default: string; description: string; secret?: boolean });

export type SettingsSchema = Record<string, SettingDefinition>;

export type SettingValues<S extends SettingsSchema> = { readonly [K in keyof S]: S[K]["default"] };

export type PluginCategory = "messages" | "notifications" | "social" | "servers" | "privacy" | "filters" | "data" | "utility" | "appearance";

export interface PluginDefinition<S extends SettingsSchema = {}> {
    name: string;
    description: string;
    authors: Author[];
    version?: string;
    /** The catalog section this plugin appears under; defaults to `utility` */
    category?: PluginCategory;
    /** Free-form labels; the catalog highlights `popular` and `new` */
    tags?: string[];
    /** Shown before someone turns this on, when the plugin can surprise them */
    warning?: string;
    settings?: S;
    /**
     * Buttons in the plugin's settings; a press calls the handler given to `ctx.ui.onAction(key, …)`. `page` puts one in
     * that page's header instead (`alsoInSettings` keeps it in the settings too), `opens` makes it open that page,
     * `primary` gives it Discord's filled look, and `order` keeps the declared order. On a page whose changes wait for
     * Save (Custom Profile), `saves` saves them first, and the handler runs once the plugin has them.
     */
    actions?: Record<
        string,
        { label: string; description?: string; page?: string; opens?: string; alsoInSettings?: boolean; primary?: boolean; saves?: boolean; order?: number }
    >;
    /** Turning it on or off shows fully only after Discord restarts: the Plugins page asks for one */
    restartNeeded?: boolean;
    /** Everything registered through `ctx` is removed again when the plugin stops */
    start(ctx: PluginContext<S>): void;
    stop?(): void;
}

/** Removes what it was returned for */
export type Dispose = () => void;

export interface PluginContext<S extends SettingsSchema = {}> {
    readonly id: string;
    readonly settings: SettingValues<S>;
    onSettingsChange(listener: (key: keyof S & string, value: unknown) => void): Dispose;
    readonly log: Log;
    readonly storage: Storage;
    readonly gateway: Gateway;
    readonly http: Http;
    readonly commands: Commands;
    readonly discord: DiscordApi;
    readonly ui: Ui;
    readonly net: Net;
}

export interface FetchInit {
    method?: "GET" | "POST" | "HEAD";
    /** Any but Authorization and Cookie */
    headers?: Record<string, string>;
    body?: string;
}

/** HTTPS only, through Windows' WinHTTP, with no cookies or credentials of Discord's; answers up to 8 MB */
export interface Net {
    fetch(url: string, init?: FetchInit): Promise<{ status: number; ok: boolean; text(): Promise<string>; json(): Promise<any> }>;
    /**
     * The answer before it returns, within 2.5 s (throws on a timeout or failure): for a request handler, which can't
     * wait for a promise. Register that handler with `{ slow: true }` so the client waits for it.
     */
    fetchSync(url: string, init?: FetchInit): { status: number; ok: boolean; text(): string; json(): any };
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
    keys(): string[];
}

export interface User {
    id: string;
    username: string;
    global_name?: string | null;
    avatar?: string | null;
    bot?: boolean;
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

/** Gateway events with known payloads; any other event name works too, with an untyped payload */
export interface GatewayEvents {
    MESSAGE_CREATE: Message;
    MESSAGE_UPDATE: Partial<Message> & { id: string; channel_id: string };
    MESSAGE_DELETE: { id: string; channel_id: string; guild_id?: string };
    MESSAGE_DELETE_BULK: { ids: string[]; channel_id: string; guild_id?: string };
    TYPING_START: { channel_id: string; guild_id?: string; user_id: string; timestamp: number };
    PRESENCE_UPDATE: { user: Pick<User, "id">; guild_id?: string; status: string; activities: unknown[] };
    RELATIONSHIP_ADD: { id: string; type: number; user: User };
    RELATIONSHIP_REMOVE: { id: string; type: number };
    /**
     * Endcord's own event, not Discord's: you did something in Discord yourself. `relationships`: added, removed,
     * blocked, accepted or ignored someone; `group_dms`: left or changed a group, closed a DM; `leave_guild`: left a
     * server (told once Phoenix says you left, which can be just after the server's GUILD_DELETE). `at` is in ms.
     */
    ENDCORD_USER_ACTION: { kind: "relationships" | "group_dms" | "leave_guild"; at: number };
}

/** What an intercept hands back to send the event on as a different one; make it with `gateway.retype` */
export interface Retyped {
    readonly type: string;
    readonly payload: unknown;
}

export interface Gateway {
    /** Sees each event after all intercepts ran */
    on<K extends keyof GatewayEvents>(type: K, listener: (payload: GatewayEvents[K]) => void): Dispose;
    on(type: string, listener: (payload: any) => void): Dispose;
    /**
     * Return nothing to keep the payload, a new payload to replace it, null to drop the event, or `retype(...)` to
     * send it on as another event. A retype or a drop ends the intercepts; nothing after it sees the event.
     */
    intercept<K extends keyof GatewayEvents>(type: K, handler: (payload: GatewayEvents[K]) => GatewayEvents[K] | Retyped | null | void): Dispose;
    intercept(type: string, handler: (payload: any) => any): Dispose;
    /**
     * From inside an intercept: send the event on as `type` carrying `payload`, instead of the one that arrived. The
     * client, and `on` listeners, then see `type`. Used to keep a deleted message on screen by turning its
     * MESSAGE_DELETE into a MESSAGE_UPDATE.
     */
    retype<K extends keyof GatewayEvents>(type: K, payload: GatewayEvents[K]): Retyped;
    retype(type: string, payload: unknown): Retyped;
    /**
     * What the client is about to send, as `@send:TYPE`: `VOICE_STATE_UPDATE` (`{ self_mute, self_deaf, self_video }`;
     * a changed `self_mute` goes out) and `ATTACHMENT` (`{ filename, uploaded_filename }`; a changed `filename` is the
     * name the file is posted under). Return a changed payload, or nothing.
     */
    onSend(type: "VOICE_STATE_UPDATE" | "ATTACHMENT" | string, handler: (payload: any) => any): Dispose;
}

/**
 * "/channels/:id/messages", "/guilds/*", a RegExp, or one of those with a method. `slow: true` on a request route: the
 * handler fetches something first (`net.fetchSync`), so the client waits up to 3 s for it instead of 250 ms.
 */
export type Route = string | RegExp | { method?: string; path: string | RegExp; slow?: boolean };

/** Paths are without the /api/vN prefix. Headers are never shown to plugins. */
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

export interface Http {
    /** Return nothing to send it as is, a changed request to send that instead, or false to block it */
    onRequest(route: Route, handler: (request: RequestView) => RequestView | false | void): Dispose;
    /** Return nothing to keep the answer, or the fields to change */
    onResponse(route: Route, handler: (response: ResponseView) => Partial<Omit<ResponseView, "request">> | void): Dispose;
}

export interface CommandOption {
    name: string;
    description: string;
    type: "string" | "number" | "boolean" | "user" | "channel";
    required?: boolean;
}

export interface Command {
    name: string;
    description: string;
    options?: CommandOption[];
    /**
     * Typed as "/name words": the words fill the options in order, the last string option takes the rest. Text returned
     * is sent as the message; nothing returned sends the text as typed.
     */
    execute(args: Record<string, unknown>, where: { channelId: string; guildId?: string }): string | { content: string } | void;
}

export interface Commands {
    register(command: Command): Dispose;
}

export interface DiscordApi {
    /** The signed-in user, or null before the client has one (it arrives with READY) */
    me(): User | null;
    /** The channel you last typed in: Endcord's best idea of the one you are looking at */
    currentChannel(): string | null;
    /** Sent as the signed-in user. Not available on Phoenix yet: the promise is rejected. */
    request(request: { method?: string; path: string; body?: unknown }): Promise<{ status: number; body: unknown }>;
}

/** A pet drawn on a 16-pixel grid: one letter per colour, "." see-through, facing right */
export interface PixelPet {
    kind: "pixel";
    /** What other pets follow it by */
    id: string;
    palette: Record<string, string>;
    frames: Record<"run1" | "run2" | "sit" | "sleep1" | "sleep2", string[]>;
    /** Ids of the pets it follows, the first one showing wins; the pointer when none is */
    follows: string[];
    /** Page pixels a tick (ten ticks a second) */
    speed: number;
    /** Ticks of sitting before it falls asleep */
    sleepAfter: number;
}

/** oneko.js's cat (id `oneko`), from its sprite sheet */
export interface OnekoPet {
    kind: "oneko";
}

export interface Ui {
    /** A Windows notification titled with the plugin's name; it is written to the log too */
    toast(text: string): void;
    /** A pet that walks over Discord's window while the plugin runs */
    pet(spec: PixelPet | OnekoPet): Dispose;
    /** Puts text on the clipboard */
    copy(text: string): void;
    /** Opens an https link, or an app's own link (never a file, a script or a shell location) */
    open(url: string): void;
    /** Plays the sound at an https address, volume 0 to 100 */
    playSound(url: string, volume?: number): void;
    /** Sets Discord's window title while the plugin runs; "" gives Discord's back */
    setTitle(title: string): void;
    /** Holds F1 … F12 back from Discord's window while the plugin runs; throws for another key */
    blockKey(key: string): Dispose;
    /** Lays fields over every user object with this id ("@me" for you) Discord receives, and over profiles */
    overrideUser(user: string, fields: Record<string, unknown>): Dispose;
    /**
     * A stand-in hash for a picture at an https address: put it where Discord expects an avatar, banner or badge icon
     * hash, and the picture loads there. Null for an address that can't be one. Forgotten when the plugin stops.
     */
    image(url: string): string | null;
    /**
     * Called when the plugin's settings button `key` (from `actions`) is pressed. `"saved"` is called after a page whose
     * changes wait for Save (Custom Profile) saved the plugin's settings, once the plugin has them.
     */
    onAction(key: string, handler: () => void): Dispose;
}
