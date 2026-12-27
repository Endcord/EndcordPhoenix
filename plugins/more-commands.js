// Endcord's commands that produce text to send. Those that answer only you, fetch pictures or make GIFs can't work on
// Phoenix.
const FACES = {
    dissatisfaction: "  ＞﹏＜",
    smug: " ಠ_ಠ",
    happy: " ヽ(´▽`)/",
    crying: " ಥ_ಥ",
    angry: " ヽ(｀Д´)ﾉ",
    anger: " ヽ(ｏ`皿′ｏ)ﾉ",
    joy: " <(￣︶￣)>",
    blush: " ૮ ˶ᵔ ᵕ ᵔ˶ ა",
    confused: " (•ิ_•ิ)?",
    sleeping: " (ᴗ_ᴗ)",
    laughing: " o(≧▽≦)o",
    giving: " (ﾉ◕ヮ◕)ﾉ*:･ﾟ✧",
    peace: " ✌(◕‿-)✌",
    ending1: " Ꮺ ָ࣪ ۰ ͙⊹",
    uwu: " (>⩊<)",
    comfy: " (─‿‿─)♡",
    lovehappy: " (*≧ω≦*)",
    loveee: " (⁄ ⁄>⁄ ▽ ⁄<⁄ ⁄)",
    give: " (ノ= ⩊ = )ノ",
    lovegive: " ღゝ◡╹)ノ♡",
    music: " (￣▽￣)/♫•¨•.¸¸♪",
    stars: " .𖥔 ݁ ˖๋ ࣭ ⭑",
    lovegiving: " ⸜(｡˃ ᵕ ˂ )⸝♡"
};
const LENNY = "( ͡° ͜ʖ ͡°)";

const FREAKY = Object.fromEntries([..."qwertyuiopasdfghjklzxcvbnmQWERTYUIOPASDFGHJKLZXCVBNM"].map((char, index) => [char, [..."𝓺𝔀𝓮𝓻𝓽𝔂𝓾𝓲𝓸𝓹𝓪𝓼𝓭𝓯𝓰𝓱𝓳𝓴𝓵𝔃𝔁𝓬𝓿𝓫𝓷𝓶𝓠𝓦𝓔𝓡𝓣𝓨𝓤𝓘𝓞𝓟𝓐𝓢𝓓𝓕𝓖𝓗𝓙𝓚𝓛𝓩𝓧𝓒𝓥𝓑𝓝𝓜"][index]]));

const MORSE = {
    A: ".-", B: "-...", C: "-.-.", D: "-..", E: ".", F: "..-.", G: "--.", H: "....", I: "..", J: ".---", K: "-.-",
    L: ".-..", M: "--", N: "-.", O: "---", P: ".--.", Q: "--.-", R: ".-.", S: "...", T: "-", U: "..-", V: "...-",
    W: ".--", X: "-..-", Y: "-.--", Z: "--..", 0: "-----", 1: ".----", 2: "..---", 3: "...--", 4: "....-",
    5: ".....", 6: "-....", 7: "--...", 8: "---..", 9: "----.", " ": "/"
};
const FROM_MORSE = Object.fromEntries(Object.entries(MORSE).map(([char, code]) => [code, char]));

const UWU_ENDINGS = ["rawr x3", "OwO", "UwU", "o.O", "-.-", ">w<", "(⑅˘꒳˘)", "(ꈍᴗꈍ)", "(˘ω˘)", "(U ᵕ U❁)", "σωσ", "òωó",
    "(///ˬ///✿)", "(U ﹏ U)", "( ͡o ω ͡o )", "ʘwʘ", ":3", ":3", ":3", "XD", "nyaa~~", "mya", ">_<", "😳", "🥺", "😳😳😳", "rawr",
    "^^", "^^;;", "(ˆ ﻌ ˆ)♡", "^•ﻌ•^", "/(^•ω•^)", "(✿oωo)"];
const UWU_WORDS = [["small", "smol"], ["cute", "kawaii"], ["fluff", "floof"], ["love", "luv"], ["stupid", "baka"], ["what", "nani"], ["meow", "nya"], ["hello", "hewwo"]];

const pick = list => list[Math.floor(Math.random() * list.length)];

function mock(text) {
    let out = "";
    for (let i = 0; i < text.length; i++) out += i % 2 ? text[i].toUpperCase() : text[i].toLowerCase();
    return out;
}

function toMorse(text) {
    return [...text.toUpperCase()].map(char => MORSE[char] ?? "").join(" ");
}

function fromMorse(text) {
    const raw = text.split(" ").map(code => FROM_MORSE[code] ?? "").join("").toLowerCase();
    return raw.charAt(0).toUpperCase() + raw.slice(1);
}

