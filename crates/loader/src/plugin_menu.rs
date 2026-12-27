use std::sync::Mutex;

pub(crate) const MAX_PLUGIN: usize = 64;
pub(crate) const MAX_KEY: usize = 24;
const MAX_ITEMS: usize = 32;
const MAX_LABEL: usize = 80;

#[derive(Clone)]
pub(crate) struct Item {
    pub plugin: String,
    pub key: String,
    pub label: String,
    channels: Vec<u64>,
}

impl Item {
    fn visible(&self, channel: u64) -> bool {
        self.channels.is_empty() || self.channels.contains(&channel)
    }
}

struct Menu(Vec<Item>);

impl Menu {
    fn add(&mut self, plugin: &str, key: &str, label: &str, channels: &[u64]) -> bool {
        let label = label.trim();
        if label.is_empty()
            || label.len() > MAX_LABEL
            || label.chars().any(char::is_control)
            || plugin.is_empty()
            || plugin.len() > MAX_PLUGIN
            || key.is_empty()
            || key.len() > MAX_KEY
            || channels.len() > 128
            || channels.contains(&0)
        {
            return false;
        }
        if self.0.len() >= MAX_ITEMS && !self.0.iter().any(|item| item.plugin == plugin && item.key == key) {
            return false;
        }
        self.remove(plugin, key);
        self.0.push(Item { plugin: plugin.into(), key: key.into(), label: label.into(), channels: channels.to_vec() });
        true
    }

    fn remove(&mut self, plugin: &str, key: &str) {
        self.0.retain(|item| item.plugin != plugin || item.key != key);
    }

    fn active(&self, plugin: &str, key: &str, channel: u64) -> bool {
        self.0.iter().any(|item| item.plugin == plugin && item.key == key && item.visible(channel))
    }
}

static ITEMS: Mutex<Menu> = Mutex::new(Menu(Vec::new()));

pub(crate) fn add(plugin: &str, key: &str, label: &str, channels: &[u64]) -> bool {
    ITEMS.lock().is_ok_and(|mut items| items.add(plugin, key, label, channels))
}

pub(crate) fn remove(plugin: &str, key: &str) {
    if let Ok(mut items) = ITEMS.lock() {
        items.remove(plugin, key);
    }
}

pub(crate) fn visible(channel: u64) -> Vec<Item> {
    ITEMS.try_lock().map(|items| items.0.iter().filter(|item| item.visible(channel)).cloned().collect()).unwrap_or_default()
}

pub(crate) fn active(plugin: &str, key: &str, channel: u64) -> bool {
    ITEMS.try_lock().is_ok_and(|items| items.active(plugin, key, channel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_rows_are_scoped_bounded_and_removed_by_key() {
        let mut menu = Menu(Vec::new());
        assert!(menu.add("copy", "menu:0", "Copy ID", &[22]));
        assert!(menu.active("copy", "menu:0", 22));
        assert!(!menu.active("copy", "menu:0", 33));
        assert!(!menu.add("copy", "menu:1", "", &[]));
        assert!(!menu.add("copy", "menu:1", "Bad\nlabel", &[]));
        assert!(!menu.add("copy", "menu:1", "Zero channel", &[0]));
        assert!(menu.add("copy", "menu:0", "Everywhere", &[]));
        assert!(menu.active("copy", "menu:0", 33));
        for n in 0..MAX_ITEMS + 4 {
            _ = menu.add("other", &format!("menu:{n}"), "Item", &[]);
        }
        assert_eq!(menu.0.len(), MAX_ITEMS);
        menu.remove("copy", "menu:0");
        assert!(!menu.active("copy", "menu:0", 22));
    }
}
