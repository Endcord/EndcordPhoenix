// The small part of the web platform Endcord's plugins lean on and QuickJS doesn't have: URL, URLSearchParams, atob and
// btoa. Runs in every plugin's context before the prelude. URL follows the WHATWG parser for the shapes plugins see
// (absolute http(s), ws(s), mailto:, data: and relative links against a base), without IDNA: hostnames are lowercased,
// not converted to punycode.
(() => {
    "use strict";

    const decode = text => {
        try {
            return decodeURIComponent(text.replace(/\+/g, " "));
        } catch {
            return text;
        }
    };
    const encode = text => encodeURIComponent(text).replace(/%20/g, "+").replace(/[!'()~]/g, char => `%${char.charCodeAt(0).toString(16).toUpperCase()}`);

    class URLSearchParams {
        constructor(init = "") {
            this._list = [];
            this._owner = null;
            if (init instanceof URLSearchParams) {
                this._list = init._list.map(([key, value]) => [key, value]);
            } else if (typeof init === "string") {
                for (const part of init.replace(/^\?/, "").split("&")) {
                    if (!part) continue;
                    const at = part.indexOf("=");
                    this._list.push(at < 0 ? [decode(part), ""] : [decode(part.slice(0, at)), decode(part.slice(at + 1))]);
                }
            } else if (init && typeof init === "object") {
                const pairs = typeof init[Symbol.iterator] === "function" ? [...init] : Object.entries(init);
                for (const pair of pairs) this._list.push([String(pair[0]), String(pair[1])]);
            }
        }
        _changed() {
            if (this._owner) this._owner._query = this._list.length ? this.toString() : "";
        }
        get size() {
            return this._list.length;
        }
        get(key) {
            const found = this._list.find(([name]) => name === String(key));
            return found ? found[1] : null;
        }
        getAll(key) {
            return this._list.filter(([name]) => name === String(key)).map(([, value]) => value);
        }
        has(key) {
            return this._list.some(([name]) => name === String(key));
        }
        append(key, value) {
            this._list.push([String(key), String(value)]);
            this._changed();
        }
        set(key, value) {
            const at = this._list.findIndex(([name]) => name === String(key));
            if (at < 0) {
                this._list.push([String(key), String(value)]);
            } else {
                this._list[at] = [String(key), String(value)];
                this._list = this._list.filter(([name], index) => index <= at || name !== String(key));
            }
            this._changed();
        }
        delete(key) {
            this._list = this._list.filter(([name]) => name !== String(key));
            this._changed();
        }
        sort() {
            this._list.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
            this._changed();
        }
        forEach(callback, self) {
            for (const [key, value] of this._list) callback.call(self, value, key, this);
        }
        *entries() {
            yield* this._list.map(([key, value]) => [key, value]);
        }
        *keys() {
            for (const [key] of this._list) yield key;
        }
        *values() {
            for (const [, value] of this._list) yield value;
        }
        [Symbol.iterator]() {
            return this.entries();
        }
        toString() {
            return this._list.map(([key, value]) => `${encode(key)}=${encode(value)}`).join("&");
        }
    }

    const SPECIAL = { "http:": "80", "https:": "443", "ws:": "80", "wss:": "443", "ftp:": "21", "file:": "" };

    /** Resolves `.` and `..` in a path */
    const normalize = path => {
        const out = [];
        const parts = path.split("/");
        for (let index = 0; index < parts.length; index++) {
            const part = parts[index];
            const last = index === parts.length - 1;
            if (part === "." || part === "%2e") {
                if (last) out.push("");
            } else if (part === ".." || part.toLowerCase() === "%2e%2e") {
                if (out.length > 1) out.pop();
                if (last) out.push("");
            } else {
                out.push(part);
            }
        }
        return out.join("/") || "/";
    };

    class URL {
        constructor(input, base) {
            const text = String(input).replace(/^[\s\x00-\x1f]+|[\s\x00-\x1f]+$/g, "").replace(/[\t\n\r]/g, "");
            const scheme = /^([a-zA-Z][a-zA-Z0-9+.-]*):/.exec(text);
            if (!scheme) {
                if (base === undefined) throw new TypeError(`Invalid URL: ${text}`);
                this._resolve(text, base instanceof URL ? base : new URL(base));
                return;
            }
            this._protocol = `${scheme[1].toLowerCase()}:`;
            let rest = text.slice(scheme[0].length);
            const special = this._protocol in SPECIAL;
            if (special) rest = rest.replace(/\\/g, "/");
            this._authority = rest.startsWith("//") || (special && this._protocol !== "file:");
            if (this._authority) {
                rest = rest.replace(/^\/*/, "");
                const end = rest.search(/[/?#]/);
                const authority = end < 0 ? rest : rest.slice(0, end);
                rest = end < 0 ? "" : rest.slice(end);
                const at = authority.lastIndexOf("@");
                const credentials = at < 0 ? "" : authority.slice(0, at);
                const hostPort = at < 0 ? authority : authority.slice(at + 1);
                const colon = credentials.indexOf(":");
                this._username = colon < 0 ? credentials : credentials.slice(0, colon);
                this._password = colon < 0 ? "" : credentials.slice(colon + 1);
                const port = /:(\d*)$/.exec(hostPort);
                const host = (port ? hostPort.slice(0, port.index) : hostPort).toLowerCase();
                if (!host && special && this._protocol !== "file:") throw new TypeError(`Invalid URL: ${text}`);
                if (/[\s<>^|%]/.test(host.replace(/%[0-9a-f]{2}/gi, ""))) throw new TypeError(`Invalid URL: ${text}`);
                this._hostname = host;
                this._port = port && port[1] !== SPECIAL[this._protocol] ? port[1] : "";
            } else {
                this._username = this._password = this._hostname = this._port = "";
            }
            this._split(rest, special);
        }
        _split(rest, special) {
            const hash = rest.indexOf("#");
            this._fragment = hash < 0 ? "" : rest.slice(hash + 1);
            if (hash >= 0) rest = rest.slice(0, hash);
            const query = rest.indexOf("?");
            this._query = query < 0 ? "" : rest.slice(query + 1);
            if (query >= 0) rest = rest.slice(0, query);
            this._path = special || this._authority ? normalize(rest.startsWith("/") ? rest : `/${rest}`) : rest;
            this._params = null;
        }
        _resolve(text, base) {
            this._protocol = base._protocol;
            this._authority = base._authority;
            this._username = base._username;
            this._password = base._password;
            this._hostname = base._hostname;
            this._port = base._port;
            const special = this._protocol in SPECIAL;
            const relative = special ? text.replace(/\\/g, "/") : text;
            if (relative.startsWith("//")) {
                const absolute = new URL(`${this._protocol}${relative}`);
                Object.assign(this, absolute);
                return;
            }
            if (relative.startsWith("/")) return this._split(relative, special);
            if (relative.startsWith("?")) return this._split(`${base._path}${relative}`, special);
            if (relative.startsWith("#")) return this._split(`${base._path}${base._query ? `?${base._query}` : ""}${relative}`, special);
            if (!relative) return this._split(`${base._path}${base._query ? `?${base._query}` : ""}`, special);
            this._split(`${base._path.replace(/[^/]*$/, "")}${relative}`, special);
        }
        get protocol() {
            return this._protocol;
        }
        get username() {
            return this._username;
        }
        get password() {
            return this._password;
        }
        get hostname() {
            return this._hostname;
        }
        set hostname(value) {
            this._hostname = String(value).toLowerCase();
        }
        get port() {
            return this._port;
        }
        get host() {
            return this._port ? `${this._hostname}:${this._port}` : this._hostname;
        }
        get origin() {
            return this._protocol in SPECIAL && this._protocol !== "file:" ? `${this._protocol}//${this.host}` : "null";
        }
        get pathname() {
            return this._path;
        }
        set pathname(value) {
            this._path = normalize(String(value).startsWith("/") ? String(value) : `/${value}`);
        }
        get search() {
            return this._query ? `?${this._query}` : "";
        }
        set search(value) {
            this._query = String(value).replace(/^\?/, "");
            this._params = null;
        }
        get searchParams() {
            if (!this._params) {
                this._params = new URLSearchParams(this._query);
                this._params._owner = this;
            }
            return this._params;
        }
        get hash() {
            return this._fragment ? `#${this._fragment}` : "";
        }
        set hash(value) {
            this._fragment = String(value).replace(/^#/, "");
        }
        get href() {
            const credentials = this._username ? `${this._username}${this._password ? `:${this._password}` : ""}@` : "";
            const authority = this._authority ? `//${credentials}${this.host}` : "";
            return `${this._protocol}${authority}${this._path}${this.search}${this.hash}`;
        }
        toString() {
            return this.href;
        }
        toJSON() {
            return this.href;
        }
        static canParse(input, base) {
            try {
                new URL(input, base);
                return true;
            } catch {
                return false;
            }
        }
    }

    const ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const btoa = data => {
        const text = String(data);
        let out = "";
        for (let index = 0; index < text.length; index += 3) {
            const codes = [text.charCodeAt(index), text.charCodeAt(index + 1), text.charCodeAt(index + 2)];
            if (codes.some(code => code > 255)) throw new RangeError("btoa: a character is outside Latin-1");
            const [a, b, c] = codes;
            const bits = (a << 16) | ((b || 0) << 8) | (c || 0);
            out += ALPHABET[(bits >> 18) & 63] + ALPHABET[(bits >> 12) & 63];
            out += Number.isNaN(b) ? "=" : ALPHABET[(bits >> 6) & 63];
            out += Number.isNaN(c) ? "=" : ALPHABET[bits & 63];
        }
        return out;
    };
    const atob = data => {
        const text = String(data).replace(/[\s=]+/g, "");
        let out = "";
        let bits = 0;
        let count = 0;
        for (const char of text) {
            const value = ALPHABET.indexOf(char);
            if (value < 0) throw new SyntaxError("atob: not base64");
            bits = (bits << 6) | value;
            count += 6;
            if (count >= 8) {
                count -= 8;
                out += String.fromCharCode((bits >> count) & 255);
            }
        }
        return out;
    };

    Object.assign(globalThis, { URL, URLSearchParams, atob, btoa });
})();
