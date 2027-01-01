//! Modal and dropdown rendering, hit testing and dismissal.

use super::*;

thread_local! {
    static OPENED: std::cell::Cell<Option<Instant>> = const {std::cell::Cell::new(None)};
}

pub(super) fn start_transition() {
    if std::env::var_os("ENDCORD_REDUCED_MOTION").is_none() {
        OPENED.set(Some(Instant::now()));
    }
}

fn remaining(elapsed: Duration) -> f32 {
    (1.0 - elapsed.as_secs_f32() / 0.14).max(0.0).powi(3)
}

#[test]
fn popup_eases_to_rest() {
    assert_eq!(remaining(Duration::ZERO), 1.0);
    assert!((remaining(Duration::from_millis(70)) - 0.125).abs() < 0.001);
    assert_eq!(remaining(Duration::from_millis(140)), 0.0);
    assert_eq!(remaining(Duration::from_secs(2)), 0.0);
}

impl Ui<'_> {
    /// A plugin's settings as a standalone centred modal window over a dark full-page click-to-dismiss backdrop,
    /// positioned vertically near the selected row so opening a plugin further down the list doesn't force scrolling back up.
    pub(super) unsafe fn popup(&mut self, popup: &Popup, top_pad: f32) -> Element {
        // SAFETY: per [`Ui`]. HITBOX_BEHAVIOR is the byte Discord's layers set in what `interactivity_of` returns, checked at
        // HITBOX_SITE on this build. The other writes are fields of rows/columns built here.
        unsafe {
            let motion = OPENED.get().map_or(0.0, |time| remaining(time.elapsed()));
            if motion == 0.0 {
                OPENED.set(None);
            }
            let reverse_paint = popup.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open));
            let mut head = self.row(12.0, true);
            self.push(&mut head, self.icon(ICON_SETTINGS));
            let mut titles = self.column(5.0);
            share(self.style(&mut titles));
            self.push(&mut titles, self.text(TEXT_TITLE, &popup.title, Tone::Plain));
            if !popup.description.is_empty() {
                self.push(&mut titles, self.text(TEXT_SMALL, &popup.description, Tone::Muted));
            }
            let titles = self.finish(&mut titles);
            self.push(&mut head, titles);
            if let Some(close) = self.icon_button(ICON_CLOSE, endcord_common::i18n::Language::active().text("Close")) {
                self.push(&mut head, close);
            }
            let mut children = vec![self.finish(&mut head)];
            if let Some(warning) = &popup.warning {
                let mut notice = self.row(10.0, true);
                self.push(&mut notice, self.icon(ICON_WARNING));
                let message = self.shared(self.text(TEXT_SMALL_STRONG, warning, Tone::Warning));
                self.push(&mut notice, message);
                children.push(self.finish(&mut notice));
            }
            for item in &popup.items {
                children.extend(self.item(item));
            }
            if !popup.permissions.is_empty() {
                let mut access = self.column(8.0);
                let mut label = self.row(8.0, true);
                if let Some(id) = icon_named("Shield") {
                    self.push(&mut label, self.icon(id));
                }
                self.push(&mut label, self.text(TEXT_SECTION, endcord_common::i18n::Language::active().text("Permissions"), Tone::Plain));
                let label = self.finish(&mut label);
                self.push(&mut access, label);
                for permission in &popup.permissions {
                    self.push(&mut access, self.text(TEXT_SMALL, &format!("•  {permission}"), Tone::Muted));
                }
                children.push(self.finish(&mut access));
            }
            let card = self.card(children, Look { gap: Some(LIST_GAP), dividers: true, width: Some(POPUP_WIDTH), reverse_paint, ..Look::default() });

            // Standalone window frame with crisp border over the darkened backdrop; blocks clicks from falling through
            // to the dismiss backdrop underneath.
            let mut window = self.row(0.0, false);
            let wstyle = self.style(&mut window);
            set(wstyle, style::FLEX_SHRINK, some(0.0));
            if motion > 0.0 {
                set(wstyle, style::OPACITY, some(1.0 - 0.32 * motion));
            }
            for corner in 0..4 {
                set(wstyle, style::CORNER_RADII + corner * 8, pixels(12.0));
            }
            for side in 0..4 {
                set(wstyle, style::BORDER_WIDTHS + side * 8, pixels(1.0));
            }
            set(wstyle, style::BORDER_COLOR, 1u32);
            set(wstyle, style::BORDER_COLOR + 4, [0.0f32, 0.0, 1.0, 0.14]);
            set(wstyle, style::BACKGROUND, 0u64);
            set(wstyle, style::BACKGROUND + 8, [0.63f32, 0.08, 0.11, 0.99]);
            std::ptr::write_bytes(wstyle.add(style::BACKGROUND + 0x18), 0, 0x30);
            *(self.b.interactivity_of)(window.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
            self.push(&mut window, card);
            let window = self.finish(&mut window);

            // Wrap the modal window in a `KEEP_OPEN_BOX` Clickable so clicking non-interactive text/padding inside
            // the modal registers as an inside click and doesn't trigger window-level outside-click dismiss.
            let window = self.keep_open_clickable("endcord-modal-keep", window);

            // Full-page darkened backdrop that blocks clicks to the underlying page while allowing wheel scroll.
            // Top padding aligns the modal vertically with the plugin row that opened it.
            let mut overlay = self.column(0.0);
            let style = self.style(&mut overlay);
            set(style, style::POSITION, 1u8);
            set(style, style::INSET, pixels(0.0));
            set(style, style::INSET + 8, pixels(0.0));
            set(style, style::INSET + 16, pixels(0.0));
            set(style, style::INSET + 24, pixels(0.0));
            set(style, style::PADDING, pixels(top_pad + 9.0 * motion));
            set(style, style::PADDING + 16, pixels(36.0));
            set(style, style::ALIGN_ITEMS, style::CENTER);
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [0.0f32, 0.0, 0.0, 0.66 - 0.36 * motion]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
            *(self.b.interactivity_of)(overlay.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
            self.push(&mut overlay, window);
            // Request the next frame only while opening. The UI thread owns the live App here.
            if motion > 0.0 && self.app != 0 && ENTITY_SEEN.load(Ordering::Relaxed) {
                (self.b.app_notify)(self.app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed));
            }
            self.finish(&mut overlay)
        }
    }

    /// Wraps `child` in a bare `Clickable` wired to `KEEP_OPEN_BOX` so clicks on non-interactive space inside a modal
    /// or dropdown menu increment `CONTROL_CLICKS` and aren't mistaken for an outside click.
    pub(super) unsafe fn keep_open_clickable(&self, id: &'static str, mut child: Element) -> Element {
        let Some(vtable) = BUTTON_VTABLE.get() else { return child };
        // SAFETY: per [`Ui`]; uses the static never-freed `KEEP_OPEN_BOX` without consuming a `Page::controls` slot.
        unsafe {
            let mut label = self.shared_string("");
            let mut clickable = Buf::<CLICKABLE_SIZE>::new();
            (self.b.clickable_new)(clickable.ptr(), id.as_ptr(), id.len(), label.ptr());
            let div = clickable.ptr().add(CLICKABLE_DIV);
            let style = (self.b.style_of)(div);
            set(style, style::DISPLAY, 1u8);
            set(style, style::FLEX_SHRINK, some(0.0));
            (self.b.push_child)(div, child.ptr());
            let callback = clickable.ptr().add(CLICKABLE_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, (&raw const KEEP_OPEN_BOX) as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.clickable_into_any)(element.ptr(), clickable.ptr(), &LOCATION);
            element
        }
    }

    /// The pick (or a faint placeholder) and a chevron. A click toggles the choices. Fills its box.
    pub(super) unsafe fn dropdown_field(&mut self, dropdown: &Dropdown) -> Element {
        // SAFETY: per [`Ui`]; `share` writes the text column's own style.
        unsafe {
            let mut text = self.column(0.0);
            share(self.style(&mut text));
            let tone = if dropdown.placeholder { Tone::Muted } else { Tone::Plain };
            self.push(&mut text, self.text(TEXT_LABEL, &dropdown.text, tone));
            let text = self.finish(&mut text);
            let chevron = self.icon(if dropdown.open { ICON_CHEVRON_UP } else { ICON_CHEVRON_DOWN });
            match self.field_clickable(&dropdown.text, vec![text, chevron], dropdown.open) {
                Some(field) => field,
                None => self.empty(),
            }
        }
    }

    /// The choices in a rounded list, picked ones tinted in the brand colour and checked. A searchable one has its search
    /// on top and a count of further matches at the bottom.
    pub(super) unsafe fn dropdown_menu(&mut self, dropdown: &Dropdown) -> Element {
        // SAFETY: per [`Ui`]; the list's look goes on its own style, the search field's on its Clickable's.
        unsafe {
            let mut list = self.column(2.0);
            let style = self.style(&mut list);
            share(style);
            pad(style, 4.0);
            menu_look(style);
            if let Some((search, _)) = &dropdown.search {
                let mut inside = vec![self.icon(ICON_SEARCH)];
                if !search.query.is_empty() {
                    inside.push(self.text(TEXT_SMALL_STRONG, &search.query, Tone::Plain));
                }
                if search.active {
                    inside.push(self.caret());
                }
                if search.query.is_empty() {
                    inside.push(self.text(TEXT_SMALL_STRONG, &search.placeholder, Tone::Muted));
                }
                let active = search.active;
                if let Some(field) = self.clickable_with(&search.placeholder, inside, true, |style| {
                    for (side, value) in [7.0, 8.0, 7.0, 8.0].into_iter().enumerate() {
                        set(style, style::PADDING + side * 8, pixels(value));
                    }
                    field_look(style, active);
                }) {
                    self.push(&mut list, field);
                }
                if dropdown.options.is_empty() {
                    self.push(&mut list, self.text(TEXT_SMALL, endcord_common::i18n::Language::active().text("Nothing matches what is typed."), Tone::Muted));
                }
            }
            for option in &dropdown.options {
                let mut text = self.column(0.0);
                share(self.style(&mut text));
                self.push(&mut text, self.text(TEXT_SMALL_STRONG, &option.label, Tone::Plain));
                let mut children = vec![self.finish(&mut text)];
                if option.primary {
                    children.push(self.icon(ICON_CHECK));
                }
                if let Some(choice) = self.choice(&option.label, children, option.primary) {
                    self.push(&mut list, choice);
                }
            }
            if dropdown.more > 0 {
                let more = endcord_common::i18n::Language::active().render("{0} more. Type to narrow them down.", &[&dropdown.more.to_string()]);
                self.push(&mut list, self.text(TEXT_SMALL, &more, Tone::Muted));
            }
            self.finish(&mut list)
        }
    }
}

