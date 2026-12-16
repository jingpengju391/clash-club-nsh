use super::*;
use crate::themes::{Nav, Slot, Widget};

pub(super) fn compact() -> bool {
    window().width.0 < 1050.
}

pub(in crate::ui) fn workspace(s: State) -> Option<View> {
    let shell = s.themes.current(|p| p.shell.clone())?;
    let small = computed(compact);
    let frames = Arc::new(shell);
    let nav = frames.clone();
    let order = computed(move || s.themes.preferences.with(|p| p.order.clone()));
    // The app keeps its own drag region, command palette, and escape
    // route back to the store even if a plugin mis-sizes its body.
    let top = row()
        .window_drag(true)
        .h(px(TITLE_BAR_HEIGHT))
        .flex_shrink_0()
        .pl(title_bar_padding)
        .pr(px(15.))
        .bg(surface())
        .border_b_1()
        .border_color(border())
        .child(dynamic(move || {
            let frame = nav.at(small.get());
            let order = order.get();
            untracked(|| top_items(s, &frame.top, &order))
        }))
        .child(
            icon_button("命令面板", SEARCH_ICON, muted(), move || {
                s.palette.set(true)
            })
            .tooltip(hint(format!("全部页面和操作  {}", key_label("mod+k")))),
        )
        .child(icon_button(
            Page::Themes.title(),
            Page::Themes.path(),
            accent(),
            move || s.goto(Page::Themes),
        ))
        .child(pin(s));
    let body = view()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .child(dynamic(move || {
            let page = s.page.get();
            if page == Page::Themes {
                return untracked(|| page_area(s, page));
            }
            // Keep focus and entrance state when only the toolbar changes.
            let wide = frames.wide.pages.get(&page).unwrap_or(&frames.wide.body);
            let compact = frames
                .compact
                .pages
                .get(&page)
                .unwrap_or(&frames.compact.body);
            let item = if wide != compact && small.get() {
                compact
            } else {
                wide
            };
            untracked(|| dashboard::widget(s, item)).flex_1()
        }));
    Some(view().size_full().child(top).child(body).child(notices(s)))
}

