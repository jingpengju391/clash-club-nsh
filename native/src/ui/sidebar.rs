use super::*;
use chrono::{DateTime, Local};

const GAP: f32 = 7.;
fn height() -> Points {
    // Nine card rows share what remains after the title, mode control,
    // gutters and the extra space used by quota, traffic and core details.
    let fixed = 41. + 38. + 11. * GAP + 13. + 14. + 5.;
    px(((window().height.0 - fixed) / 9.).clamp(57., 80.))
}

fn current(s: State, page: Page) -> bool {
    s.page.get() == page
}

fn foreground(s: State, page: Page) -> AdaptiveColor {
    if current(s, page) {
        on_primary()
    } else {
        ink()
    }
}

fn base(s: State, page: Page, title: &'static str) -> View {
    control(title, move || s.goto(page))
        .accessibility_state(move || selected_state(current(s, page)))
        .rounded(px(12.))
        .px(px(8.))
        .py(px(6.))
        .bg(move || {
            if current(s, page) {
                primary()
            } else {
                surface()
            }
        })
        .hover(|h| h.opacity(0.87))
        .justify_between()
}

fn caption(s: State, page: Page, title: &'static str) -> Text {
    label(title)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || foreground(s, page))
}

fn toggle(s: State, page: Page, title: &'static str) -> View {
    use Page::*;
    let key = match page {
        Dns => "controlDns",
        Sniffer => "controlSniff",
        Traffic => "enableTrafficLogger",
        _ => "",
    };
    let active = move || match page {
        Proxy => s.system_proxy(),
        Tun => s.tun(),
        _ => s.config().is_some_and(|c| c.app[key] == true),
    };
    let toggle = move || match page {
        Proxy => s.send(Action::SystemProxy(!s.system_proxy())),
        Tun => settings::toggle_tun(s),
        _ => s.change(Change::Settings(json!({key:!active()}))),
    };
    control(format!("{title}开关"), toggle)
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || switch_state(active()))
        .tooltip(hint(title))
        .absolute()
        .top(px(2.))
        .right(px(3.))
        .w(px(47.))
        .h(px(33.))
        .justify_center()
        .items_center()
        .child(
            row()
                .w(px(36.))
                .h(px(21.))
                .p(px(3.))
                .rounded(px(11.))
                .border_1()
                .border_color(move || {
                    if current(s, page) {
                        on_primary()
                    } else {
                        rgba(0x00000000).into()
                    }
                })
                .bg(move || if active() { primary() } else { switch_off() })
                .child(when(active, spacer))
                .child(view().size(px(13.)).rounded(px(7.)).bg(on_primary())),
        )
}

fn tile(s: State, page: Page) -> View {
    use Page::*;
    let title = match page {
        Dns => "DNS 覆写",
        Sniffer => "嗅探覆写",
        _ => page.title(),
    };
    let name = if page == Rules {
        "路由规则"
    } else {
        page.title()
    };
    let mut top = row().child(icon(page.path(), 19., move || foreground(s, page)));
    if matches!(page, Proxies | Rules) {
        top = top.child(spacer()).child(dynamic(move || {
            let counts = s.counts.get();
            let value = if page == Proxies { counts.0 } else { counts.1 };
            let Some(n) = value else { return view() };
            let color = move || {
                if current(s, page) {
                    on_primary()
                } else {
                    accent()
                }
            };
            view()
                .px(px(6.))
                .h(px(19.))
                .rounded(px(10.))
                .border_1()
                .border_color(color)
                .justify_center()
                .child(
                    secondary(n.to_string())
                        .text_size(px(11.))
                        .text_color(color),
                )
        }));
    }
    let mut tile = view().flex_1().min_w(px(0.)).relative().h(height).child(
        base(s, page, name)
            .size_full()
            .child(top)
            .child(caption(s, page, title)),
    );
    if matches!(page, Proxy | Tun | Dns | Sniffer | Traffic) {
        tile = tile.child(toggle(s, page, title));
    }
    tile
}