/// How tall a popup is drawn, at most, so the grid can leave room for it under its last row
pub(super) fn estimated_height(popup: &Popup) -> f32 {
    let item = |item: &Item| -> f32 {
        match item {
            Item::Switch { description, .. } if description.is_empty() => 40.0,
            Item::Switch { .. } | Item::Button { .. } | Item::Warning { .. } => 60.0,
            Item::Color { picker, .. } => 64.0 + picker.as_ref().map_or(0.0, |picker| 320.0 + 30.0 * (picker.presets.len() / 10) as f32),
            Item::Choices { choices, .. } => 64.0 + 40.0 * (choices.len().saturating_sub(1) / 3) as f32,
            Item::Dropdown { dropdown, .. } => {
                48.0 + if dropdown.open { 8.0 + 34.0 * (dropdown.options.len() + 2 * usize::from(dropdown.search.is_some())) as f32 } else { 0.0 }
            }
            Item::Text { text, multiline, .. } => {
                let lines = if *multiline {
                    text.split('\n').map(|line| line.chars().count().div_ceil(50).max(1)).sum::<usize>()
                } else {
                    (text.chars().count() / 50).max(1)
                };
                64.0 + 22.0 * lines.saturating_sub(1) as f32
            }
            Item::Note(text) => 20.0 * (1 + text.chars().count() / 60) as f32,
            Item::KeyValue { key, value } => 20.0 * key.chars().count().max(value.chars().count()).div_ceil(28).max(1) as f32,
            Item::Static { line, .. } => 20.0 * line.text.split('\n').map(|text| text.chars().count().div_ceil(60).max(1)).sum::<usize>() as f32,
        }
    };
    let items: f32 = popup.items.iter().map(|entry| item(entry) + 2.0 * ITEM_GAP + 1.0).sum();
    // Generous: text wraps more than counted, and a panel cut off at the end of the page can't be scrolled to
    let access = if popup.permissions.is_empty() { 0.0 } else { 58.0 + 26.0 * popup.permissions.len() as f32 };
    let warning = popup.warning.as_ref().map_or(0.0, |text| 32.0 + 20.0 * text.chars().count().div_ceil(50) as f32);
    (2.0 * CARD_PADDING + 56.0 + items + access + warning) * 1.25 + 48.0
}

