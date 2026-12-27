const MOYAI = "🗿";
const SOUND = "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.mp3";
const SOUND_HD = "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.wav";
const CUSTOM = /<a?:\w*moy?ai\w*:\d{17,20}>/gi;
const MOST = 10;

function count(content) {
    const plain = content.split(MOYAI).length - 1;
    const custom = content.match(CUSTOM)?.length ?? 0;
    return Math.min(plain + custom, MOST);
}

const isMoyai = emoji => {
    const name = String(emoji?.name ?? "").toLowerCase();
    return name === MOYAI || name.includes("moyai") || name.includes("moai");
};

export default definePlugin({
    apiVersion: 2,
    name: "Moyai",
    description: "Plays a 🗿 sound effect whenever a moyai emoji is sent, reacted, or used as a voice effect in your current channel.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    warning: "Downloads the selected sound effect from GitHub when it first plays.",
    tags: ["Fun"],
    permissions: ["gateway-read", "net", "ui-actions"],
    settings: {
        volume: { type: "number", default: 50, min: 0, max: 100, description: "Volume of the 🗿🗿🗿" },
        quality: { type: "select", default: "Normal", description: "Quality of the 🗿🗿🗿", options: [{ label: "Normal", value: "Normal" }, { label: "HD", value: "HD" }] },
        ignoreBots: { type: "boolean", default: true, description: "Ignore bots" },
        ignoreBlocked: { type: "boolean", default: true, description: "Ignore blocked users" }
    },
    start(ctx) {
        const blocked = new Set();
        const learn = relationship => {
            const id = String(relationship.id ?? relationship.user_id ?? relationship.user?.id);
            if (Number(relationship.type) === 2) blocked.add(id);
            else blocked.delete(id);
        };
        ctx.gateway.on("READY", ready => {
            blocked.clear();
            (ready.relationships ?? []).forEach(learn);
        });
        ctx.gateway.on("RELATIONSHIP_ADD", learn);
        ctx.gateway.on("RELATIONSHIP_UPDATE", learn);
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => blocked.delete(String(relationship.id)));

        const boom = () => ctx.ui.playSound(ctx.settings.quality === "HD" ? SOUND_HD : SOUND, ctx.settings.volume);
        const skipped = (authorId, bot) => (ctx.settings.ignoreBots && bot) || (ctx.settings.ignoreBlocked && blocked.has(String(authorId)));
        // The channel you last typed in stands for the one you're looking at
        const here = channelId => String(channelId) === ctx.discord.currentChannel();

        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message.content || !here(message.channel_id) || skipped(message.author?.id, message.author?.bot)) return;
            const times = count(message.content);
            for (let i = 0; i < times; i++) setTimeout(boom, i * 300);
        });
        ctx.gateway.on("MESSAGE_REACTION_ADD", reaction => {
            if (!here(reaction.channel_id) || !isMoyai(reaction.emoji)) return;
            if (skipped(reaction.message_author_id, reaction.member?.user?.bot)) return;
            boom();
        });
        ctx.gateway.on("VOICE_CHANNEL_EFFECT_SEND", effect => {
            if (isMoyai(effect.emoji)) boom();
        });
    },
    stop() {}
});