fn quota(item: &Value) -> View {
    let extra = &item["extra"];
    let total = extra["total"].as_u64().unwrap_or_default();
    let used = extra["upload"]
        .as_u64()
        .unwrap_or_default()
        .saturating_add(extra["download"].as_u64().unwrap_or_default());
    let date = extra["expire"]
        .as_i64()
        .filter(|n| *n > 0)
        .and_then(|t| DateTime::from_timestamp(t, 0))
        .map(|t| t.with_timezone(&Local).format("%Y/%m/%d").to_string())
        .unwrap_or_default();
    let usage = if total > 0 {
        format!("{} / {}", bytes(used), bytes(total))
    } else if item["type"] == "aggregate" {
        format!("聚合 · {} 个来源", array(item, "sources").len())
    } else if item["type"] == "remote" {
        "远程订阅".to_owned()
    } else {
        "本地配置".to_owned()
    };
    let mut line = view().gap(px(5.)).child(
        row()
            .child(secondary(usage).text_size(px(11.)).flex_1().truncate())
            .child(secondary(date).text_size(px(11.))),
    );
    if total > 0 {
        line = line.child(
            view()
                .w_full()
                .h(px(8.))
                .bg(track())
                .rounded(px(5.))
                .overflow_hidden()
                .child(
                    view()
                        .h_full()
                        .w(relative(used.min(total) as f32 / total as f32))
                        .bg(if used >= total { danger() } else { ink() })
                        .rounded(px(5.)),
                ),
        );
    }
    line
}

fn profile(s: State) -> View {
    view()
        .relative()
        .h(move || px(height().0 + 13.))
        .child(dynamic(move || {
            let config = s.config();
            let active = config
                .as_ref()
                .and_then(|c| c.item(Kind::Profile, c.current()).ok());
            let title = active
                .map(|p| string(p, "name"))
                .unwrap_or("订阅管理")
                .to_owned();
            let can_update =
                active.is_some_and(|p| p["type"] == "remote" && !p["pluginId"].is_string());
            let card = control("订阅管理", move || s.goto(Page::Profiles))
                .accessibility_state(move || selected_state(current(s, Page::Profiles)))
                .size_full()
                .rounded(px(12.))
                .px(px(9.))
                .py(px(8.))
                .justify_between()
                .bg(surface())
                .border_color(move || {
                    if current(s, Page::Profiles) {
                        selected_edge()
                    } else {
                        surface()
                    }
                })
                .hover(|h| h.opacity(0.88))
                .child(
                    row().pr(px(if can_update { 54. } else { 26. })).child(
                        label(title.clone())
                            .font_weight(FontWeight::BOLD)
                            .flex_1()
                            .truncate()
                            .tooltip(hint(title)),
                    ),
                )
                .child(match active {
                    Some(item) => quota(item),
                    None => view().child(secondary("添加订阅或导入备份")),
                });
            let mut panel = view().relative().size_full().child(card);
            if let Some(item) = active {
                let mut actions = row()
                    .gap(px(0.))
                    .absolute()
                    .right(px(5.))
                    .top(px(4.))
                    .child(icon_button(
                        "查看运行配置",
                        Page::Profiles.path(),
                        ink(),
                        move || s.send(Action::Read(Document::Runtime)),
                    ));
                if can_update {
                    let id = string(item, "id").to_owned();
                    actions = actions.child(icon_button(
                        "更新当前订阅",
                        REFRESH_ICON,
                        ink(),
                        move || s.send(Action::RefreshItem(Kind::Profile, id.clone())),
                    ));
                }
                panel = panel.child(actions);
            }
            panel
        }))
}

fn connections(s: State) -> View {
    let page = Page::Connections;
    let dims = signal((0f32, 0f32));
    let graph = nsh_core::element::canvas(move || {
        let (w, h) = dims.get();
        let mut p = Painter::new();
        s.history.with(|values| {
            let samples = values.iter().rev().take(24).rev();
            let peak = samples
                .clone()
                .map(|v| v.up.saturating_add(v.down))
                .max()
                .unwrap_or(0);
            if peak == 0 || w < 1. || h < 1. {
                return p;
            }
            let gradient = nsh_core::canvas::CanvasGradient::linear(
                point(px(0.), px(0.)),
                point(px(0.), px(h)),
            )
            .add_color_stop(
                Percentage(0.),
                if current(s, page) {
                    rgba(0x00184670)
                } else if dark() {
                    rgba(0xbfc0d06b)
                } else {
                    rgba(0x61769a66)
                },
            )
            .add_color_stop(Percentage(1.), rgba(0x9494a000));
            p = p.fill_style(gradient).begin_path().move_to(0., h);
            let mut last = (w * (24 - values.len().min(24)) as f32 / 23., h);
            for (i, v) in samples.enumerate() {
                let x = w * ((24 - values.len().min(24)) + i) as f32 / 23.;
                let y = h - h * 0.92 * (v.up.saturating_add(v.down) as f32 / peak as f32);
                p = p.quadratic_curve_to(
                    point(px(last.0), px(last.1)),
                    point(px((x + last.0) * 0.5), px((y + last.1) * 0.5)),
                );
                last = (x, y);
            }
            p.line_to(last.0, last.1).line_to(w, h).close_path().fill()
        })
    })
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .on_layout(move |b: &Bounds<Points>| dims.set((b.size.width.0, b.size.height.0)));
    let tone = move || foreground(s, page);
    base(s, page, "连接")
        .h(move || px(height().0 + 14.))
        .relative()
        .overflow_hidden()
        .child(graph)
        .child(
            row()
                .items_start()
                .child(icon(page.path(), 19., tone))
                .child(spacer())
                .child(
                    view()
                        .items_end()
                        .gap(px(1.))
                        .child(
                            label(move || format!("{}  ↑", rate(s.speed.get().up)))
                                .text_color(tone),
                        )
                        .child(
                            label(move || format!("{}  ↓", rate(s.speed.get().down)))
                                .text_color(tone),
                        ),
                ),
        )
        .child(caption(s, page, "连接"))
}

