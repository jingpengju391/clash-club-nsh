use super::*;
use crate::themes::{Nav, NavOptions, NavRing, ServiceLayout, Slot, Widget};

const PILL_RADIUS: u8 = 14;

pub(super) fn compact() -> bool {
    window().width.0 < 1050.
}

pub(in crate::ui) fn workspace(s: State) -> Option<View> {
    let shell = s.themes.current(|p| p.shell.clone())?;
    let small = computed(compact);
    let frames = Arc::new(shell);
    let nav = frames.clone();
    let side_frames = frames.clone();
    let order = computed(move || s.themes.preferences.with(|p| p.order.clone()));
    // The app keeps its own drag region, command palette, and escape
    // route back to the store even if a plugin mis-sizes its body.
    let has_split = frames.wide.sidebar.is_some() || frames.compact.sidebar.is_some();
    let hide_top = frames.wide.top_bar == Some(false);
    let top_backdrop = frames.wide.top_backdrop;
    let top_glass = frames.wide.top_glass;
    let top_border = frames.wide.top_border.unwrap_or(true);
    let top_bg_alpha = frames.wide.top_bg_alpha.or_else(|| {
        if s.themes.window_backdrop().is_some() && top_backdrop.is_none() && top_glass.is_none() {
            Some(0.)
        } else if top_backdrop.is_some() || top_glass.is_some() {
            Some(0.45)
        } else {
            None
        }
    });
    let mut top = row()
        .window_drag(true)
        .h(px(TITLE_BAR_HEIGHT))
        .flex_shrink_0()
        .pr(px(15.))
        .bg(move || {
            let color = surface();
            if let Some(alpha) = top_bg_alpha {
                color.map(|c| c.alpha(alpha))
            } else {
                color
            }
        });
    top = if has_split {
        top.pl(px(15.))
    } else {
        top.pl(title_bar_padding)
    };
    if top_border {
        top = top.border_b_1().border_color(border());
    }
    if let Some(material) = top_backdrop {
        let mut backdrop = nsh_core::MacOsBackdrop::default();
        backdrop.material = material.to_macos();
        backdrop.blending = nsh_core::MacOsBackdropBlending::BehindWindow;
        backdrop.state = nsh_core::MacOsBackdropState::FollowsWindowActiveState;
        top = top
            .macos_backdrop(Some(backdrop))
            .windows_backdrop(Some(nsh_core::WindowsBackdrop::default()));
    }
    if let Some(glass) = top_glass {
        top = top.glass_effect(glass.to_nsh()).backdrop_blur(px(14.));
    }
    let top = top
        .child(dynamic(move || {
            let frame = nav.at(small.get());
            let order = order.get();
            untracked(|| top_items(s, &frame.top, &order))
        }))
        .child(icon_button(
            "命令面板",
            SEARCH_ICON,
            muted(),
            move || s.palette.set(true),
        ))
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
    if has_split {
        let sidebar = dynamic(move || {
            let frame = side_frames.at(small.get());
            let Some(sidebar) = &frame.sidebar else {
                return view();
            };
            let content = untracked(|| dashboard::widget(s, sidebar))
                .h_full()
                .pt(px(TITLE_BAR_HEIGHT));
            view()
                .h_full()
                .relative()
                .border_r_1()
                .border_color(border())
                .child(content)
                .child(
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(TITLE_BAR_HEIGHT))
                        .window_drag(true),
                )
        });
        let main = if hide_top {
            view()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .relative()
                .child(body)
                .child(
                    view()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .h(px(28.))
                        .window_drag(true),
                )
        } else {
            view()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(top)
                .child(body)
        };
        return Some(
            view()
                .size_full()
                .child(
                    row()
                        .gap(px(0.))
                        .w_full()
                        .flex_1()
                        .min_h(px(0.))
                        .items_stretch()
                        .child(sidebar)
                        .child(main),
                )
                .child(notices(s)),
        );
    }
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
    let mut radii = Vec::new();
    let mut targets = Vec::new();
    let links = ordered(items, order)
        .into_iter()
        .map(|item| {
            if let Widget::Link {
                page,
                style: Nav::Pill,
                options,
            } = item
                && let Some(page) = s.themes.resolve(page)
            {
                let target = element_ref();
                let i = pages.len();
                let options = options.unwrap_or_default();
                pages.push(page);
                radii.push(options.radius.unwrap_or(PILL_RADIUS));
                targets.push(target);
                link(s, page, Nav::Pill, options, Some((highlight, i))).element_ref(&target)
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
                .rounded(move || px(selected.get().map_or(PILL_RADIUS, |i| radii[i]) as f32))
                .bg(primary()),
        );
    }
    bar.children(links)
}

