//! Page layout, control creation and GPUI element construction.

use super::*;

impl Ui<'_> {
    /// Builds `page` and writes it to `out` as one element
    ///
    /// # Safety
    /// On Discord's UI thread inside a render, with `out` a 0x20-byte element slot.
    pub(super) unsafe fn page(mut self, page: &Page, out: *mut u8) {
        // SAFETY: as the caller promised. Every child pushed was built by this Ui, and the root moves into `out`.
        unsafe {
            let has_open_dropdown = page.blocks.iter().any(|block| match block {
                Block::Search { dropdowns, .. } => dropdowns.iter().any(|d| d.open),
                Block::Section(section) => section.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open)),
                _ => false,
            });
            // Build top-to-bottom so control indices always match `Page::controls`.
            let mut built = Vec::with_capacity(1 + page.blocks.len());
            built.push(self.header(&page.header));
            for block in &page.blocks {
                let element = match block {
                    Block::Section(section) => self.section(section),
                    Block::Search { search, dropdowns } => self.search_block(search, dropdowns),
                    Block::Grid(grid) => self.grid(grid),
                    Block::Actions { title, buttons } => self.actions(title, buttons),
                };
                built.push(element);
            }
            let modal = self.modal.take();
            let mut root = self.column(PAGE_GAP);
            if let Some((_, modal_height)) = &modal {
                // Ensure the page is tall enough to scroll through the entire modal window without clipping.
                set(self.style(&mut root), style::PADDING + 16, pixels(*modal_height));
            }
            if has_open_dropdown && modal.is_none() {
                // Reverse paint order so an open floating dropdown paints over later sections/grid without shifting them.
                set(self.style(&mut root), style::DIRECTION, style::COLUMN_REVERSE);
                built.reverse();
            }
            for mut child in built {
                (self.b.push_child)(root.ptr(), child.ptr());
            }
            if let Some((mut modal_layer, _)) = modal {
                // Added last so the modal window and its backdrop always paint on top of the entire page.
                (self.b.push_child)(root.ptr(), modal_layer.ptr());
            }
            (self.b.div_into_any)(out, root.ptr(), &LOCATION);
        }
    }

    /// Keep the heading flush with the page. Counts can wrap beside it, while long action groups sit below.
    unsafe fn header(&mut self, header: &Header) -> Element {
        // SAFETY: per Ui. Both style writes target rows allocated here.
        unsafe {
            let beside = matches!(header.buttons.len(), 1..=2);
            let counts = header.buttons.is_empty() && !header.filters.is_empty();
            let mut heading = self.column(12.0);
            let mut left = self.column(4.0);
            if beside || counts {
                share_at_least(self.style(&mut left), HEADER_TEXT_MIN);
            }
            self.push(&mut left, self.text(TEXT_TITLE, &header.title, Tone::Plain));
            if !header.subtitle.is_empty() {
                self.push(&mut left, self.text(TEXT_SMALL, &header.subtitle, Tone::Muted));
            }
            if let Some(status) = &header.status {
                self.push(&mut left, self.text(TEXT_SMALL_STRONG, &status.text, status.tone));
            }
            let left = self.finish(&mut left);
            if beside || counts {
                let mut top = self.row(12.0, true);
                self.push(&mut top, left);
                let actions = if counts {
                    set(self.style(&mut top), style::WRAP, 1u8);
                    self.filter_tabs(&header.filters)
                } else {
                    self.buttons_sized(&header.buttons, false, HEADER_BUTTON_MIN)
                };
                self.push(&mut top, actions);
                let top = self.finish(&mut top);
                self.push(&mut heading, top);
            } else {
                self.push(&mut heading, left);
                if !header.buttons.is_empty() {
                    let actions = self.buttons_sized(&header.buttons, true, HEADER_BUTTON_MIN);
                    self.push(&mut heading, actions);
                }
            }
            if !counts && !header.filters.is_empty() {
                let filters = self.filter_tabs(&header.filters);
                self.push(&mut heading, filters);
            }
            self.finish(&mut heading)
        }
    }

    /// Header filters are tabs. Only the current scope gets an accent and bottom rule.
    unsafe fn filter_tabs(&mut self, filters: &[PageButton]) -> Element {
        // SAFETY: per Ui. The padding and bottom border are on the new clickable only.
        unsafe {
            let mut tabs = self.row(4.0, true);
            set(self.style(&mut tabs), style::WRAP, 1u8);
            for filter in filters {
                let tone = if filter.primary { Tone::Brand } else { Tone::Muted };
                let label = self.text(TEXT_SMALL_STRONG, &filter.label, tone);
                if let Some(tab) = self.clickable_with_hover(&filter.label, vec![label], false, Some([0.0, 0.0, 0.5, 0.12]), |style| {
                    pad(style, 10.0);
                    if filter.primary {
                        let [h, s, l] = BRAND;
                        set(style, style::BORDER_WIDTHS + 16, pixels(2.0));
                        set(style, style::BORDER_COLOR, 1u32);
                        set(style, style::BORDER_COLOR + 4, [h, s, l, 1.0f32]);
                    }
                }) {
                    self.push(&mut tabs, tab);
                }
            }
            self.finish(&mut tabs)
        }
    }

    /// A row of buttons that keeps its width, or flows onto more lines with `wrap`, each at least `min_width` px wide
    unsafe fn buttons_sized(&mut self, buttons: &[PageButton], wrap: bool, min_width: f32) -> Element {
        // SAFETY: per [`Ui`]; WRAP is a byte and FLEX_SHRINK an option, both fields of the row's own style.
        unsafe {
            let mut row = self.row(8.0, true);
            let style = self.style(&mut row);
            if wrap {
                set(style, style::WRAP, 1u8);
            } else {
                set(style, style::FLEX_SHRINK, some(0.0));
            }
            for button in buttons {
                if let Some(element) = self.button_sized(&button.label, button.primary, min_width) {
                    self.push(&mut row, element);
                }
            }
            self.finish(&mut row)
        }
    }

    /// Section labels align with the page heading and the outer edge of the card.
    unsafe fn titled(&mut self, title: &str, body: Element) -> Element {
        // SAFETY: per Ui. Only builder calls.
        unsafe {
            let mut column = self.column(SECTION_GAP);
            if !title.is_empty() {
                let language = endcord_common::i18n::Language::active();
                let icon = match title {
                    value if value == language.text("General") => Some("Settings"),
                    value if value == language.text("Privacy") => Some("Shield"),
                    value if value == language.text("Files and plugins") => Some("PuzzlePiece"),
                    value if value == language.text("Developer") => Some("AngleBrackets"),
                    value if value == language.text("Troubleshooting") => Some("Bug"),
                    value if value == language.text("About") => Some("CircleInformation"),
                    value if value == language.text("Profile") => Some("Badge"),
                    value if value == language.text("Profile colors") => Some("PaintPalette"),
                    value if value == language.text("About me") => Some("Pencil"),
                    value if value == language.text("Decorations and effects") => Some("Sparkles"),
                    value if value == language.text("Popular") => Some("Star"),
                    _ => None,
                };
                let mut label = self.row(8.0, true);
                if let Some(id) = icon.and_then(icon_named) {
                    self.push(&mut label, self.icon(id));
                }
                self.push(&mut label, self.text(TEXT_NAME, title, Tone::Plain));
                let label = self.finish(&mut label);
                self.push(&mut column, label);
            }
            self.push(&mut column, body);
            self.finish(&mut column)
        }
    }

    /// A section's small title over a card of its items, dividers between them
    unsafe fn section(&mut self, section: &Section) -> Element {
        // SAFETY: per [`Ui`]; only builder calls.
        unsafe {
            let reverse_paint = section.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open));
            let mut items = Vec::with_capacity(section.items.len());
            let mut remaining = section.items.iter().peekable();
            while let Some(item) = remaining.next() {
                let profile_key = |field: &Item, expected: &str| {
                    matches!(field,
                    Item::Text{action:Action::Draft(edit),..} if matches!(edit.as_ref(),Action::Edit{plugin,key,..} if plugin==page::PROFILE_PLUGIN && key==expected))
                };
                if profile_key(item, "username")
                    && let Some(next) = remaining.next_if(|next| profile_key(next, "globalName"))
                {
                    let mut pair = self.row(16.0, false);
                    set(self.style(&mut pair), style::WRAP, 1u8);
                    for input in [item, next] {
                        let mut cell = self.column(0.0);
                        share_at_least(self.style(&mut cell), 220.0);
                        if let Some(field) = self.item(input) {
                            self.push(&mut cell, field);
                        }
                        let cell = self.finish(&mut cell);
                        self.push(&mut pair, cell);
                    }
                    items.push(self.finish(&mut pair));
                } else {
                    items.extend(self.item(item));
                }
            }
            let card = self.card(items, Look { dividers: true, reverse_paint, ..Look::default() });
            self.titled(&section.title, card)
        }
    }

    /// Equal-width cards, `columns` to a row, with empty space filling a short last row. An open popup is built in its
    /// control order and stored on `self.modal` so [`Ui::page`] mounts it as a centred modal window over the whole page.
    unsafe fn grid(&mut self, grid: &Grid) -> Element {
        // SAFETY: per [`Ui`]; spacers get `share`.
        unsafe {
            let columns = grid.columns.max(1);
            let dim = grid.popup.is_some();
            // Built top to bottom, so the controls are numbered in the page's order
            let mut rows = self.column(GRID_GAP);
            for (row_index, (cards, popup)) in grid.rows().into_iter().enumerate() {
                let mut row = self.row(GRID_GAP, false);
                for card in cards {
                    let element = self.grid_card(card, dim);
                    self.push(&mut row, element);
                }
                for _ in cards.len()..columns {
                    let mut spacer = self.div();
                    share(self.style(&mut spacer));
                    let spacer = self.finish(&mut spacer);
                    self.push(&mut row, spacer);
                }
                if let Some(popup) = popup {
                    let height = estimated_height(popup);
                    let element = self.popup(popup, 48.0 + row_index as f32 * 116.0);
                    self.modal = Some((element, height));
                }
                let row = self.finish(&mut row);
                self.push(&mut rows, row);
            }
            let rows = self.finish(&mut rows);
            self.titled(&grid.title, rows)
        }
    }

    /// One grid card taking its share of the row, dimmed while a popup is open over the grid
    unsafe fn grid_card(&mut self, card: &PageCard, dim: bool) -> Element {
        // SAFETY: per [`Ui`]; the direct writes are `share`, WRAP and FLEX_SHRINK on rows built here.
        unsafe {
            match card {
                PageCard::Plugin { name, description, on, tags, settings, .. } => {
                    // The name and its tags (wrapping under it when they don't fit), the gear and switch at the end, and
                    // the description below
                    let mut top = self.row(8.0, true);
                    let mut title = self.row(6.0, true);
                    let style = self.style(&mut title);
                    share(style);
                    set(style, style::WRAP, 1u8);
                    self.push(&mut title, self.text(TEXT_NAME, name, Tone::Plain));
                    for tag in tags {
                        self.push(&mut title, self.text(TEXT_TAG, &tag.text, tag.tone));
                    }
                    let title = self.finish(&mut title);
                    self.push(&mut top, title);
                    if settings.is_some()
                        && let Some(gear) = self.icon_button(ICON_SETTINGS, endcord_common::i18n::Language::active().text("Settings"))
                    {
                        self.push(&mut top, gear);
                    }
                    if let Some(switch) = self.bare_switch(*on) {
                        let mut end = self.row(0.0, true);
                        set(self.style(&mut end), style::FLEX_SHRINK, some(0.0));
                        self.push(&mut end, switch);
                        let end = self.finish(&mut end);
                        self.push(&mut top, end);
                    }
                    let mut children = vec![self.finish(&mut top)];
                    if !description.is_empty() {
                        children.push(self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    self.card(children, Look { gap: Some(8.0), shared: true, dim, ..Look::default() })
                }
                PageCard::Stat { label, value, detail } => {
                    let children = vec![
                        self.text(TEXT_SMALL_STRONG, label, Tone::Muted),
                        self.text(TEXT_VALUE, value, Tone::Plain),
                        self.text(TEXT_SMALL, &detail.text, detail.tone),
                    ];
                    self.card(children, Look { gap: Some(4.0), shared: true, dim, ..Look::default() })
                }
            }
        }
    }

    /// A small title over a card of buttons that wrap onto more lines
    unsafe fn actions(&mut self, title: &str, buttons: &[PageButton]) -> Element {
        // SAFETY: per [`Ui`]; only builder calls.
        unsafe {
            let row = self.buttons_sized(buttons, true, ROW_BUTTON_MIN);
            let card = self.card(vec![row], Look::default());
            self.titled(title, card)
        }
    }

    pub(super) unsafe fn item(&mut self, item: &Item) -> Option<Element> {
        // SAFETY: per [`Ui`]; every direct write is a flex or size field of a row or column built in the same arm.
        unsafe {
            match item {
                Item::Switch { label, description, on, icon, .. } => {
                    let icon = icon.as_deref().and_then(icon_named);
                    let switch = self.switch(label, description, *on)?;
                    let Some(icon) = icon else { return Some(switch) };
                    // The icon, then Discord's switch row taking the rest
                    let mut row = self.row(12.0, true);
                    let icon = self.icon(icon);
                    self.push(&mut row, icon);
                    let switch = self.shared(switch);
                    self.push(&mut row, switch);
                    Some(self.finish(&mut row))
                }
                Item::Warning { title, text, button } => {
                    let mut row = self.row(16.0, true);
                    let style = self.style(&mut row);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let icon = self.icon(ICON_WARNING);
                    self.push(&mut row, icon);
                    let mut left = self.column(2.0);
                    share_at_least(self.style(&mut left), ROW_TEXT_MIN);
                    self.push(&mut left, self.text(TEXT_NAME, title, Tone::Warning));
                    if !text.is_empty() {
                        self.push(&mut left, self.text(TEXT_SMALL, text, Tone::Muted));
                    }
                    let left = self.finish(&mut left);
                    self.push(&mut row, left);
                    let end = self.buttons_sized(std::slice::from_ref(button), false, ROW_BUTTON_MIN);
                    self.push(&mut row, end);
                    Some(self.finish(&mut row))
                }
                Item::Color { label, description, value, text, placeholder, clear, picker, .. } => {
                    // The label, then a field with the colour's square and its #rrggbb (a click shows the picker or hides
                    // it) and a cross that clears it, then the picker when it shows
                    let mut column = self.column(8.0);
                    let mut titles = self.column(2.0);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut column, titles);

                    let mut top = self.row(8.0, true);
                    let square = self.square(*value, 20.0, false);
                    let mut words = self.column(0.0);
                    share(self.style(&mut words));
                    self.push(&mut words, self.text(TEXT_SMALL_STRONG, text, if *placeholder { Tone::Muted } else { Tone::Plain }));
                    let words = self.finish(&mut words);
                    let chevron = self.icon(if picker.is_some() { ICON_CHEVRON_UP } else { ICON_CHEVRON_DOWN });
                    let field = match self.field_clickable(label, vec![square, words, chevron], picker.is_some()) {
                        Some(field) => field,
                        None => self.empty(),
                    };
                    let field = self.fixed(COLOR_FIELD_WIDTH, field);
                    self.push(&mut top, field);
                    if clear.is_some()
                        && let Some(cross) = self.icon_button(ICON_CLOSE, endcord_common::i18n::Language::active().text("Clear"))
                    {
                        self.push(&mut top, cross);
                    }
                    let top = self.finish(&mut top);
                    self.push(&mut column, top);
                    if let Some(picker) = picker {
                        let panel = self.picker(picker, *value);
                        self.push(&mut column, panel);
                    }
                    Some(self.finish(&mut column))
                }
                Item::Button { label, description, button } => {
                    let mut row = self.row(16.0, true);
                    let style = self.style(&mut row);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let mut left = self.column(3.0);
                    share_at_least(self.style(&mut left), ROW_TEXT_MIN);
                    self.push(&mut left, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut left, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let left = self.finish(&mut left);
                    self.push(&mut row, left);
                    let end = self.buttons_sized(std::slice::from_ref(button), false, ROW_BUTTON_MIN);
                    self.push(&mut row, end);
                    Some(self.finish(&mut row))
                }
                Item::Choices { label, description, choices } => {
                    let mut column = self.column(8.0);
                    let mut titles = self.column(3.0);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut column, titles);
                    let buttons = self.buttons_sized(choices, true, CHIP_BUTTON_MIN);
                    self.push(&mut column, buttons);
                    Some(self.finish(&mut column))
                }
                Item::Dropdown { label, description, dropdown } => {
                    // Label and description on the left, the field at the end, and the menu floating over items below when open
                    let mut top = self.row(16.0, true);
                    let style = self.style(&mut top);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let mut titles = self.column(3.0);
                    share_at_least(self.style(&mut titles), ROW_TEXT_MIN);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut top, titles);
                    let field = self.dropdown_field(dropdown);
                    let field = self.fixed(DROPDOWN_WIDTH, field);
                    self.push(&mut top, field);
                    if dropdown.open {
                        let menu = self.dropdown_menu(dropdown);
                        let mut shield = self.row(0.0, false);
                        let sstyle = self.style(&mut shield);
                        set(sstyle, style::POSITION, 1u8);
                        set(sstyle, style::INSET, pixels(44.0));
                        set(sstyle, style::INSET + 8, pixels(0.0));
                        set(sstyle, style::SIZE, pixels(DROPDOWN_WIDTH));
                        set(sstyle, style::FLEX_SHRINK, some(0.0));
                        *(self.b.interactivity_of)(shield.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
                        self.push(&mut shield, menu);
                        let shield = self.finish(&mut shield);
                        self.push(&mut top, shield);
                    }
                    Some(self.finish(&mut top))
                }
                Item::Text { label, description, text, placeholder, active, multiline, .. } => {
                    // Label and description over the field (its text or a faint placeholder, a caret while typing)
                    let mut column = self.column(6.0);
                    self.push(&mut column, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut column, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let mut inside = Vec::new();
                    if !text.is_empty() || *multiline {
                        let mut words = self.column(0.0);
                        let style = self.style(&mut words);
                        set(style, style::FLEX_SHRINK, some(1.0));
                        set(style, style::MIN_WIDTH, 0u64);
                        let tone = if *placeholder { Tone::Muted } else { Tone::Plain };
                        if *multiline {
                            for line in text.split('\n').take(page::MAX_MULTILINE_LINES) {
                                self.push(&mut words, self.text(TEXT_SMALL_STRONG, if line.is_empty() { " " } else { line }, tone));
                            }
                        } else {
                            self.push(&mut words, self.text(TEXT_SMALL_STRONG, text, tone));
                        }
                        let words = self.finish(&mut words);
                        inside.push(words);
                    }
                    if *active {
                        inside.push(self.caret());
                    }
                    let field = match self.field_clickable(label, inside, *active) {
                        Some(field) => field,
                        None => self.empty(),
                    };
                    self.push(&mut column, field);
                    Some(self.finish(&mut column))
                }
                Item::KeyValue { key, value } => {
                    let mut row = self.row(16.0, true);
                    let key = self.text(TEXT_LABEL, key, Tone::Plain);
                    let key = self.shared(key);
                    self.push(&mut row, key);
                    let value = self.text(TEXT_SMALL, value, Tone::Muted);
                    let value = self.shared(value);
                    self.push(&mut row, value);
                    Some(self.finish(&mut row))
                }
                Item::Static { line, strong } => {
                    let mut column = self.column(2.0);
                    for text in line.text.split('\n') {
                        self.push(
                            &mut column,
                            self.text(if *strong { TEXT_SMALL_STRONG } else { TEXT_SMALL }, if text.is_empty() { " " } else { text }, line.tone),
                        );
                    }
                    Some(self.finish(&mut column))
                }
                Item::Note(text) => {
                    let mut column = self.column(0.0);
                    let style = self.style(&mut column);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    self.push(&mut column, self.text(TEXT_SMALL, text, Tone::Muted));
                    Some(self.finish(&mut column))
                }
            }
        }
    }

    /// Not in a card: the search box across the page, then its drop-downs in equal shares, each opening under its field
    unsafe fn search_block(&mut self, search: &Search, dropdowns: &[Dropdown]) -> Element {
        // SAFETY: per [`Ui`]; only builder calls and `share` on spacers built here.
        unsafe {
            let mut column = self.row(GRID_GAP, false);
            set(self.style(&mut column), style::WRAP, 1u8);
            let field = self.search(search);
            self.push(&mut column, field);
            if !dropdowns.is_empty() {
                let mut fields = self.row(GRID_GAP, false);
                share_at_least(self.style(&mut fields), 300.0);
                for dropdown in dropdowns {
                    let field = self.dropdown_field(dropdown);
                    let field = self.shared(field);
                    self.push(&mut fields, field);
                }
                if dropdowns.iter().any(|dropdown| dropdown.open) {
                    // Float the open menu absolutely below the filter row so the plugin grid never shifts down.
                    let mut menus = self.row(GRID_GAP, false);
                    let style = self.style(&mut menus);
                    set(style, style::POSITION, 1u8);
                    set(style, style::INSET, pixels(44.0));
                    set(style, style::INSET + 8, pixels(0.0));
                    set(style, style::INSET + 24, pixels(0.0));
                    for dropdown in dropdowns {
                        let cell = if dropdown.open {
                            let menu = self.dropdown_menu(dropdown);
                            let mut shield = self.row(0.0, false);
                            share(self.style(&mut shield));
                            *(self.b.interactivity_of)(shield.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
                            self.push(&mut shield, menu);
                            self.finish(&mut shield)
                        } else {
                            let mut spacer = self.div();
                            share(self.style(&mut spacer));
                            self.finish(&mut spacer)
                        };
                        self.push(&mut menus, cell);
                    }
                    let menus = self.finish(&mut menus);
                    self.push(&mut fields, menus);
                }
                let fields = self.finish(&mut fields);
                self.push(&mut column, fields);
            }
            self.finish(&mut column)
        }
    }

    /// `element` in a box `width` wide that keeps its width
    unsafe fn fixed(&self, width: f32, element: Element) -> Element {
        // SAFETY: per [`Ui`]; SIZE is the width and FLEX_SHRINK an option, both on the wrapper's own style.
        unsafe {
            let mut wrapper = self.row(0.0, false);
            let style = self.style(&mut wrapper);
            set(style, style::SIZE, pixels(width));
            set(style, style::FLEX_SHRINK, some(0.0));
            self.push(&mut wrapper, element);
            self.finish(&mut wrapper)
        }
    }

    /// `element` in a box taking an equal share of its row
    pub(super) unsafe fn shared(&self, element: Element) -> Element {
        // SAFETY: per [`Ui`]; `share` writes the wrapper's own style.
        unsafe {
            let mut wrapper = self.row(0.0, false);
            share(self.style(&mut wrapper));
            self.push(&mut wrapper, element);
            self.finish(&mut wrapper)
        }
    }

    /// An empty element, for a control that couldn't be made
    pub(super) unsafe fn empty(&self) -> Element {
        // SAFETY: per [`Ui`]; a bare div moved straight into an element.
        unsafe {
            let mut div = self.div();
            self.finish(&mut div)
        }
    }

    unsafe fn div(&self) -> Box<Buf<DIV_SIZE>> {
        let mut div = Buf::<DIV_SIZE>::new();
        // SAFETY: per [`Ui`]; `div` writes DIV_SIZE bytes and only reads the static LOCATION.
        unsafe { (self.b.div)(div.ptr(), &LOCATION) };
        div
    }

    /// `div().flex().flex_col().gap(gap)`
    pub(super) unsafe fn column(&self, gap: f32) -> Box<Buf<DIV_SIZE>> {
        // SAFETY: per [`Ui`]. Each step moves the div before it into a new DIV_SIZE buffer. A Buf has no drop, so the
        // moved-from ones are only freed as bytes, never used again.
        unsafe {
            let mut a = self.div();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            let mut d = Buf::<DIV_SIZE>::new();
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.flex_col)(c.ptr(), b.ptr());
            (self.b.gap)(d.ptr(), c.ptr(), gap);
            d
        }
    }

    /// `div().flex().gap(gap)`, its children centred across the row when `center`, else as tall as the row
    pub(super) unsafe fn row(&self, gap: f32, center: bool) -> Box<Buf<DIV_SIZE>> {
        // SAFETY: per [`Ui`], as in [`Ui::column`]. ALIGN_ITEMS is a byte of the last div's style.
        unsafe {
            let mut a = self.div();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.gap)(c.ptr(), b.ptr(), gap);
            if center {
                set(self.style(&mut c), style::ALIGN_ITEMS, style::CENTER);
            }
            c
        }
    }

    /// The div's style, which lives inside it: valid while `div` is
    pub(super) unsafe fn style(&self, div: &mut Buf<DIV_SIZE>) -> *mut u8 {
        // SAFETY: per [`Ui`]; `div` is a live div built by this Ui.
        unsafe { (self.b.style_of)(div.ptr()) }
    }

    /// Moves `element` into `div`. Only its box is freed here.
    #[allow(clippy::boxed_local, reason = "elements are always built in a box, and this one is spent here")]
    pub(super) unsafe fn push(&self, div: &mut Buf<DIV_SIZE>, mut element: Element) {
        // SAFETY: per [`Ui`]. The element moves into the div, and a Buf has no drop, so its box frees only bytes.
        unsafe { (self.b.push_child)(div.ptr(), element.ptr()) };
    }

    /// Moves `div` into an element. Callers never touch `div` again.
    pub(super) unsafe fn finish(&self, div: &mut Buf<DIV_SIZE>) -> Element {
        let mut element = Buf::<ANY_SIZE>::new();
        // SAFETY: per [`Ui`]; writes ANY_SIZE bytes, and every caller drops `div` unused after this.
        unsafe { (self.b.div_into_any)(element.ptr(), div.ptr(), &LOCATION) };
        element
    }

    /// A themed card holding `items` in a column, as `look` says
    pub(super) unsafe fn card(&self, items: Vec<Element>, look: Look) -> Element {
        // SAFETY: per [`Ui`]. The card's style starts at its base and CARD_PADDED is a flag byte inside CARD_SIZE. Each
        // item and divider is moved into the card.
        unsafe {
            let mut card = Buf::<CARD_SIZE>::new();
            (self.b.card_new)(card.ptr());
            let base = card.ptr();
            *base.add(CARD_PADDED) = 1;
            set(base, style::DISPLAY, 1u8);
            set(base, style::DIRECTION, if look.reverse_paint { style::COLUMN_REVERSE } else { 1u8 });
            let gap = look.gap.unwrap_or(ITEM_GAP);
            set(base, style::GAP, pixels(gap));
            set(base, style::GAP + 8, pixels(gap));
            pad(base, CARD_PADDING);
            if look.shared {
                share(base);
            }
            if look.dim {
                set(base, style::OPACITY, some(DIMMED));
            }
            if let Some(width) = look.width {
                set(base, style::SIZE, pixels(width));
                set(base, style::FLEX_SHRINK, some(0.0));
            }
            let mut entries = Vec::with_capacity(if look.dividers { items.len() * 2 } else { items.len() });
            for (index, item) in items.into_iter().enumerate() {
                if look.dividers && index > 0 {
                    let mut divider = Buf::<DIVIDER_SIZE>::new();
                    (self.b.divider_new)(divider.ptr());
                    let mut element = Buf::<ANY_SIZE>::new();
                    (self.b.divider_into_any)(element.ptr(), divider.ptr(), &LOCATION);
                    entries.push(element);
                }
                entries.push(item);
            }
            if look.reverse_paint {
                entries.reverse();
            }
            for mut entry in entries {
                (self.b.card_push)(card.ptr(), entry.ptr());
            }
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.card_into_any)(element.ptr(), card.ptr(), &LOCATION);
            element
        }
    }

    /// A SharedString holding a copy of `text`
    pub(super) unsafe fn shared_string(&self, text: &str) -> Box<Buf<SHARED_STRING_SIZE>> {
        let mut string = Buf::<SHARED_STRING_SIZE>::new();
        // SAFETY: per [`Ui`]; the builder copies `text.len()` bytes out of `text`, which outlives the call.
        unsafe { (self.b.shared_string)(string.ptr(), text.as_ptr(), text.len()) };
        string
    }

    /// A mana Text of `variant` in `tone`
    pub(super) unsafe fn text(&self, variant: u16, text: &str, tone: Tone) -> Element {
        // SAFETY: per [`Ui`]; the Text's style sits at TEXT_STYLE inside its TEXT_SIZE buffer. `text_new` is the
        // measured `SharedString` overload, which moves the 24-byte value out of `string`. `string` must not be
        // passed to the `String` overload, whose drop would free the tag and pointer as a heap buffer.
        unsafe {
            let mut string = self.shared_string(text);
            let mut value = Buf::<TEXT_SIZE>::new();
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.text_new)(value.ptr(), variant, string.ptr(), &LOCATION);
            let style = value.ptr().add(TEXT_STYLE);
            match tone_color(tone) {
                Some(hsl) => {
                    set(value.ptr(), TEXT_COLOR_MODE, TEXT_COLOR_INHERIT);
                    color(style, hsl);
                }
                None if tone == Tone::Muted => set(style, style::OPACITY, some(MUTED)),
                None => {}
            }
            (self.b.text_into_any)(element.ptr(), value.ptr(), &LOCATION);
            element
        }
    }

    /// The next control's number, id and callback box, or None once they run out
    fn control(&mut self) -> Option<(&'static str, &'static RcBox)> {
        let index = self.next;
        let (ids, boxes) = (CONTROL_IDS.get()?, BOXES.get()?);
        let found = (ids.get(index).copied()?, boxes.get(index)?);
        self.next += 1;
        Some(found)
    }

    /// The theme's icon colour word, from the theme Discord is drawing with
    unsafe fn icon_color(&self) -> Option<u32> {
        if self.app == 0 {
            return None;
        }
        // SAFETY: per [`Ui`]; the App and its theme remain live during the UI-thread render.
        unsafe { theme_icon_color((self.b.theme_of)(self.app as *mut u8) as usize) }
    }

    /// One of Discord's icons, in the theme's icon colour
    pub(super) unsafe fn icon(&self, icon_id: u16) -> Element {
        // SAFETY: per [`Ui`]. The icon is plain data: its tag, scale, colour, id and a flag byte at 0x3b, all inside
        // ICON_SIZE. The id is this build's number for the icon, so it stays inside Discord's set.
        unsafe {
            let Some(icon_id) = native_map::icon_number(icon_id) else { return self.empty() };
            // Discord's light grey (`#b5bac1`) when the theme can't be read
            let color = self.icon_color().unwrap_or(0xb5ba_c1ff);
            let mut icon = Buf::<ICON_SIZE>::new();
            let base = icon.ptr();
            set(base, 0, 2u64);
            set(base, ICON_SCALE, 3u32);
            set(base, ICON_COLOR, color);
            set(base, ICON_ID, icon_id);
            *base.add(0x3b) = 1;
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.icon_into_any)(element.ptr(), icon.ptr(), &LOCATION);
            element
        }
    }

    /// Discord's bare clickable area, holding `children` in a row and using the next control. `grow` takes the rest of
    /// the row.
    unsafe fn clickable(&mut self, label: &str, children: Vec<Element>, grow: bool, padding: f32) -> Option<Element> {
        // SAFETY: per [`Ui`]; `pad` writes the Clickable's own style.
        unsafe { self.clickable_with(label, children, grow, |style| pad(style, padding)) }
    }

    /// A drop-down's field: a Clickable with the look of a field, `[top, right, bottom, left]` padding
    pub(super) unsafe fn field_clickable(&mut self, label: &str, children: Vec<Element>, active: bool) -> Option<Element> {
        // SAFETY: per [`Ui`]; the closure writes padding and the field look on the Clickable's own style.
        unsafe {
            self.clickable_with_hover(label, children, true, Some([0.0, 0.0, 1.0, 0.05]), |style| {
                for (side, value) in [9.0, 10.0, 9.0, 12.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                field_look(style, active);
            })
        }
    }

    /// One of a drop-down's choices: a Clickable across the list, washed in the brand colour when `picked`
    pub(super) unsafe fn choice(&mut self, label: &str, children: Vec<Element>, picked: bool) -> Option<Element> {
        let hover = if picked {
            let [h, s, l] = BRAND;
            [h, s, l, 0.24]
        } else {
            [0.0, 0.0, 1.0, 0.09]
        };
        // SAFETY: per [`Ui`]; the closure writes the Clickable's own style. The zeroed 0x30 bytes end where PADDING
        // starts.
        unsafe {
            self.clickable_with_hover(label, children, true, Some(hover), |style| {
                for (side, value) in [7.0, 8.0, 7.0, 10.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(4.0));
                }
                if picked {
                    let [h, s, l] = BRAND;
                    set(style, style::BACKGROUND, 0u64);
                    set(style, style::BACKGROUND + 8, [h, s, l, 0.16f32]);
                    std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                }
            })
        }
    }

    /// Attaches a native GPUI `hover_style` background tint to `div`, allocated with Discord's `__rust_alloc`.
    unsafe fn set_hover_bg(&self, div: *mut u8, bg: [f32; 4]) {
        type DiscordAlloc = unsafe extern "C" fn(usize, usize) -> *mut u8;
        let alloc_addr = DISCORD_ALLOC.load(Ordering::Relaxed);
        let hover_offset = HOVER_STYLE_OFFSET.load(Ordering::Relaxed);
        if alloc_addr == 0 || hover_offset == 0 {
            return;
        }
        // SAFETY: per [`Ui`]. `DEFAULT_STYLE` snapshots a fresh `StyleRefinement::default()` (pure scalar fields, zero
        // owned heap pointers). `DISCORD_ALLOC` is Discord's own `__rust_alloc`, matching GPUI's drop deallocator, and
        // `hover_offset` is `Interactivity::hover_style` resolved from `Interactivity::new` during `prepare()`.
        unsafe {
            let template = DEFAULT_STYLE.get_or_init(|| {
                let mut fresh = self.div();
                let mut bytes = [0u8; STYLE_REFINEMENT_SIZE];
                std::ptr::copy_nonoverlapping((self.b.style_of)(fresh.ptr()), bytes.as_mut_ptr(), STYLE_REFINEMENT_SIZE);
                bytes
            });
            let interactivity = (self.b.interactivity_of)(div);
            let hover_slot = interactivity.add(hover_offset) as *mut *mut u8;
            let existing = std::ptr::read_unaligned(hover_slot);
            let target = if !existing.is_null() {
                existing
            } else {
                let alloc: DiscordAlloc = std::mem::transmute(alloc_addr);
                let slot = alloc(STYLE_REFINEMENT_SIZE, 8);
                if slot.is_null() {
                    return;
                }
                std::ptr::copy_nonoverlapping(template.as_ptr(), slot, STYLE_REFINEMENT_SIZE);
                std::ptr::write_unaligned(hover_slot, slot);
                slot
            };
            set(target, style::BACKGROUND, 0u64);
            set(target, style::BACKGROUND + 8, bg);
            std::ptr::write_bytes(target.add(style::BACKGROUND + 0x18), 0, 0x30);
        }
    }

    /// A Clickable using the next control, `children` centred in a row 8 px apart, styled by `look` (padding at least)
    pub(super) unsafe fn clickable_with(&mut self, label: &str, children: Vec<Element>, grow: bool, look: impl FnOnce(*mut u8)) -> Option<Element> {
        // SAFETY: forwards to `clickable_with_hover` with no hover override.
        unsafe { self.clickable_with_hover(label, children, grow, None, look) }
    }

    /// Like [`Ui::clickable_with`], additionally applying a native GPUI `hover_style` background when `hover_bg` is set.
    unsafe fn clickable_with_hover(
        &mut self,
        label: &str,
        children: Vec<Element>,
        grow: bool,
        hover_bg: Option<[f32; 4]>,
        look: impl FnOnce(*mut u8),
    ) -> Option<Element> {
        let vtable = BUTTON_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. The Clickable's div and callback slot lie inside CLICKABLE_SIZE as measured, and the slot
        // takes an `Rc<dyn Fn>` made of one of our never-freed boxes and its vtable. `look` writes the div's style.
        unsafe {
            let mut label = self.shared_string(label);
            let mut clickable = Buf::<CLICKABLE_SIZE>::new();
            (self.b.clickable_new)(clickable.ptr(), id.as_ptr(), id.len(), label.ptr());
            let div = clickable.ptr().add(CLICKABLE_DIV);
            let style = (self.b.style_of)(div);
            set(style, style::DISPLAY, 1u8);
            set(style, style::ALIGN_ITEMS, style::CENTER);
            set(style, style::GAP, pixels(8.0));
            set(style, style::GAP + 8, pixels(8.0));
            if grow {
                share(style);
            } else {
                set(style, style::FLEX_SHRINK, some(0.0));
            }
            look(style);
            if let Some(bg) = hover_bg {
                self.set_hover_bg(div, bg);
            }
            for mut child in children {
                (self.b.push_child)(div, child.ptr());
            }
            let callback = clickable.ptr().add(CLICKABLE_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.clickable_into_any)(element.ptr(), clickable.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// One of Discord's icons as a button with no text (a plugin's settings gear, a close cross)
    pub(super) unsafe fn icon_button(&mut self, icon_id: u16, label: &str) -> Option<Element> {
        // SAFETY: per [`Ui`]; padding and rounded corners go on the Clickable's own style.
        unsafe {
            let icon = self.icon(icon_id);
            self.clickable_with_hover(label, vec![icon], false, Some([0.0, 0.0, 1.0, 0.09]), |style| {
                pad(style, 6.0);
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                }
            })
        }
    }

    /// A rounded `size`-pixel square of `rgb` (`0xRRGGBB`). None draws an empty outlined square.
    unsafe fn square(&self, rgb: Option<u32>, size: f32, picked: bool) -> Element {
        // SAFETY: per [`Ui`]; `paint_square` writes the square's own style.
        unsafe {
            let mut square = self.div();
            let style = self.style(&mut square);
            paint_square(style, rgb, size, picked);
            self.finish(&mut square)
        }
    }

    /// A colour to pick: a small square that is a control, outlined in white when it is the colour set
    unsafe fn swatch(&mut self, label: &str, rgb: u32, picked: bool) -> Option<Element> {
        // SAFETY: per [`Ui`]; `paint_square` writes the Clickable's own style.
        unsafe {
            self.clickable_with(label, Vec::new(), false, |style| {
                paint_square(style, Some(rgb), 24.0, picked);
            })
        }
    }

    /// Laid out like a browser's picker: the shade square, then eyedropper, colour and hue bar, then the numbers with the
    /// RGB/HSL/hex switch, then swatches. Controls go in that order, matching [`Page::controls`].
    unsafe fn picker(&mut self, picker: &Picker, value: Option<u32>) -> Element {
        // SAFETY: per [`Ui`]; each `set`, `gradient` and `paint_square` writes the style of a div or Clickable built here.
        // The zeroed 0x30 bytes end where PADDING starts.
        unsafe {
            let width = PICKER_CELL * picker.columns as f32;
            let mut panel = self.column(10.0);
            let style = self.style(&mut panel);
            pad(style, 12.0);
            field_look(style, false);
            set(style, style::SIZE, pixels(width + 24.0));
            set(style, style::FLEX_SHRINK, some(0.0));

            let square = self.picker_square(picker);
            self.push(&mut panel, square);

            // The eyedropper (Windows only; on Linux skip rendering while still claiming its catalog control slot)
            let mut middle = self.row(8.0, true);
            #[cfg(windows)]
            {
                let dropper = self.icon(ICON_EYEDROPPER);
                let dropping = picker.dropping;
                if let Some(button) =
                    self.clickable_with(endcord_common::i18n::Language::active().text("Pick a colour from the screen"), vec![dropper], false, |style| {
                        pad(style, 4.0);
                        for corner in 0..4 {
                            set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                        }
                        if dropping {
                            let [h, s, l] = BRAND;
                            set(style, style::BACKGROUND, 0u64);
                            set(style, style::BACKGROUND + 8, [h, s, l, 0.3f32]);
                            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                        }
                    })
                {
                    self.push(&mut middle, button);
                }
            }
            #[cfg(not(windows))]
            {
                let _ = self.control();
            }
            let mut circle = self.div();
            let style = self.style(&mut circle);
            paint_square(style, value, 28.0, false);
            for corner in 0..4 {
                set(style, style::CORNER_RADII + corner * 8, pixels(14.0));
            }
            let circle = self.finish(&mut circle);
            self.push(&mut middle, circle);
            let mut bar = self.row(0.0, false);
            set(self.style(&mut bar), style::FLEX_SHRINK, some(0.0));
            let count = picker.hues.len();
            let slice = (width - 76.0) / count.max(1) as f32;
            for (index, hue) in picker.hues.iter().enumerate() {
                let end = picker.hues.get(index + 1).map_or(picker.hues[0].rgb, |next| next.rgb);
                let (first, last, picked) = (index == 0, index + 1 == count, hue.picked);
                let name = endcord_common::i18n::Language::active().render("Hue {0}", &[&(index * 360 / count.max(1)).to_string()]);
                if let Some(cell) = self.clickable_with(&name, Vec::new(), false, |style| {
                    set(style, style::SIZE, pixels(slice));
                    set(style, style::SIZE + 8, pixels(14.0));
                    gradient(style, 90.0, hsla(hue.rgb), hsla(end));
                    // Rounded ends, like a slider's track
                    if first {
                        set(style, style::CORNER_RADII, pixels(7.0));
                        set(style, style::CORNER_RADII + 24, pixels(7.0));
                    }
                    if last {
                        set(style, style::CORNER_RADII + 8, pixels(7.0));
                        set(style, style::CORNER_RADII + 16, pixels(7.0));
                    }
                    if picked {
                        ring(style, 2.0, false);
                    }
                }) {
                    self.push(&mut bar, cell);
                }
            }
            let bar = self.finish(&mut bar);
            self.push(&mut middle, bar);
            let middle = self.finish(&mut middle);
            self.push(&mut panel, middle);

            // The numbers, each over its label, then the switch between RGB, HSL and hex
            let mut numbers = self.row(8.0, false);
            for field in &picker.fields {
                // The column stretches its children across, so the field is as wide as its share of the row
                let mut cell = self.column(4.0);
                share(self.style(&mut cell));
                let mut inside = vec![self.text(TEXT_SMALL_STRONG, &field.text, Tone::Plain)];
                if field.active {
                    inside.push(self.caret());
                }
                let active = field.active;
                if let Some(input) = self.clickable_with(&field.label, inside, false, |style| {
                    for (side, value) in [6.0, 8.0, 6.0, 8.0].into_iter().enumerate() {
                        set(style, style::PADDING + side * 8, pixels(value));
                    }
                    set(style, style::JUSTIFY, style::CENTER);
                    field_look(style, active);
                }) {
                    self.push(&mut cell, input);
                }
                let mut under = self.row(0.0, false);
                set(self.style(&mut under), style::JUSTIFY, style::CENTER);
                self.push(&mut under, self.text(TEXT_TAG, &field.label, Tone::Muted));
                let under = self.finish(&mut under);
                self.push(&mut cell, under);
                let cell = self.finish(&mut cell);
                self.push(&mut numbers, cell);
            }
            if let Some(mode) = self.icon_button(ICON_ARROWS_UP_DOWN, endcord_common::i18n::Language::active().text("Switch between RGB, HSL and hex")) {
                self.push(&mut numbers, mode);
            }
            let numbers = self.finish(&mut numbers);
            self.push(&mut panel, numbers);
            if picker.dropping {
                self.push(
                    &mut panel,
                    self.text(
                        TEXT_SMALL,
                        endcord_common::i18n::Language::active().text("Click anywhere in Discord to take its colour. Esc puts the eyedropper away."),
                        Tone::Brand,
                    ),
                );
            }

            let mut presets = self.row(6.0, false);
            set(self.style(&mut presets), style::WRAP, 1u8);
            for preset in &picker.presets {
                let name = format!("#{:06x}", preset.rgb);
                if let Some(square) = self.swatch(&name, preset.rgb, preset.picked) {
                    self.push(&mut presets, square);
                }
            }
            let presets = self.finish(&mut presets);
            self.push(&mut panel, presets);
            self.finish(&mut panel)
        }
    }

    /// The picker's square: white to the hue left to right, then clear to black top to bottom over it, and over both
    /// the cells, each a colour to pick (a ring marks the one nearest the colour set)
    unsafe fn picker_square(&mut self, picker: &Picker) -> Element {
        // SAFETY: per [`Ui`]; `sized` and `gradient` write the base row's and shade column's styles, and each cell's
        // closure its own Clickable's.
        unsafe {
            let columns = picker.columns.max(1);
            let rows = picker.cells.len().div_ceil(columns);
            let (width, height) = (PICKER_CELL * columns as f32, PICKER_CELL * rows as f32);
            let sized = |style: *mut u8| {
                set(style, style::SIZE, pixels(width));
                set(style, style::SIZE + 8, pixels(height));
                set(style, style::FLEX_SHRINK, some(0.0));
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                }
            };
            let mut base = self.row(0.0, false);
            let style = self.style(&mut base);
            sized(style);
            gradient(style, 90.0, [0.0, 0.0, 1.0, 1.0], [f32::from(picker.hue) / 360.0, 1.0, 0.5, 1.0]);
            let mut shade = self.column(0.0);
            let style = self.style(&mut shade);
            sized(style);
            gradient(style, 180.0, [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
            for line in picker.cells.chunks(columns) {
                let mut row = self.row(0.0, false);
                for cell in line {
                    let (picked, light) = (cell.picked, hsl(cell.rgb)[2] > 0.6);
                    let name = format!("#{:06x}", cell.rgb);
                    if let Some(element) = self.clickable_with(&name, Vec::new(), false, |style| {
                        set(style, style::SIZE, pixels(PICKER_CELL));
                        set(style, style::SIZE + 8, pixels(PICKER_CELL));
                        if picked {
                            ring(style, PICKER_CELL / 2.0, light);
                        }
                    }) {
                        self.push(&mut row, element);
                    }
                }
                let row = self.finish(&mut row);
                self.push(&mut shade, row);
            }
            let shade = self.finish(&mut shade);
            self.push(&mut base, shade);
            self.finish(&mut base)
        }
    }

    /// A rounded field with a search icon, its text or a faint placeholder, a caret while it takes keys, and a cross
    /// that empties it. Clicking the field sends keys to it.
    unsafe fn search(&mut self, search: &Search) -> Element {
        // SAFETY: per [`Ui`]; padding and the field look go on the field row's own style.
        unsafe {
            let mut field = self.row(8.0, true);
            let style = self.style(&mut field);
            share_at_least(style, 260.0);
            set(style, style::PADDING, pixels(5.0));
            set(style, style::PADDING + 8, pixels(8.0));
            set(style, style::PADDING + 16, pixels(5.0));
            set(style, style::PADDING + 24, pixels(12.0));
            field_look(style, search.active);

            let mut inside = vec![self.icon(ICON_SEARCH)];
            if !search.query.is_empty() {
                inside.push(self.text(TEXT_LABEL, &search.query, Tone::Plain));
            }
            if search.active {
                inside.push(self.caret());
            }
            if search.query.is_empty() {
                inside.push(self.text(TEXT_LABEL, &search.placeholder, Tone::Muted));
            }
            if let Some(clickable) = self.clickable(&search.placeholder, inside, true, 4.0) {
                self.push(&mut field, clickable);
            }
            if search.clear
                && let Some(clear) = self.icon_button(ICON_CLOSE, endcord_common::i18n::Language::active().text("Clear search"))
            {
                self.push(&mut field, clear);
            }
            self.finish(&mut field)
        }
    }

    /// A thin upright bar in the brand colour where the next key goes
    pub(super) unsafe fn caret(&self) -> Element {
        // SAFETY: per [`Ui`]; size and background go on the caret's own style. The zeroed 0x30 bytes end where PADDING
        // starts.
        unsafe {
            let mut caret = self.div();
            let style = self.style(&mut caret);
            set(style, style::SIZE, pixels(2.0));
            set(style, style::SIZE + 8, pixels(18.0));
            set(style, style::FLEX_SHRINK, some(0.0));
            let [h, s, l] = BRAND;
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [h, s, l, 1.0f32]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
            self.finish(&mut caret)
        }
    }

    /// Discord's switch on its own, with no label
    unsafe fn bare_switch(&mut self, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. The callback slot lies inside SWITCH_SIZE and takes one of our never-freed boxes and its
        // vtable. `id` is a leaked string, so it outlives the switch.
        unsafe {
            let mut switch = Buf::<SWITCH_SIZE>::new();
            (self.b.switch_new)(switch.ptr(), id.as_ptr(), id.len(), on);
            let callback = switch.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.switch_into_any)(element.ptr(), switch.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// Discord's settings switch row on Phoenix 2.0: label and description, with the switch at the end. `switch_new`
    /// initializes SWITCH_SIZE bytes with its inner Field in 0..SWITCH_FIELD_SIZE; `switch_label` and
    /// `switch_description` move that Field into a new SWITCH_FIELD_SIZE buffer which is copied back over the
    /// switch's start before writing the callback at SWITCH_CALLBACK.
    unsafe fn switch(&mut self, label: &str, description: &str, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. `switch_new` initializes SWITCH_SIZE bytes with its inner Field in 0..SWITCH_FIELD_SIZE;
        // `switch_label` and `switch_description` move that Field into a new SWITCH_FIELD_SIZE buffer which is copied
        // back over the switch's start before writing the callback at SWITCH_CALLBACK.
        unsafe {
            let mut switch = Buf::<SWITCH_SIZE>::new();
            (self.b.switch_new)(switch.ptr(), id.as_ptr(), id.len(), on);
            let mut field_in = Buf::<SWITCH_FIELD_SIZE>::new();
            std::ptr::copy_nonoverlapping(switch.ptr(), field_in.ptr(), SWITCH_FIELD_SIZE);
            let mut field_labeled = Buf::<SWITCH_FIELD_SIZE>::new();
            let mut label = self.shared_string(label);
            (self.b.switch_label)(field_labeled.ptr(), field_in.ptr(), label.ptr());
            let mut field_described = Buf::<SWITCH_FIELD_SIZE>::new();
            let field_out = if description.is_empty() {
                field_labeled.ptr()
            } else {
                let mut description = self.shared_string(description);
                (self.b.switch_description)(field_described.ptr(), field_labeled.ptr(), description.ptr());
                field_described.ptr()
            };
            std::ptr::copy_nonoverlapping(field_out, switch.ptr(), SWITCH_FIELD_SIZE);
            let callback = switch.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.switch_into_any)(element.ptr(), switch.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// Consistent, proportional button built on Discord's `Clickable`: uniform 34 px height, 8 px rounded corners,
    /// crisp border, centred label, and a minimum width that keeps every button across rows and headers aligned.
    unsafe fn button_sized(&mut self, label: &str, primary: bool, min_width: f32) -> Option<Element> {
        let hover = if primary {
            let [h, s, l] = BLURPLE;
            [h, s, (l - 0.07).max(0.0), 1.0f32]
        } else {
            [0.0f32, 0.0, 1.0, 0.13]
        };
        // SAFETY: per [`Ui`]; every field written lies inside the Clickable's `StyleRefinement` as measured.
        unsafe {
            let text = self.text(TEXT_SMALL_STRONG, label, Tone::Plain);
            self.clickable_with_hover(label, vec![text], false, Some(hover), |style| {
                set(style, style::SIZE + 8, pixels(BUTTON_HEIGHT));
                set(style, style::MIN_WIDTH, pixels(min_width));
                set(style, style::JUSTIFY, style::CENTER);
                for (side, value) in [0.0, 14.0, 0.0, 14.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
                }
                for side in 0..4 {
                    set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
                }
                let (bg, border) = if primary {
                    let [h, s, l] = BLURPLE;
                    ([h, s, l, 1.0f32], [h, s, (l + 0.06).min(1.0), 0.45f32])
                } else {
                    ([0.0f32, 0.0, 1.0, 0.07], [0.0f32, 0.0, 1.0, 0.14])
                };
                set(style, style::BACKGROUND, 0u64);
                set(style, style::BACKGROUND + 8, bg);
                std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                set(style, style::BORDER_COLOR, 1u32);
                set(style, style::BORDER_COLOR + 4, border);
            })
        }
    }
}

/// The caller must keep the measured theme layout and its color allocation alive through this read.
unsafe fn theme_icon_color(theme: usize) -> Option<u32> {
    if theme == 0 {
        return None;
    }
    let fields = theme.checked_add(0x10)?;
    if !crate::settings::readable(fields, 2 * std::mem::size_of::<usize>()) {
        return None;
    }
    // SAFETY: the two fields are readable and live for the duration specified by the caller.
    let (tag, at) = unsafe { (std::ptr::read_unaligned(fields as *const usize), std::ptr::read_unaligned(fields.checked_add(8)? as *const usize)) };
    if at == 0 {
        return None;
    }
    let colors = match tag {
        0 => at,
        1 => at.checked_add(THEME_REF_ALT_OFFSET)?,
        _ => at.checked_add(0x10)?,
    };
    let address = colors.checked_add(THEME_ICON_COLOR)?;
    if !crate::settings::readable(address, 4) {
        return None;
    }
    // SAFETY: the color word is readable and the allocation remains live.
    Some(unsafe { std::ptr::read_unaligned(address as *const u32) })
}

#[test]
fn theme_icon_read_rejects_missing_fields_and_overflow() {
    let mut theme = [0usize; 4];
    let mut colors = vec![0u8; THEME_ICON_COLOR + 4];
    colors[THEME_ICON_COLOR..].copy_from_slice(&0x1122_3344u32.to_ne_bytes());
    theme[3] = colors.as_ptr() as usize;
    // SAFETY: both arrays are alive throughout the read; null and overflow are rejected before dereferencing.
    unsafe {
        assert_eq!(theme_icon_color(theme.as_ptr() as usize), Some(0x1122_3344));
        assert_eq!(theme_icon_color(0), None);
        assert_eq!(theme_icon_color(usize::MAX), None);
        theme[2] = 1;
        theme[3] = usize::MAX - 1;
        assert_eq!(theme_icon_color(theme.as_ptr() as usize), None);
        theme[3] = 0;
        assert_eq!(theme_icon_color(theme.as_ptr() as usize), None);
    }
}
