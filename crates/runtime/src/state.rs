//! Bounded client metadata observed on the gateway. No message bodies or raw Discord payloads are kept.
use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Unbounded};

use serde::Deserialize;
use serde_json::{Map, Value, json};

const MAX_PAGE: usize = 128;
const KINDS: [&str; 6] = ["guild", "channel", "user", "relationship", "presence", "voice"];
const LIMITS: [usize; 6] = [512, 8192, 16384, 4096, 8192, 4096];
const GUILD: usize = 0;
const CHANNEL: usize = 1;
const USER: usize = 2;
const RELATIONSHIP: usize = 3;
const PRESENCE: usize = 4;
const VOICE: usize = 5;

type Entry = Map<String, Value>;

pub(crate) fn observes(event: &str) -> bool {
    matches!(
        event,
        "READY"
            | "READY_SUPPLEMENTAL"
            | "GUILD_CREATE"
            | "GUILD_UPDATE"
            | "GUILD_DELETE"
            | "CHANNEL_CREATE"
            | "CHANNEL_UPDATE"
            | "CHANNEL_DELETE"
            | "THREAD_CREATE"
            | "THREAD_UPDATE"
            | "THREAD_DELETE"
            | "THREAD_LIST_SYNC"
            | "USER_UPDATE"
            | "GUILD_MEMBER_ADD"
            | "GUILD_MEMBER_UPDATE"
            | "GUILD_MEMBERS_CHUNK"
            | "RELATIONSHIP_ADD"
            | "RELATIONSHIP_UPDATE"
            | "RELATIONSHIP_REMOVE"
            | "PRESENCE_UPDATE"
            | "PRESENCES_REPLACE"
            | "VOICE_STATE_UPDATE"
    )
}

fn id(value: &Value) -> Option<&str> {
    value.as_str().filter(|id| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n > 0))
}
fn field_id<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(id)
}
fn scope_key(guild: Option<&str>, user: &str) -> String {
    format!("{}:{user}", guild.unwrap_or("@me"))
}
fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}
fn text(value: &Value) -> Option<Value> {
    if value.is_null() {
        return Some(Value::Null);
    }
    value.as_str().map(|s| Value::String(s.chars().take(128).collect()))
}
fn integers(value: &Value) -> Option<Value> {
    value.as_u64().filter(|n| *n <= u32::MAX as u64).map(|n| json!(n))
}
fn boolean(value: &Value) -> Option<Value> {
    value.as_bool().map(Value::Bool)
}
fn fields(entry: &mut Entry, from: &Value, keys: &[&str], project: impl Fn(&Value) -> Option<Value>) {
    for key in keys {
        if let Some(value) = from.get(*key).and_then(&project) {
            entry.insert((*key).into(), value);
        }
    }
}
fn field_scope(entry: &mut Entry, from: &Value, guild: Option<&str>) {
    if let Some(guild) = field_id(from, "guild_id").or(guild) {
        entry.insert("guild_id".into(), json!(guild));
    } else if from.get("guild_id").is_some_and(Value::is_null) {
        entry.insert("guild_id".into(), Value::Null);
    }
}

