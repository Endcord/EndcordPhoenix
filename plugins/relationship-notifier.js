// Relationship Notifier: tells you when a friend removes you, a friend request you got is taken back, or you are
// removed from a server or a group chat, as Endcord's RelationshipNotifier does. What you remove yourself isn't told:
// the loader says when you act on a friend, a group or a server (ENDCORD_USER_ACTION), where Endcord's version marks
// the id. It also keeps, per account, the servers, groups and friends you had, so the next start can tell what was
// lost while Discord was closed.
//
// The notifications are Windows notifications. Names come from what Discord sent this session; a friend it never
// named shows as their id.

const FRIEND = 1;
const BLOCKED = 2;
const INCOMING_REQUEST = 3;
const OUTGOING_REQUEST = 4;
const GROUP_DM = 3;
/// How long after you acted a removal counts as yours
const YOURS_FOR = 5000;
/// Phoenix shows "You have left the server" once leaving is done, which can be just after the server's removal
/// arrives: a server's removal waits this long before it is told
const SERVER_WAIT = 3000;

export default definePlugin({
    name: "Relationship Notifier",
    description: "Notifies you when a friend, group chat, or server removes you.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "2.0.0",
    category: "social",
    tags: ["popular", "Friends", "Notifications"],
    settings: {
        offlineRemovals: { type: "boolean", default: true, description: "Notify you when starting discord if you were removed while offline." },
        friends: { type: "boolean", default: true, description: "Notify when a friend removes you" },
        friendRequestCancels: { type: "boolean", default: true, description: "Notify when a friend request is cancelled" },
        servers: { type: "boolean", default: true, description: "Notify when removed from a server" },
        groups: { type: "boolean", default: true, description: "Notify when removed from a group chat" }
    },
    start(ctx) {
        // id -> { id, name }
        const guilds = new Map();
        const groups = new Map();
        // Servers Discord says are down, which aren't left
        const unavailable = new Set();
        // id -> relationship type, and what each user is called
        const relationships = new Map();
        const users = new Map();
        let friends = { friends: [], requests: [] };
        let me = null;
        // When you last acted on each kind, from the loader
        const acted = { relationships: 0, group_dms: 0, leave_guild: 0 };

        const notify = text => ctx.ui.toast(text);
        const yours = (kind, at = Date.now()) => Math.abs(at - acted[kind]) < YOURS_FOR;

        const uniqueName = user => {
            if (!user) return null;
            return user.discriminator && user.discriminator !== "0" ? `${user.username}#${user.discriminator}` : user.username;
        };
        const learn = user => {
            if (user?.id && user.username) users.set(String(user.id), uniqueName(user));
        };
        const nameOf = id => users.get(String(id)) ?? String(id);

        const key = what => `${what}-${me}`;
        const save = (what, value) => {
            if (me) ctx.storage.set(key(what), value);
        };

        const guildOf = guild => ({ id: String(guild.id), name: guild.properties?.name ?? guild.name ?? String(guild.id) });
        const groupOf = (channel, recipients) => ({
            id: String(channel.id),
            name: channel.name || recipients.map(user => user.username).filter(Boolean).join(", ")
        });

        const syncGuilds = () => save("guilds", [...guilds.values()]);
        const syncGroups = () => save("groups", [...groups.values()]);
        const syncFriends = () => {
            friends = { friends: [], requests: [] };
            for (const [id, type] of relationships) {
                if (type === FRIEND) friends.friends.push(id);
                else if (type === INCOMING_REQUEST) friends.requests.push(id);
            }
            // Names go with them, since Phoenix can't look a user up later
            const names = {};
            for (const id of [...friends.friends, ...friends.requests]) names[id] = nameOf(id);
            save("friends", { ...friends, names });
        };

        const recipientsOf = (channel, byId) => {
            if (Array.isArray(channel.recipients)) return channel.recipients;
            return (channel.recipient_ids ?? []).map(id => byId.get(String(id)) ?? { id, username: nameOf(id) });
        };

        // Everything as READY has it, then what was lost while Discord was closed
        const syncAndRunChecks = ready => {
            me = ready.user?.id ? String(ready.user.id) : null;
            if (!me) return;
            const byId = new Map();
            for (const user of ready.users ?? []) {
                learn(user);
                byId.set(String(user.id), user);
            }
            const oldGuilds = new Map((ctx.storage.get(key("guilds")) ?? []).map(guild => [guild.id, guild]));
            const oldGroups = new Map((ctx.storage.get(key("groups")) ?? []).map(group => [group.id, group]));
            const oldFriends = ctx.storage.get(key("friends"));

            guilds.clear();
            unavailable.clear();
            for (const guild of ready.guilds ?? []) {
                if (guild.unavailable) unavailable.add(String(guild.id));
                if (guild.unavailable && !guild.properties && !guild.name) {
                    // Down now: kept as it was known, so it isn't told as lost
                    const known = oldGuilds.get(String(guild.id));
                    if (known) guilds.set(known.id, known);
                    continue;
                }
                guilds.set(String(guild.id), guildOf(guild));
            }
            groups.clear();
            for (const channel of ready.private_channels ?? []) {
                if (channel.type === GROUP_DM) groups.set(String(channel.id), groupOf(channel, recipientsOf(channel, byId)));
            }
            relationships.clear();
            for (const relationship of ready.relationships ?? []) {
                learn(relationship.user);
                const id = String(relationship.id ?? relationship.user_id ?? relationship.user?.id);
                relationships.set(id, Number(relationship.type));
            }
            syncGuilds();
            syncGroups();
            syncFriends();

            if (!ctx.settings.offlineRemovals) return;
            if (ctx.settings.groups) {
                for (const [id, group] of oldGroups) {
                    if (!groups.has(id)) notify(`You are no longer in the group ${group.name}.`);
                }
            }
            if (ctx.settings.servers) {
                for (const [id, guild] of oldGuilds) {
                    if (!guilds.has(id) && !unavailable.has(id)) notify(`You are no longer in the server ${guild.name}.`);
                }
            }
            const oldNames = oldFriends?.names ?? {};
            if (ctx.settings.friends && oldFriends?.friends?.length) {
                for (const id of oldFriends.friends) {
                    if (friends.friends.includes(id)) continue;
                    notify(`You are no longer friends with ${users.get(id) ?? oldNames[id] ?? id}.`);
                }
            }
            if (ctx.settings.friendRequestCancels && oldFriends?.requests?.length) {
                for (const id of oldFriends.requests) {
                    if (friends.requests.includes(id) || [FRIEND, BLOCKED, OUTGOING_REQUEST].includes(relationships.get(id))) continue;
                    notify(`Friend request from ${users.get(id) ?? oldNames[id] ?? id} has been revoked.`);
                }
            }
        };

        ctx.gateway.on("ENDCORD_USER_ACTION", action => {
            if (action?.kind in acted) acted[action.kind] = Number(action.at) || Date.now();
        });

        ctx.gateway.on("READY", syncAndRunChecks);

        ctx.gateway.on("GUILD_CREATE", guild => {
            unavailable.delete(String(guild.id));
            guilds.set(String(guild.id), guildOf(guild));
            syncGuilds();
        });

        ctx.gateway.on("GUILD_UPDATE", guild => {
            if (!guilds.has(String(guild.id))) return;
            guilds.set(String(guild.id), guildOf(guild));
            syncGuilds();
        });

        ctx.gateway.on("GUILD_DELETE", ({ id, unavailable: down }) => {
            id = String(id);
            if (!ctx.settings.servers) return;
            if (down || unavailable.has(id)) {
                unavailable.add(id);
                return;
            }
            const at = Date.now();
            setTimeout(() => {
                const guild = guilds.get(id);
                if (!guild) return;
                guilds.delete(id);
                syncGuilds();
                if (!yours("leave_guild", at)) notify(`You were removed from the server ${guild.name}.`);
            }, SERVER_WAIT);
        });

        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (channel.type !== GROUP_DM) return;
            (channel.recipients ?? []).forEach(learn);
            groups.set(String(channel.id), groupOf(channel, recipientsOf(channel, new Map())));
            syncGroups();
        });

        ctx.gateway.on("CHANNEL_UPDATE", channel => {
            if (channel.type !== GROUP_DM || !groups.has(String(channel.id))) return;
            groups.set(String(channel.id), groupOf(channel, recipientsOf(channel, new Map())));
            syncGroups();
        });

        ctx.gateway.on("CHANNEL_DELETE", channel => {
            if (!ctx.settings.groups) return;
            if (channel.type !== GROUP_DM) return;
            const id = String(channel.id);
            const group = groups.get(id);
            if (yours("group_dms")) {
                groups.delete(id);
                syncGroups();
                acted.group_dms = 0;
                return;
            }
            if (group) {
                groups.delete(id);
                syncGroups();
                notify(`You were removed from the group ${group.name}.`);
            }
        });

        const relationshipChanged = relationship => {
            learn(relationship.user);
            const id = String(relationship.id ?? relationship.user?.id);
            relationships.set(id, Number(relationship.type));
            syncFriends();
        };
        ctx.gateway.on("RELATIONSHIP_ADD", relationshipChanged);
        ctx.gateway.on("RELATIONSHIP_UPDATE", relationshipChanged);

        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => {
            const id = String(relationship.id ?? relationship.user?.id);
            const type = Number(relationship.type ?? relationships.get(id));
            relationships.delete(id);
            if (yours("relationships")) {
                acted.relationships = 0;
            } else if (type === FRIEND && ctx.settings.friends) {
                notify(`${nameOf(id)} removed you as a friend.`);
            } else if (type === INCOMING_REQUEST && ctx.settings.friendRequestCancels) {
                notify(`A friend request from ${nameOf(id)} has been removed.`);
            }
            syncFriends();
        });

        // Started after READY: the loader hands it READY again, so this begins with what Discord has
    }
});