function uwuify(message) {
    const words = message.match(/\S+|\s+/g);
    if (!words) return "";
    let out = "";
    for (const word of words) {
        // Runs of one character ("!!!"), links and <...> tokens (mentions, channels, custom emoji) stay as typed
        if ([...word].every(char => char === word[0]) || /^https?:\/\//.test(word) || /^<[^>]*>$/.test(word)) {
            out += word;
            continue;
        }
        let swapped = word;
        let replaced = false;
        for (const [from, to] of UWU_WORDS) {
            const pattern = new RegExp(`\\b${from}\\b`, "gi");
            if (pattern.test(swapped)) {
                swapped = swapped.replace(pattern, to);
                replaced = true;
            }
        }
        out += replaced ? swapped : word.replace(/n(?=[aeo])/g, "ny").replace(/l|r/g, "w");
    }
    return `${out} ${pick(UWU_ENDINGS)}`;
}

export default definePlugin({
    apiVersion: 2,
    name: "MoreCommands",
    description: "/choose, /rolldice, /flipcoin, /ask, /randomnumber, /mock, /morse, /uwuify, /freaky, /slap, /lenny and more faces",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Fun"],
    permissions: ["requests", "ui-actions"],
    settings: {
        addFreakyEnding: { type: "boolean", default: false, description: "Add 👅 or ❤️ at the end of /freaky" },
        uwuEveryMessage: { type: "boolean", default: false, description: "Make every single message uwuified" }
    },
    start(ctx) {
        const message = { name: "message", description: "The message", type: "string" };
        const add = (name, description, options, execute) => ctx.commands.register({ name, description, options, execute });

        add("choose", "Randomly chooses from provided options", [{ name: "choices", description: "Comma-separated list of choices", type: "string", required: true }],
            args => `I choose: ${pick(String(args.choices).split(",").map(choice => choice.trim()))}`);
        add("rolldice", "Roll a die with the specified number of sides", [{ ...message, required: false }], args => {
            const sides = Math.max(1, parseInt(args.message, 10) || 6);
            return `You rolled a ${Math.floor(Math.random() * sides) + 1}!`;
        });
        add("flipcoin", "Flips a coin and returns heads or tails", [], () => `The coin landed on: ${Math.random() < 0.5 ? "Heads" : "Tails"}`);
        add("ask", "Ask a yes/no question and get an answer", [{ ...message, required: true }],
            args => `${args.message} - ${pick(["Yes", "No", "Maybe", "Ask again later", "Definitely not", "It is certain"])}`);
        add("randomnumber", "Generates a random number between two values", [
            { name: "min", description: "Minimum value", type: "number", required: true },
            { name: "max", description: "Maximum value", type: "number", required: true }
        ], args => {
            const min = Math.trunc(Number(args.min));
            const max = Math.trunc(Number(args.max));
            if (!Number.isFinite(min) || !Number.isFinite(max)) return;
            return `Random number between ${min} and ${max}: ${Math.floor(Math.random() * (max - min + 1)) + min}`;
        });
        add("gettime", "Returns the current time", [], () => `> **Current Time**: ${new Date().toLocaleString()}`);
        add("lenny", "Sends a lenny face", [{ ...message, required: false }], args => `${args.message ?? ""} ${LENNY}`);
        add("mock", "mOcK PeOpLe", [{ ...message, required: true }], args => mock(String(args.message)));
        add("slap", "Slap someone or something", [{ name: "victim", description: "Thing to slap", type: "string", required: true }], args => {
            const me = ctx.discord.me();
            return `${me ? `<@${me.id}>` : "I"} slaps ${args.victim} around a bit with a large trout`;
        });
        add("freaky", "it's freaky.", [{ ...message, required: false }], args => {
            let text = [...(String(args.message ?? "").trim() || "freaky")].map(char => FREAKY[char] || char).join("");
            if (ctx.settings.addFreakyEnding) text += Math.random() < 0.25 ? " 👅" : " ❤️";
            return text;
        });
        add("morse", "Translate to or from Morse code", [{ name: "text", description: "Text to convert", type: "string", required: true }],
            args => /^[.\-/ ]+$/.test(args.text) ? fromMorse(args.text) : toMorse(args.text));
        add("uwuify", "uwuifies your messages", [{ ...message, required: true }], args => uwuify(String(args.message)));
        for (const [name, face] of Object.entries(FACES)) {
            add(name, face.trim(), [{ ...message, required: false }], args => `${args.message ?? ""}${face}`);
        }

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const content = request.body?.content;
            // A command another plugin holds back (/remindme, /tags) must reach it as typed
            if (!ctx.settings.uwuEveryMessage || typeof content !== "string" || !content.trim() || content.trimStart().startsWith("/")) return;
            return { ...request, body: { ...request.body, content: uwuify(content) } };
        });
    },
    stop() {}
});