pub(super) fn navigation(s: State, page: Page, style: Nav, options: NavOptions) -> View {
    if style == Nav::Button {
        let button = button(s.themes.title(page), move || s.goto(page));
        return nav_style(button, style, options, move || s.page.get() == page);
    }
    let link_view = link(s, page, style, options, None).bg(move || {
        let selected = s.page.get() == page;
        if style == Nav::Sidebar {
            if selected {
                rail_selected().map(|c| c.alpha(0.55))
            } else {
                AdaptiveColor::TRANSPARENT
            }
        } else if selected {
            primary()
        } else if matches!(style, Nav::Tile | Nav::Icon) {
            rail()
        } else {
            surface()
        }
    });
    if style == Nav::Sidebar {
        link_view.style_when(
            move || s.page.get() == page,
            |v| v.glass_effect(nsh_core::GlassEffect::Regular.interactive()),
        )
    } else {
        link_view
    }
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
                Widget::Link { page, style, .. } if page == key => Some(*style == Nav::Pill),
                _ => None,
            })
    })?;
    let title = s.themes.title(page);
    Some((
        link_path(s, page, pill),
        if pill { pill_title(page, title) } else { title },
    ))
}

fn nav_style(
    mut link: View,
    style: Nav,
    options: NavOptions,
    current: impl Fn() -> bool + Copy + 'static,
) -> View {
    let button = style == Nav::Button;
    let ring = options.ring.unwrap_or(if button {
        NavRing::Always
    } else {
        NavRing::Hover
    });
    let color = options.ring_color.map(dashboard::tone).unwrap_or_else(|| {
        if button && ring == NavRing::Always {
            outline()
        } else {
            selected_edge()
        }
    });
    let hovered = options.hover_ring_color.map_or(color, dashboard::tone);
    if let Some(width) = options.ring_width {
        // The border occupies layout space. Keep the original hit area and text position.
        link = link.border(px(width));
        if button {
            link = link.px(px(12. - width)).py(px(6. - width));
        }
    }
    if let Some(radius) = options
        .radius
        .or((style == Nav::Pill).then_some(PILL_RADIUS))
    {
        link = link.rounded(px(radius as f32));
    }
    if let Some(ms) = options.transition_ms {
        link = link.duration(ms as f32);
    }
    if let Some(bg) = options.hover_bg {
        // A selected link uses on_primary text over the selection indicator.
        link = link
            .hover(|h| h.style_when(move || button || !current(), |v| v.bg(dashboard::tone(bg))));
    }
    let link = link.border_color(AdaptiveColor::TRANSPARENT);
    match ring {
        NavRing::None => link,
        NavRing::Hover => link.hover(|h| h.border_color(hovered)),
        NavRing::Always => link.border_color(color).hover(|h| h.border_color(hovered)),
        NavRing::Selected => link
            .style_when(current, |v| v.border_color(color))
            .hover(|h| h.style_when(current, |v| v.border_color(hovered))),
    }
}

