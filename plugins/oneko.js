// oneko: the Endcord panda follows your mouse; a cat and a puppy can join it from the settings. Endcord's oneko, on
// Phoenix: each pet is drawn over Discord's window by the loader (ui.pet), moving as it does in Endcord, ten times a
// second, only while the pointer is over Discord, and not while Discord is minimised or in the tray.
//
// The cat is oneko.js's (github.com/adryd325/oneko.js): its sprite sheet is fetched once, from the commit Endcord uses.
// Offline, there is no cat that time, but the panda and the puppy still show; turning the cat off and on tries again.
// The panda follows the puppy (or the cat, or your mouse) and the puppy follows the cat (or your mouse).

// The panda from Endcord's logo. Follows the puppy, and falls asleep first
const PANDA = {
    palette: {
        o: "#0e1220",
        w: "#f3f6fb",
        s: "#c3ccdb",
        k: "#262b38",
        e: "#f3f6fb",
        z: "#9ccbff"
    },
    frames: {
        run1: [
            "................",
            "........kk...kk.",
            "........kooooko.",
            ".......owwwwwwwo",
            ".......owkkwkkwo",
            ".......okekwkeko",
            "..oooooowwwowwwo",
            ".owwwwwkowwwwwo.",
            ".owwwwwkkooooo..",
            ".osswwwwkkkko...",
            ".okkswwwwkkko...",
            "okkkooooooookkko",
            "okko........okko",
            "ooo..........ooo",
            "................",
            "................"
        ],
        run2: [
            "................",
            "................",
            "........kk...kk.",
            "........kooooko.",
            ".......owwwwwwwo",
            ".......owkkwkkwo",
            ".......okekwkeko",
            "..oooooowwwowwwo",
            ".owwwwwkowwwwwo.",
            ".owwwwwkkooooo..",
            ".osswwwwkkkko...",
            ".okkswwwwkkko...",
            "..okkooooookko..",
            "...okko..okko...",
            "...ooo...ooo....",
            "................"
        ],
        sit: [
            "................",
            "...kkk....kkk...",
            "...kooooooook...",
            "...owwwwwwwwo...",
            "..owwkkwwkkwwo..",
            "..owkekwwkekwo..",
            "..owkkwoowkkwo..",
            "...owwwwwwwwo...",
            "...okkwwwwkko...",
            "..okkkwwwwkkko..",
            "..okkwwwwwwkko..",
            "..owswwwwwwswo..",
            "..okkkwwwwkkko..",
            "..okkkooookkko..",
            "...ooo....ooo...",
            "................"
        ],
        sleep1: [
            "...........zzzz.",
            "..............z.",
            ".............z..",
            "............z...",
            "...........zzzz.",
            "................",
            "........kk...kk.",
            "........kooooko.",
            ".......owwwwwwwo",
            ".......owkkwkkwo",
            "...oooooswwowwwo",
            "..owwwwkkowwwwo.",
            ".oswwwwkkkkoooo.",
            ".okkswwwkkkkkkko",
            "..oooooooooooooo",
            "................"
        ],
        sleep2: [
            "............zzzz",
            "...............z",
            "..............z.",
            ".............z..",
            "............zzzz",
            "................",
            "........kk...kk.",
            "........kooooko.",
            ".......owwwwwwwo",
            ".......owkkwkkwo",
            "...oooooswwowwwo",
            "..owwwwkkowwwwo.",
            ".oswwwwkkkkoooo.",
            ".okkswwwkkkkkkko",
            "..oooooooooooooo",
            "................"
        ]
    }
};

// A puppy that trots after the cat
const PUPPY = {
    palette: {
        o: "#3a2414",
        b: "#d69650",
        s: "#b0743a",
        d: "#8b5528",
        w: "#f6ead8",
        k: "#1a1210",
        p: "#ff8ea0"
    },
    frames: {
        run1: [
            "................",
            "................",
            "..........oooo..",
            ".........obbbbo.",
            "........odbkbbbo",
            "........oddbbwwk",
            ".o......oddbwwwo",
            "obo......odoopo.",
            ".obooooooobbo...",
            "..obbbbbbbbbo...",
            "..obbbbbbbbwo...",
            "..osbbbbbbbwo...",
            ".obsooooooobo...",
            "ob.o......o.bo..",
            "oo..........oo..",
            "................"
        ],
        run2: [
            "................",
            "..........oooo..",
            ".........obbbbo.",
            "........odbkbbbo",
            "........oddbbwwk",
            ".o......oddbwwwo",
            "obo......odoopo.",
            ".obooooooobbo...",
            "..obbbbbbbbbo...",
            "..obbbbbbbbwo...",
            "..osbbbbbbbwo...",
            "..obsooooobwo...",
            "...obo...obo....",
            "...ob....ob.....",
            "...oo....oo.....",
            "................"
        ],
        sit: [
            "................",
            "..........oooo..",
            ".........obbbbo.",
            "........odbkbbbo",
            "........oddbbwwk",
            "........oddbwwwo",
            ".........odoopo.",
            "......ooobbbo...",
            ".....obbbbbwo...",
            "....obbbbbwwo...",
            "o...obbbbbwwo...",
            "bo..osbbbbbwo...",
            "obooosbbbobwo...",
            ".obbbsbbobobo...",
            "..oooooooooo....",
            "................"
        ],
        sleep1: [
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "......oooooooo..",
            ".....obbbbbbbbo.",
            "....obbbbbbbbbbo",
            "..ooobbbbboodbbo",
            ".obbsbbbboddoobo",
            ".obssbbbbodbbwwo",
            "..oooooooooooooo",
            "................"
        ],
        sleep2: [
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "................",
            "......oooooooo..",
            "....oobbbbbbbbo.",
            "..ooobbbbboodbbo",
            ".obbsbbbboddoobo",
            ".obssbbbbodbbwwo",
            "..oooooooooooooo",
            "................"
        ]
    }
};

const PETS = {
    puppy: { kind: "pixel", id: "ec-oneko-puppy", ...PUPPY, follows: ["oneko"], speed: 10, sleepAfter: 80 },
    panda: { kind: "pixel", id: "ec-oneko-panda", ...PANDA, follows: ["ec-oneko-puppy", "oneko"], speed: 9, sleepAfter: 50 },
    cat: { kind: "oneko" }
};

export default definePlugin({
    name: "oneko",
    description: "The Endcord panda follows your mouse. A cat and a puppy can join it from the settings",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["popular", "Fun", "Appearance"],
    settings: {
        // Only the panda is on by default; the cat and the puppy are opt-in
        cat: { type: "boolean", default: false, description: "The cat follows your mouse" },
        puppy: { type: "boolean", default: false, description: "A puppy follows the cat, or your mouse when the cat is off" },
        panda: { type: "boolean", default: true, description: "The Endcord panda follows your mouse, or the others when they're on, and naps whenever it can" }
    },
    start(ctx) {
        const shown = {};
        const sync = name => {
            const wanted = Boolean(ctx.settings[name]);
            if (wanted && !shown[name]) shown[name] = ctx.ui.pet(PETS[name]);
            if (!wanted && shown[name]) {
                shown[name]();
                delete shown[name];
            }
        };
        for (const name of ["cat", "puppy", "panda"]) sync(name);
        ctx.onSettingsChange(key => {
            if (key in PETS) sync(key);
        });
    }
});