#[derive(Default)]
struct Table {
    entries: BTreeMap<String, Entry>,
    truncated: bool,
}
impl Table {
    fn upsert(&mut self, key: &str, mut entry: Entry, limit: usize) {
        if let Some(old) = self.entries.get_mut(key) {
            old.extend(entry);
        } else if self.entries.len() >= limit {
            self.truncated = true;
        } else {
            entry.insert("key".into(), json!(key));
            self.entries.insert(key.to_owned(), entry);
        }
    }
    fn remove(&mut self, key: &str) {
        self.entries.remove(key);
    }
    fn remove_where(&mut self, field: &str, id: &str) {
        self.entries.retain(|_, entry| entry.get(field).and_then(Value::as_str) != Some(id));
    }
    fn list(&self, options: ListOptions) -> Value {
        let limit = options.limit.unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
        let cursor = options.after.unwrap_or_default();
        let guild = options.guild_id.as_deref();
        let mut page: Vec<_> = self
            .entries
            .range((Excluded(cursor), Unbounded))
            .filter(|(_, entry)| {
                guild.is_none()
                    || match guild {
                        Some("@me") => entry.get("guild_id").is_none_or(Value::is_null),
                        Some(guild) => entry.get("guild_id").and_then(Value::as_str) == Some(guild),
                        _ => true,
                    }
            })
            .take(limit + 1)
            .collect();
        let more = page.len() > limit;
        page.truncate(limit);
        let next = if more { page.last().map(|(key, _)| *key) } else { None };
        json!({"entries":page.iter().map(|(_, entry)| *entry).collect::<Vec<_>>(), "next":next})
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListOptions {
    after: Option<String>,
    limit: Option<usize>,
    guild_id: Option<String>,
}

#[derive(Default)]
pub(crate) struct State {
    tables: [Table; 6],
    ready: bool,
}

impl State {
    fn upsert(&mut self, kind: usize, key: &str, entry: Entry) {
        self.tables[kind].upsert(key, entry, LIMITS[kind]);
    }
    fn user(&mut self, user: &Value) {
        let Some(user_id) = field_id(user, "id") else { return };
        let mut entry = Entry::from_iter([("id".into(), json!(user_id))]);
        fields(&mut entry, user, &["username", "global_name", "avatar", "discriminator"], text);
        fields(&mut entry, user, &["bot", "system"], boolean);
        self.upsert(USER, user_id, entry);
    }
    fn member(&mut self, member: &Value) {
        if let Some(user) = member.get("user") {
            self.user(user);
        }
    }
    fn channel(&mut self, channel: &Value, guild: Option<&str>) {
        let Some(channel_id) = field_id(channel, "id") else { return };
        let mut entry = Entry::from_iter([("id".into(), json!(channel_id))]);
        field_scope(&mut entry, channel, guild);
        fields(&mut entry, channel, &["name"], text);
        fields(&mut entry, channel, &["type"], integers);
        fields(&mut entry, channel, &["nsfw"], boolean);
        if let Some(parent) = channel.get("parent_id").filter(|value| value.is_null() || id(value).is_some()) {
            entry.insert("parent_id".into(), parent.clone());
        }
        for user in items(channel, "recipients").take(32) {
            self.user(user);
        }
        self.upsert(CHANNEL, channel_id, entry);
    }
    fn remove_channel(&mut self, channel: &str) {
        self.tables[CHANNEL].remove(channel);
        self.tables[CHANNEL].remove_where("parent_id", channel);
        self.tables[VOICE].remove_where("channel_id", channel);
    }
    fn presence(&mut self, presence: &Value, guild: Option<&str>) {
        if let Some(user) = presence.get("user") {
            self.user(user);
        }
        let Some(user_id) = field_id(presence, "user_id").or_else(|| presence.get("user").and_then(|user| field_id(user, "id"))) else { return };
        let Some(status) = presence.get("status").and_then(Value::as_str).filter(|s| matches!(*s, "online" | "offline" | "idle" | "dnd" | "invisible")) else {
            return;
        };
        let guild = field_id(presence, "guild_id").or(guild);
        let entry = Entry::from_iter([("user_id".into(), json!(user_id)), ("guild_id".into(), json!(guild)), ("status".into(), json!(status))]);
        self.upsert(PRESENCE, &scope_key(guild, user_id), entry);
    }
    fn voice(&mut self, voice: &Value, guild: Option<&str>) {
        if let Some(member) = voice.get("member") {
            self.member(member);
        }
        let Some(user_id) = field_id(voice, "user_id") else { return };
        let guild = field_id(voice, "guild_id").or(guild);
        let key = scope_key(guild, user_id);
        if voice.get("channel_id").is_some_and(Value::is_null) {
            self.tables[VOICE].remove(&key);
            return;
        }
        let Some(channel) = field_id(voice, "channel_id") else { return };
        let mut entry = Entry::from_iter([("user_id".into(), json!(user_id)), ("guild_id".into(), json!(guild)), ("channel_id".into(), json!(channel))]);
        fields(&mut entry, voice, &["mute", "deaf", "self_mute", "self_deaf", "self_video", "self_stream", "suppress"], boolean);
        self.upsert(VOICE, &key, entry);
    }
    fn relationship(&mut self, relationship: &Value, remove: bool) {
        if let Some(user) = relationship.get("user") {
            self.user(user);
        }
        let Some(user_id) = field_id(relationship, "id").or_else(|| relationship.get("user").and_then(|user| field_id(user, "id"))) else { return };
        if remove {
            self.tables[RELATIONSHIP].remove(user_id);
            return;
        }
        let Some(kind) = relationship.get("type").and_then(integers) else { return };
        self.upsert(RELATIONSHIP, user_id, Entry::from_iter([("user_id".into(), json!(user_id)), ("type".into(), kind)]));
    }
    fn guild_children(&mut self, guild: &Value, guild_id: &str) {
        for channel in items(guild, "channels").chain(items(guild, "threads")) {
            self.channel(channel, Some(guild_id));
        }
        for member in items(guild, "members") {
            self.member(member);
        }
        for presence in items(guild, "presences") {
            self.presence(presence, Some(guild_id));
        }
        for voice in items(guild, "voice_states") {
            self.voice(voice, Some(guild_id));
        }
    }
    fn guild(&mut self, guild: &Value, create: bool) {
        let Some(guild_id) = field_id(guild, "id") else { return };
        let mut entry = Entry::from_iter([("id".into(), json!(guild_id))]);
        fields(&mut entry, guild, &["name", "icon"], text);
        fields(&mut entry, guild, &["unavailable"], boolean);
        if create && !entry.contains_key("unavailable") {
            entry.insert("unavailable".into(), json!(false));
        }
        self.upsert(GUILD, guild_id, entry);
        self.guild_children(guild, guild_id);
    }
    fn remove_guild(&mut self, guild: &Value) {
        let Some(guild_id) = field_id(guild, "id") else { return };
        if guild.get("unavailable").and_then(Value::as_bool) == Some(true) {
            self.upsert(GUILD, guild_id, Entry::from_iter([("id".into(), json!(guild_id)), ("unavailable".into(), json!(true))]));
        } else {
            self.tables[GUILD].remove(guild_id);
        }
        for kind in [CHANNEL, PRESENCE, VOICE] {
            self.tables[kind].remove_where("guild_id", guild_id);
        }
    }

    pub(crate) fn observe(&mut self, event: &str, clean: &str) {
        if !observes(event) {
            return;
        }
        let Ok(payload) = serde_json::from_str::<Value>(clean) else { return };
        match event {
            "READY" if payload.is_object() => {
                *self = Self::default();
                self.ready = true;
                if let Some(user) = payload.get("user") {
                    self.user(user);
                }
                for user in items(&payload, "users") {
                    self.user(user);
                }
                for guild in items(&payload, "guilds") {
                    self.guild(guild, true);
                }
                for channel in items(&payload, "private_channels") {
                    self.channel(channel, None);
                }
                for relationship in items(&payload, "relationships") {
                    self.relationship(relationship, false);
                }
                for presence in items(&payload, "presences") {
                    self.presence(presence, None);
                }
            }
            "READY_SUPPLEMENTAL" => {
                for guild in items(&payload, "guilds") {
                    if let Some(guild_id) = field_id(guild, "id") {
                        self.guild_children(guild, guild_id);
                    }
                }
                if let Some(merged) = payload.get("merged_presences") {
                    for presence in items(merged, "friends") {
                        self.presence(presence, None);
                    }
                }
            }
            "GUILD_CREATE" | "GUILD_UPDATE" => self.guild(&payload, event == "GUILD_CREATE"),
            "GUILD_DELETE" => self.remove_guild(&payload),
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" => self.channel(&payload, None),
            "CHANNEL_DELETE" | "THREAD_DELETE" => {
                if let Some(channel) = field_id(&payload, "id") {
                    self.remove_channel(channel);
                }
            }
            "THREAD_LIST_SYNC" => {
                for thread in items(&payload, "threads") {
                    self.channel(thread, field_id(&payload, "guild_id"));
                }
            }
            "USER_UPDATE" => self.user(&payload),
            "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => self.member(&payload),
            "GUILD_MEMBERS_CHUNK" => {
                for member in items(&payload, "members") {
                    self.member(member);
                }
                for presence in items(&payload, "presences") {
                    self.presence(presence, field_id(&payload, "guild_id"));
                }
            }
            "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" | "RELATIONSHIP_REMOVE" => self.relationship(&payload, event == "RELATIONSHIP_REMOVE"),
            "PRESENCE_UPDATE" => self.presence(&payload, None),
            "PRESENCES_REPLACE" => {
                if let Some(presences) = payload.as_array() {
                    for presence in presences {
                        self.presence(presence, None);
                    }
                }
            }
            "VOICE_STATE_UPDATE" => self.voice(&payload, None),
            _ => {}
        }
    }
    fn table(&self, kind: &str) -> Result<&Table, &'static str> {
        KINDS.iter().position(|name| *name == kind).map(|i| &self.tables[i]).ok_or("unknown client state kind")
    }
    pub(crate) fn get(&self, kind: &str, key: &str) -> Result<Option<String>, &'static str> {
        let table = self.table(kind)?;
        if key.len() > 42 {
            return Ok(None);
        }
        Ok(table.entries.get(key).map(|entry| Value::Object(entry.clone()).to_string()))
    }
    pub(crate) fn list(&self, kind: &str, options: &str) -> Result<String, &'static str> {
        let table = self.table(kind)?;
        let options: ListOptions = serde_json::from_str(options).map_err(|_| "invalid client state list options")?;
        if options.after.as_ref().is_some_and(|key| key.len() > 42)
            || options.guild_id.as_ref().is_some_and(|guild| guild != "@me" && id(&json!(guild)).is_none())
        {
            return Err("invalid client state cursor or guild ID");
        }
        if options.guild_id.is_some() && !matches!(kind, "channel" | "presence" | "voice") {
            return Err("guildId filter is only supported for channel, presence and voice state");
        }
        Ok(table.list(options).to_string())
    }
    pub(crate) fn info(&self) -> String {
        let counts: BTreeMap<_, _> = KINDS.iter().zip(self.tables.iter()).map(|(kind, table)| (*kind, table.entries.len())).collect();
        let truncated: Vec<_> = KINDS.iter().zip(self.tables.iter()).filter_map(|(kind, table)| table.truncated.then_some(*kind)).collect();
        json!({"ready": self.ready, "counts":counts, "truncated":truncated}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_tables_keep_updates_and_pages_are_bounded() {
        let mut state = State::default();
        let guilds = (1..=600).map(|id| json!({"id":id.to_string(), "name":"a".repeat(800)})).collect::<Vec<_>>();
        state.observe("READY", &json!({"guilds":guilds}).to_string());
        let summary: Value = serde_json::from_str(&state.info()).unwrap();
        assert_eq!(summary["counts"]["guild"], LIMITS[GUILD]);
        assert_eq!(summary["truncated"], json!(["guild"]));
        state.observe("GUILD_UPDATE", r#"{"id":"1","name":"renamed"}"#);
        assert_eq!(serde_json::from_str::<Value>(&state.get("guild", "1").unwrap().unwrap()).unwrap()["name"], "renamed");
        assert!(state.get("guild", "600").unwrap().is_none());
        let first: Value = serde_json::from_str(&state.list("guild", r#"{"limit":999999}"#).unwrap()).unwrap();
        assert_eq!(first["entries"].as_array().unwrap().len(), MAX_PAGE);
        let next = first["next"].as_str().unwrap();
        let options = json!({"limit":1,"after":next});
        let second: Value = serde_json::from_str(&state.list("guild", &options.to_string()).unwrap()).unwrap();
        assert_eq!(second["entries"].as_array().unwrap().len(), 1);
        assert!(second["entries"][0]["key"].as_str().unwrap() > next);
        assert_eq!(second["entries"][0]["name"].as_str().unwrap().len(), 128);
        state.observe("GUILD_DELETE", r#"{"id":"1"}"#);
        state.observe("GUILD_CREATE", r#"{"id":"600","name":"new"}"#);
        assert!(state.get("guild", "600").unwrap().is_some());
        assert!(state.list("guild", r#"{"guildId":"5"}"#).is_err());
        assert!(state.list("channel", r#"{"guildId":"abc"}"#).is_err());
    }
}