fn link(
    s: State,
    page: Page,
    style: Nav,
    options: NavOptions,
    highlight: Option<(Indicator, usize)>,
) -> View {
    let current = move || s.page.get() == page;
    let label_text = s.themes.title(page);
    let pill = style == Nav::Pill;
    let sidebar_item = style == Nav::Sidebar;
    let rail_item = matches!(style, Nav::Tile | Nav::Icon);
    let color = move || match (current(), rail_item, sidebar_item) {
        (true, _, true) => rail_ink(),
        (false, _, true) => rail_muted(),
        (true, _, false) => on_primary(),
        (false, true, false) => rail_muted(),
        (false, false, false) if pill => ink(),
        (false, false, false) => muted(),
    };
    let icon_color = move || match (current(), sidebar_item) {
        (true, true) => rail_accent(),
        (false, true) => rail_muted(),
        _ => color(),
    };
    let path = link_path(s, page, pill || sidebar_item);
    let link = control(label_text.clone(), move || s.goto(page))
        .accessibility_state(move || selected_state(current()))
        .items_center()
        .justify_center()
        .flex_shrink_0();
    let link = nav_style(link, style, options, current);
    let width = options.ring_width.unwrap_or(2.);
    let link = if let Some((bar, i)) = highlight {
        link.child(bar.glyph(i as f32 - 0.22, path))
    } else {
        let size = if rail_item {
            19.
        } else if pill {
            18.
        } else if sidebar_item {
            16.
        } else {
            15.
        };
        link.child(icon(path, size, icon_color))
    };
    match style {
        Nav::Sidebar => {
            let title = label(pill_title(page, label_text))
                .flex_1()
                .truncate()
                .text_color(color)
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM);
            link.flex_row()
                .justify_start()
                .w_full()
                .px(px(10.))
                .h(px(30.))
                .gap(px(9.))
                .rounded(px(options.radius.unwrap_or(7) as f32))
                .child(title)
        }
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
                .px(px(if compact() { 8. } else { 15. } - width))
                .h(px(35.))
                .gap(px(7.))
                .child(title)
        }
        Nav::Icon => link.size(px(38.)),
        Nav::Tile => link.w(px(66.)).h(px(54.)).gap(px(4.)).child(
            label(label_text)
                .max_w(px((66. - 2. * width).min(62.)))
                .truncate()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color),
        ),
        _ => link
            .flex_row()
            .px(px(12. - width))
            .h(px(35.))
            .gap(px(6.))
            .child(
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

pub(super) fn slot(s: State, name: Slot, options: Option<&ServiceLayout>) -> View {
    match name {
        Slot::Engine => displays::engine(s, false),
        Slot::Node => displays::engine(s, true),
        Slot::Exit => services::exit(s),
        Slot::Services => services::card(s, options.unwrap_or(&services::DEFAULT_LAYOUT)),
        Slot::Network => displays::network(s),
        Slot::Segments => mode_strip(s, true),
        Slot::CurrentRoute => routes::current_route(s),
        Slot::Routes => routes::choices(s),
        Slot::Quota => displays::quota(s),
        Slot::Brand => row()
            .gap(px(8.))
            .child(image(logo(false)).size(px(27.)).rounded(px(7.)))
            .child(
                heading(crate::APP_NAME)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(16.)),
            ),
        Slot::Modes => modes(s).max_w(relative(1.)),
        Slot::Power => power(s),
        Slot::Subscription => sidebar::profile_slot(s),
        Slot::Switches => view()
            .gap(px(6.))
            .child(
                row()
                    .child(label("系统代理"))
                    .child(spacer())
                    .child(network_toggle(s, Page::Proxy, "切换系统代理")),
            )
            .child(
                row()
                    .child(label("虚拟网卡"))
                    .child(spacer())
                    .child(network_toggle(s, Page::Tun, "切换虚拟网卡")),
            ),
        Slot::Status => sidebar::status_bar(s),
        Slot::Title => {
            view().child(heading(move || s.themes.title(s.page.get())).text_size(px(19.)))
        }
        Slot::Commands => commands::trigger(s),
        Slot::Themes => icon_button(
            Page::Themes.title(),
            Page::Themes.path(),
            accent(),
            move || s.goto(Page::Themes),
        ),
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
