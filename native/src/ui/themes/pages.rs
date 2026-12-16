use super::*;
use crate::themes::PageIcon;

impl Selection {
    pub(in crate::ui) fn title(self, page: Page) -> String {
        if let Page::Custom(index) = page
            && let Some(title) = self.current(|p| p.page(index).map(|v| v.title.clone()))
        {
            return title;
        }
        page.title().to_owned()
    }

    pub(super) fn icon(self, page: Page) -> &'static str {
        let Page::Custom(index) = page else {
            return page.path();
        };
        match self.current(|p| p.page(index).map(|v| v.icon)) {
            Some(PageIcon::Sliders) => {
                "M3 6h4m4 0h10M3 12h10m4 0h4M3 18h4m4 0h10M7 4h4v4H7zM13 10h4v4h-4zM7 16h4v4H7z"
            }
            Some(PageIcon::Bookmark) => "M6 3h12v18l-6-4-6 4z",
            Some(PageIcon::Layers) => Page::Providers.path(),
            _ => page.path(),
        }
    }
}

pub(in crate::ui) fn custom_page(s: State, index: u8) -> View {
    let Some(layouts) = s
        .themes
        .current(|p| p.page(index).map(|page| page.layouts.clone()))
    else {
        return button("返回概览", move || s.goto(Page::Overview));
    };
    let small = computed(frame::compact);
    let stages = [1, 2, 3].map(Entrance::stage);
    provide_context(stages[2]);
    scrolled(view().child(dynamic(move || {
        let layout = layouts.at(small.get());
        untracked(|| {
            stack().children(
                layout
                    .iter()
                    .enumerate()
                    .map(|(i, item)| stages[i.min(2)].reveal(dashboard::widget(s, item), 5.)),
            )
        })
    })))
}

pub(super) fn link_card(s: State, page: Page) -> View {
    let title = s.themes.title(page);
    control(format!("前往{title}"), move || s.follow_card(page))
        .bg(surface())
        .border_1()
        .border_color(border())
        .rounded(nsh_base::theme().radius)
        .p(px(16.))
        .gap(px(12.))
        .hover(|h| h.bg(hover()).border_color(selected_edge()))
        .child(
            row()
                .gap(px(8.))
                .child(icon(s.themes.icon(page), 18., accent()))
                .child(heading(title).flex_1().truncate())
                .child(icon("M9 5l7 7-7 7", 15., muted())),
        )
}

pub(super) fn setting(s: State, key: &str) -> View {
    let Some(title) = s
        .themes
        .current(|p| p.settings.get(key).map(|v| v.label.clone()))
    else {
        return view();
    };
    let key = key.to_owned();
    let id = key.clone();
    let enabled = computed(move || s.themes.setting(&id));
    control(title.clone(), move || {
        let value = !enabled.get();
        s.themes.change(s, |prefs| {
            prefs.settings.insert(key.clone(), value);
        });
    })
    .role(AccessibilityRole::Switch)
    .accessibility_state(move || switch_state(enabled.get()))
    .disabled(move || pending(s))
    .flex_row()
    .items_center()
    .gap(px(12.))
    .min_h(px(38.))
    .px(px(6.))
    .hover(|h| h.bg(hover()))
    .child(label(title).flex_1().truncate())
    .child(switch_track(
        move || enabled.get(),
        (34., 20., 14.),
        primary(),
        switch_off(),
        on_primary(),
    ))
}

fn move_link(s: State, index: usize, delta: isize) {
    let mut order = s.themes.order();
    let next = index.saturating_add_signed(delta);
    if index >= order.len() || next >= order.len() || next == index {
        return;
    }
    order.swap(index, next);
    s.themes.change(s, |prefs| prefs.order = order);
}

pub(super) fn nav_order(s: State) -> View {
    let order = computed(move || s.themes.order());
    view()
        .gap(px(8.))
        .child(
            row().child(heading("顶部栏顺序")).child(spacer()).child(
                button("恢复默认顺序", move || {
                    s.themes.change(s, |prefs| prefs.order.clear())
                })
                .disabled(move || {
                    pending(s) || s.themes.preferences.with(|prefs| prefs.order.is_empty())
                }),
            ),
        )
        .child(dynamic(move || {
            let order = order.get();
            let count = order.len();
            view()
                .gap(px(4.))
                .children(order.iter().enumerate().filter_map(|(i, key)| {
                    let (path, title) = frame::top_link(s, key)?;
                    Some(
                        row()
                            .gap(px(9.))
                            .h(px(38.))
                            .px(px(9.))
                            .bg(inset())
                            .rounded(px(9.))
                            .child(secondary(format!("{:02}", i + 1)))
                            .child(icon(path, 16., accent()))
                            .child(label(title.clone()).flex_1().truncate())
                            .child(
                                icon_button(
                                    format!("上移{title}"),
                                    "M5 15l7-7 7 7",
                                    ink(),
                                    move || move_link(s, i, -1),
                                )
                                .disabled(move || i == 0 || pending(s)),
                            )
                            .child(
                                icon_button(
                                    format!("下移{title}"),
                                    "M5 9l7 7 7-7",
                                    ink(),
                                    move || move_link(s, i, 1),
                                )
                                .disabled(move || i + 1 == count || pending(s)),
                            ),
                    )
                }))
        }))
}
