// The loader draws the pets over Discord's window (ui.pet), ten times a second while the pointer is over it. The cat's
// sprite sheet is fetched once from oneko.js (github.com/adryd325/oneko.js) at the commit Endcord uses. If that fails,
// turning the cat off and on tries again.

// the panda from Endcord's logo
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
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "oneko",
    description: "The Endcord panda follows your mouse. A cat and a puppy can join it from the settings.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["popular", "Fun", "Appearance"],
    settings: {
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