fn core(s: State) -> View {
    let page = Page::Core;
    view()
        .relative()
        .h(move || px(height().0 + 5.))
        .child(
            base(s, page, "内核设置")
                .size_full()
                .child(
                    label(move || {
                        s.status.with(|state| {
                            state
                                .as_ref()
                                .and_then(|st| st.version.clone())
                                .or_else(|| state.as_ref().map(|st| st.config.core().to_owned()))
                                .unwrap_or_default()
                        })
                    })
                    .font_weight(FontWeight::BOLD)
                    .pr(px(26.))
                    .truncate()
                    .text_color(move || foreground(s, page)),
                )
                .child(
                    row()
                        .child(caption(s, page, "内核设置"))
                        .child(spacer())
                        .child(
                            label(move || {
                                s.summary.with(|v| {
                                    if v.memory > 0 {
                                        bytes(v.memory)
                                    } else {
                                        String::new()
                                    }
                                })
                            })
                            .text_color(move || foreground(s, page)),
                        ),
                ),
        )
        .child(when(
            move || s.running(),
            move || {
                icon_button(
                    "重启内核",
                    REFRESH_ICON,
                    move || foreground(s, page),
                    move || s.send(Action::Restart),
                )
                .absolute()
                .right(px(5.))
                .top(px(3.))
            },
        ))
}

fn pair(s: State, a: Page, b: Page) -> View {
    row()
        .gap(px(GAP))
        .items_stretch()
        .child(tile(s, a))
        .child(tile(s, b))
}

pub(super) fn rail_view(s: State) -> View {
    use Page::*;
    let nav = view()
        .gap(px(GAP))
        .px(px(GAP))
        .py(px(GAP))
        .child(modes(s))
        .child(pair(s, Proxy, Tun))
        .child(profile(s))
        .child(pair(s, Proxies, Rules))
        .child(pair(s, Providers, Overrides))
        .child(connections(s))
        .child(core(s))
        .child(pair(s, Dns, Sniffer))
        .child(
            row()
                .gap(px(GAP))
                .items_stretch()
                .child(tile(s, Logs))
                .child(
                    control("订阅聚合", move || {
                        s.goto(Profiles);
                        s.panel.set(Some(Panel::Aggregate(None)))
                    })
                    .flex_1()
                    .h(height)
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(12.))
                    .justify_between()
                    .bg(surface())
                    .hover(|h| h.bg(hover()))
                    .child(icon(
                        "M4 5h7v5H4zM13 14h7v5h-7zM7 10v6h6M16 14V7h-5",
                        19.,
                        ink(),
                    ))
                    .child(label("订阅聚合").font_weight(FontWeight::SEMIBOLD)),
                ),
        )
        .child(pair(s, Overview, Traffic));
    let mark = include_str!("../../assets/tray.svg")
        .replace("black", "currentColor")
        .replace("<circle ", r#"<circle fill="currentColor" "#);
    let title = row()
        .window_drag(true)
        .h(px(41.))
        .flex_shrink_0()
        .gap(px(3.))
        .pl(px(if cfg!(target_os = "macos") { 76. } else { 11. }))
        .pr(px(6.))
        .child(
            svg(nsh_core::element::ImageSrc::svg_markup(&mark))
                .size(px(18.))
                .text_color(ink()),
        )
        .child(
            heading("Clash Party")
                .font_weight(FontWeight::BOLD)
                .flex_1()
                .truncate(),
        )
        .child(icon_button(
            "应用设置",
            Settings.path(),
            move || {
                if current(s, Settings) {
                    accent()
                } else {
                    ink()
                }
            },
            move || s.goto(Settings),
        ));
    view()
        .w(|| px((window().width.0 * 0.205).clamp(236., 290.)))
        .h_full()
        .flex_shrink_0()
        .border_r_1()
        .border_color(border())
        .bg(rail())
        .child(title)
        .child(scroll().flex_1().child(nav))
}