fn ordered<'a>(items: &'a [Widget], order: &[Destination]) -> Vec<&'a Widget> {
    let mut result = items.iter().collect::<Vec<_>>();
    if order.is_empty() {
        return result;
    }
    let mut links = items
        .iter()
        .filter_map(|item| match item {
            Widget::Link { page, .. } => Some((
                order.iter().position(|x| x == page).unwrap_or(usize::MAX),
                item,
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    links.sort_by_key(|(rank, _)| *rank);
    for (slot, (_, link)) in result
        .iter_mut()
        .filter(|item| matches!(item, Widget::Link { .. }))
        .zip(links)
    {
        *slot = link;
    }
    result
}

fn top_items(s: State, items: &[Widget], order: &[Destination]) -> View {
    let highlight = Indicator::new();
    let mut pages = Vec::new();
    let mut targets = Vec::new();
    let links = ordered(items, order)
        .into_iter()
        .map(|item| {
            if let Widget::Link {
                page,
                style: Nav::Pill,
            } = item
                && let Some(page) = s.themes.resolve(page)
            {
                let target = element_ref();
                let i = pages.len();
                pages.push(page);
                targets.push(target);
                link(s, page, Nav::Pill, Some((highlight, i))).element_ref(&target)
            } else {
                dashboard::widget(s, item)
            }
        })
        .collect::<Vec<_>>();
    let mut bar = row().gap(px(7.)).flex_1().min_w(px(0.)).overflow_hidden();
    if !targets.is_empty() {
        let selected = computed(move || {
            let current = s.page.get();
            pages.iter().position(|p| *p == current)
        });
        bar = bar.child(
            highlight
                .background(selected, targets)
                .h(px(35.))
                .rounded(px(14.))
                .bg(primary()),
        );
    }
    bar.children(links)
}

pub(super) fn navigation(s: State, page: Page, style: Nav) -> View {
    if style == Nav::Button {
        return button(s.themes.title(page), move || s.goto(page));
    }
    link(s, page, style, None).bg(move || {
        if s.page.get() == page {
            primary()
        } else if matches!(style, Nav::Tile | Nav::Icon) {
            rail()
        } else {
            surface()
        }
    })
}

fn link_path(s: State, page: Page, pill: bool) -> &'static str {
    match (pill, page) {
        (true, Page::Overview) => "M2 10l10-8 10 8M4 9v12h16V9M10 21v-8h4v8",
        (true, Page::Profiles) => "M6 3h12a1 1 0 0 1 1 1v17l-7-5-7 5V4a1 1 0 0 1 1-1z",
        (true, Page::Proxies) => Page::Providers.path(),
        _ => s.themes.icon(page),
    }
}

fn pill_title(page: Page, title: String) -> String {
    match page {
        Page::Overview => "概览".into(),
        Page::Profiles => "订阅".into(),
        Page::Settings => "设置".into(),
        _ => title,
    }
}

pub(super) fn top_link(s: State, key: &Destination) -> Option<(&'static str, String)> {
    let page = s.themes.resolve(key)?;
    let pill = s.themes.current(|theme| {
        let shell = theme.shell.as_ref()?;
        let small = compact();
        shell
            .at(small)
            .top
            .iter()
            .chain(&shell.at(!small).top)
            .find_map(|item| match item {
                Widget::Link { page, style } if page == key => Some(*style == Nav::Pill),
                _ => None,
            })
    })?;
    let title = s.themes.title(page);
    Some((
        link_path(s, page, pill),
        if pill { pill_title(page, title) } else { title },
    ))
}

fn link(s: State, page: Page, style: Nav, highlight: Option<(Indicator, usize)>) -> View {
    let current = move || s.page.get() == page;
    let label_text = s.themes.title(page);
    let pill = style == Nav::Pill;
    let rail_item = matches!(style, Nav::Tile | Nav::Icon);
    let color = move || match (current(), rail_item) {
        (true, _) => on_primary(),
        (false, true) => rail_muted(),
        (false, false) if pill => ink(),
        (false, false) => muted(),
    };
    let path = link_path(s, page, pill);
    let link = control(label_text.clone(), move || s.goto(page))
        .tooltip(hint(label_text.clone()))
        .accessibility_state(move || selected_state(current()))
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .hover(|h| h.border_color(selected_edge()));
    let link = if let Some((bar, i)) = highlight {
        link.child(bar.glyph(i as f32 - 0.22, path))
    } else {
        let size = if rail_item {
            19.
        } else if pill {
            18.
        } else {
            15.
        };
        link.child(icon(path, size, color))
    };
    match style {
        Nav::Pill => {
            let mut title = label(pill_title(page, label_text))
                .max_w(px(if compact() { 80. } else { 132. }))
                .truncate()
                .text_color(color)
                .text_size(px(if compact() { 13. } else { 15. }))
                .font_weight(FontWeight::SEMIBOLD);
            if let Some((bar, i)) = highlight {
                title = title.bind_color(&bar.color(i as f32 + 0.13, ink(), on_primary()));
            }
            link.flex_row()
                .px(px(if compact() { 6. } else { 13. }))
                .h(px(35.))
                .gap(px(7.))
                .rounded(px(14.))
                .child(title)
        }
        Nav::Icon => link.size(px(38.)),
        Nav::Tile => link.w(px(66.)).h(px(54.)).gap(px(4.)).child(
            label(label_text)
                .max_w(px(62.))
                .truncate()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color),
        ),
        _ => link.flex_row().px(px(10.)).h(px(35.)).gap(px(6.)).child(
            label(label_text)
                .max_w(px(132.))
                .truncate()
                .text_color(color)
                .font_weight(FontWeight::SEMIBOLD),
        ),
    }
}

fn power(s: State) -> View {
    dynamic_view(move || {
        let running = s.running();
        let configured = s.config().is_some_and(|c| c.has_profile());
        let control = if running {
            button("停止内核", move || s.start_stop())
        } else if configured {
            primary_button("启动内核", move || s.start_stop())
        } else if s.page.get() == Page::Overview {
            return view();
        } else {
            primary_button("添加订阅", move || s.add(Kind::Profile))
        };
        control.disabled(move || s.feedback.core_pending())
    })
}

pub(super) fn slot(s: State, name: Slot) -> View {
    match name {
        Slot::Engine => displays::engine(s, false),
        Slot::Node => displays::engine(s, true),
        Slot::Exit => services::exit(s),
        Slot::Services => services::card(s),
        Slot::Network => displays::network(s),
        Slot::Segments => mode_strip(s, true),
        Slot::CurrentRoute => routes::current_route(s),
        Slot::Routes => routes::choices(s),
        Slot::Quota => displays::quota(s),
        Slot::Brand => row()
            .gap(px(8.))
            .child(image(logo(false)).size(px(27.)).rounded(px(7.)))
            .child(
                heading("Clash Party")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(16.)),
            ),
        Slot::Modes => modes(s).max_w(relative(1.)),
        Slot::Power => power(s),
        Slot::Subscription => sidebar::profile(s),
        Slot::Switches => view()
            .gap(px(6.))
            .child(
                row().child(label("系统代理")).child(spacer()).child(
                    toggle(
                        "切换系统代理",
                        move || s.switch_on(Page::Proxy),
                        move || s.toggle_proxy(),
                    )
                    .disabled(move || s.feedback.switch_pending(Page::Proxy)),
                ),
            )
            .child(
                row().child(label("虚拟网卡")).child(spacer()).child(
                    toggle(
                        "切换虚拟网卡",
                        move || s.switch_on(Page::Tun),
                        move || settings::toggle_tun(s),
                    )
                    .disabled(move || s.feedback.switch_pending(Page::Tun)),
                ),
            ),
        Slot::Status => sidebar::status_bar(s),
        Slot::Title => {
            view().child(heading(move || s.themes.title(s.page.get())).text_size(px(19.)))
        }
        Slot::Commands => commands::trigger(s),
        Slot::Pin => pin(s),
        Slot::Sidebar => sidebar::rail_view(s),
        Slot::Profile => overview::profile(s),
        Slot::Traffic => overview::traffic(s),
        Slot::Controls => overview::controls(s),
        Slot::Check => button("检查配置", move || s.send(Action::Check))
            .disabled(move || s.busy.get() || !s.config().is_some_and(|c| c.has_profile())),
        Slot::Restart => button("重启", move || s.send(Action::Restart))
            .disabled(move || !s.running() || s.busy.get()),
        Slot::Reload => button("重载配置", move || s.send(Action::Reload))
            .disabled(move || !s.running() || s.busy.get()),
    }
}