/// Close the frontmost overlay, retaining the underlying modal when its dropdown closes.
#[cfg(target_os = "linux")]
fn dismiss(view: &mut View) -> bool {
    if view.dropdown.take().is_some() {
        view.finding = false;
        view.find.clear();
        return true;
    }
    if view.settings.take().is_none() {
        return false;
    }
    view.picker = None;
    view.editing = None;
    true
}

#[cfg(target_os = "linux")]
pub(super) fn dismiss_open_overlays() -> bool {
    {
        let Some(mut view) = take(&VIEW) else { return false };
        if !dismiss(&mut view) {
            return false;
        }
        SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
        if view.settings.is_none() {
            DROPPING.store(false, Ordering::Relaxed);
        }
    }
    invalidate();
    redraw_outside_a_frame();
    true
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn escape_dismisses_one_layer_at_a_time() {
        let mut view = View {
            settings: Some("custom-profile".into()),
            dropdown: Some(page::DropdownId::Setting(0)),
            finding: true,
            find: "test".into(),
            ..View::default()
        };
        assert!(dismiss(&mut view));
        assert!(view.dropdown.is_none() && view.find.is_empty() && !view.finding);
        assert_eq!(view.settings.as_deref(), Some("custom-profile"));
        assert!(dismiss(&mut view));
        assert!(view.settings.is_none());
        assert!(!dismiss(&mut view));
    }
}
