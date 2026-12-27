export const DISCORD_EPOCH = 1420070400000n;

export function snowflakeTime(id: string): number | undefined {
    if (!/^\d{17,20}$/.test(id)) return;
    const value = BigInt(id);
    if (value > 0xffffffffffffffffn) return;
    return Number((value >> 22n) + DISCORD_EPOCH);
}
