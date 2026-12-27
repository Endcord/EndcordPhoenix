const units = new Map();
const unit = (names, kind, scale, other, offset = 0) => {
    const [label, ...aliases] = names;
    for (const name of [label, ...aliases]) units.set(name.toLowerCase(), { label, kind, scale, offset, other });
};
unit(["mm", "millimeters"], "length", 0.001, "in");
unit(["cm", "centimeters"], "length", 0.01, "in");
unit(["m", "meters"], "length", 1, "ft");
unit(["km", "kilometers"], "length", 1000, "mi");
unit(["in", "inch", "inches"], "length", 0.0254, "cm");
unit(["ft", "foot", "feet"], "length", 0.3048, "m");
unit(["mi", "mile", "miles"], "length", 1609.344, "km");
unit(["g", "grams"], "mass", 0.001, "oz");
unit(["kg", "kilograms"], "mass", 1, "lb");
unit(["oz", "ounces"], "mass", 0.028349523125, "g");
unit(["lb", "lbs", "pounds"], "mass", 0.45359237, "kg");
unit(["km/h", "kph"], "speed", 1 / 3.6, "mph");
unit(["mph", "mi/h"], "speed", 0.44704, "km/h");
unit(["°C", "c", "celsius"], "temperature", 1, "f");
unit(["°F", "f", "fahrenheit"], "temperature", 5 / 9, "c", -32);

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "UnitConverter",
    description: "/convert converts length, weight, speed and temperatures locally",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    start(ctx) {
        ctx.commands.register({
            name: "convert",
            description: "Convert units: /convert 10 km to mi",
            options: [{ name: "conversion", description: "Amount and units", type: "string" }],
            execute: ({ conversion }) => {
                const input = /^([+-]?(?:\d+(?:\.\d*)?|\.\d+))\s*([^\s]+)(?:\s+(?:to\s+)?([^\s]+))?$/i.exec(conversion || "");
                const from = units.get(input?.[2].toLowerCase());
                const to = units.get(input?.[3]?.toLowerCase() || from?.other);
                const amount = Number(input?.[1]);
                if (!from || !to || from.kind !== to.kind || !Number.isFinite(amount)) {
                    ctx.ui.toast("Write /convert 10 km to mi, /convert 32 F to C, or /convert 5 kg.");
                    return "";
                }
                const result = (amount + from.offset) * (from.scale / to.scale) - to.offset;
                if (!Number.isFinite(result)) ctx.ui.toast("That amount is too large.");
                else ctx.ui.toast(`${amount} ${from.label} = ${Number(result.toPrecision(8))} ${to.label}`);
                return "";
            }
        });
    }
});
