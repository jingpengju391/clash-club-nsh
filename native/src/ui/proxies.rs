//! A single virtualized list for group headers and visible rows of cards.
//! Keep expansion keyed by group name so updates and sorting preserve it.
use super::*;
use crate::engine::api::Proxies;
use std::collections::HashMap;

const CHECK: &str = "M4 12l5 5L20 6";
const TUNE: &str = "M3 7h5M12 7h9M3 17h10M17 17h4M8 7a2 2 0 1 0 4 0 2 2 0 1 0-4 0M13 17a2 2 0 1 0 4 0 2 2 0 1 0-4 0";
const TARGET: &str = "M12 2v4M12 18v4M2 12h4M18 12h4M4 12a8 8 0 1 0 16 0 8 8 0 1 0-16 0M10 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0";
const DOWN: &str = "M6 9l6 6 6-6";
const LEFT: &str = "M15 6l-6 6 6 6";
const CLOSE: &str = "M6 6l12 12M6 18L18 6";

fn choice(
    title: &'static str,
    path: &'static str,
    checked: impl Fn() -> bool + Copy + 'static,
    select: impl Fn() + 'static,
) -> View {
    control(title, select)
        .accessibility_state(move || selected_state(checked()))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(7.))
        .min_h(px(32.))
        .hover(|h| h.bg(hover()))
        .child(icon(path, 15., ink()))
        .child(label(title).flex_1())
        .child(when(checked, || icon(CHECK, 16., accent())))
}

fn display_menu(s: State) -> View {
    let group = |title: &'static str| secondary(title).text_size(px(11.)).px(px(9.)).py(px(5.));
    let separator = || view().my(px(4.)).h(px(1.)).bg(border());
    let order = |id: &'static str, title, path| {
        choice(
            title,
            path,
            move || {
                s.config().is_some_and(|c| {
                    let selected = string(&c.app, "proxyDisplayOrder");
                    selected == id || (id == "default" && selected.is_empty())
                })
            },
            move || s.change(Change::Settings(json!({"proxyDisplayOrder":id}))),
        )
    };
    let hide = move || {
        s.config()
            .is_some_and(|c| c.app["hideUnavailableProxies"] == true)
    };
    let info = |mode: &'static str, title, path| {
        choice(
            title,
            path,
            move || {
                s.config()
                    .is_some_and(|c| (c.app["proxyDisplayMode"] == "simple") == (mode == "simple"))
            },
            move || s.change(Change::Settings(json!({"proxyDisplayMode":mode}))),
        )
    };
    card()
        .w(px(224.))
        .gap(px(1.))
        .p(px(6.))
        .child(group("显示内容"))
        .child(choice(
            "显示隐藏代理组",
            "M3 4h18l-7 8v6l-4 2v-8z",
            move || s.show_hidden.get(),
            move || {
                let show = !s.show_hidden.get_untracked();
                s.show_hidden.set(show);
                if s.running() {
                    let total = s.groups.with_untracked(|p| p.visible_groups(show).len());
                    s.counts.update(|counts| counts.0 = Some(total));
                }
            },
        ))
        .child(choice(
            "隐藏不可用节点",
            "M3 3l18 18M5 6C2 9 2 12 2 12s4 7 10 7l4-1M8 5l4-1c6 0 10 8 10 8l-3 4",
            hide,
            move || s.change(Change::Settings(json!({"hideUnavailableProxies":!hide()}))),
        ))
        .child(separator())
        .child(group("排序"))
        .child(order("default", "默认", "M4 6h16M4 12h12M4 18h8"))
        .child(order("delay", "延迟", TEST_ICON))
        .child(order(
            "name",
            "名称",
            "M2 19L8 5l6 14M4 14h8M16 10h5v9h-5v-5h5",
        ))
        .child(separator())
        .child(group("信息模式"))
        .child(info("simple", "简洁信息", "M3 9h18M3 15h18"))
        .child(info("full", "详细信息", "M3 6h18M3 12h18M3 18h18"))
}

pub(super) fn options(s: State) -> View {
    row()
        .gap(px(2.))
        .child(when(
            move || s.running(),
            move || {
                icon_button("刷新代理组", REFRESH_ICON, muted(), move || {
                    s.send(Action::Refresh)
                })
            },
        ))
        .child(
            nsh_base::popover()
                .align(Align::End)
                .offset(px(4.))
                .margin(px(8.))
                .trigger(
                    view()
                        .size(px(28.))
                        .focusable(true)
                        .label("节点显示设置")
                        .tooltip(hint("节点显示设置"))
                        .role(AccessibilityRole::Button)
                        .cursor_pointer()
                        .rounded(px(7.))
                        .focus_visible(|h| h.outline(px(2.)).outline_color(accent()))
                        .hover(|h| h.bg(hover()))
                        .items_center()
                        .justify_center()
                        .child(icon(TUNE, 17., ink())),
                )
                .child(display_menu(s)),
        )
}

fn column_count(w: f32, preference: &str) -> usize {
    let automatic = if w >= 1536. {
        5
    } else if w >= 1280. {
        4
    } else if w >= 1024. {
        3
    } else {
        2
    };
    preference
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=5).contains(n))
        .unwrap_or(automatic)
}

fn delay(proxies: &Proxies, results: &HashMap<String, u32>, name: &str) -> Option<u32> {
    results
        .get(name)
        .copied()
        .or_else(|| proxies.proxies.get(name)?.history.last().map(|v| v.delay))
}

fn members(
    proxies: &Proxies,
    group: &str,
    filter: &str,
    order: &str,
    hide: bool,
    results: &HashMap<String, u32>,
) -> Vec<String> {
    let Some(value) = proxies.proxies.get(group) else {
        return vec![];
    };
    let q = filter.trim().to_lowercase();
    let mut list: Vec<_> = value
        .all
        .iter()
        .filter(|name| q.is_empty() || name.to_lowercase().contains(&q))
        .filter(|name| {
            !hide
                || proxies
                    .proxies
                    .get(*name)
                    .is_some_and(|p| !p.all.is_empty())
                || delay(proxies, results, name) != Some(0)
        })
        .cloned()
        .collect();
    match order {
        "delay" => list.sort_by_cached_key(|name| {
            delay(proxies, results, name)
                .filter(|x| *x != 0)
                .unwrap_or(u32::MAX)
        }),
        "name" => list.sort_by_cached_key(|name| name.to_lowercase()),
        _ => {}
    }
    list
}

#[derive(Clone, PartialEq, Eq)]
enum Line {
    Header(String, bool),
    Cards(String, Vec<String>),
    NoMatches,
}

#[derive(Clone, Copy)]
struct Layout {
    state: State,
    columns: Memo<usize>,
    simple: Memo<bool>,
    search: Signal<String>,
    list: ElementRef,
    rows: Memo<Vec<Line>>,
}

impl Layout {
    fn new(s: State) -> Self {
        let search = signal(String::new());
        let columns = computed(move || {
            s.config().map_or(2, |c| {
                column_count(window().width.0, string(&c.app, "proxyCols"))
            })
        });
        let simple = computed(move || {
            s.config()
                .is_some_and(|c| c.app["proxyDisplayMode"] == "simple")
        });
        let rows = computed(move || {
            let Some(c) = s.config() else { return vec![] };
            let model = s.groups.get();
            let order = string(&c.app, "proxyDisplayOrder");
            let hide = c.app["hideUnavailableProxies"] == true;
            let mut rows = vec![];
            for group in model.visible_groups(s.show_hidden.get()) {
                let open = s
                    .expanded
                    .with(|set| set.as_ref().is_some_and(|names| names.contains(&group)));
                rows.push(Line::Header(group.clone(), open));
                if !open {
                    continue;
                }
                let query = if search.with(|q| q == &group) {
                    s.filter.get()
                } else {
                    String::new()
                };
                // Reorder once at the end of a batch. Individual timings bind
                // directly to visible cells and do not rebuild the entire list.
                let select = |d: &HashMap<_, _>| members(&model, &group, &query, order, hide, d);
                let nodes = if (hide || order == "delay") && !s.testing.get() {
                    s.delays.with(select)
                } else {
                    s.delays.with_untracked(select)
                };
                if nodes.is_empty() {
                    rows.push(Line::NoMatches);
                }
                for chunk in nodes.chunks(columns.get()) {
                    rows.push(Line::Cards(group.clone(), chunk.to_vec()));
                }
            }
            rows
        });
        Self {
            state: s,
            columns,
            simple,
            search,
            list: element_ref(),
            rows,
        }
    }
    fn toggle(self, name: &str) {
        self.state.expanded.update(|v| {
            let open = v.get_or_insert_default();
            if !open.remove(name) {
                open.insert(name.into());
            }
        });
        if self.search.with_untracked(|v| v == name) {
            self.close_search()
        }
    }
    fn close_search(self) {
        self.state.filter.set(String::new());
        self.search.set(String::new())
    }
    fn expand(self, name: &str) {
        self.state.expanded.update(|v| {
            v.get_or_insert_default().insert(name.to_owned());
        });
    }
    fn locate(self, group: &str) {
        let s = self.state;
        self.close_search();
        self.expand(group);
        let current = s.groups.with_untracked(|g| {
            g.proxies
                .get(group)
                .map(|p| p.now.clone())
                .unwrap_or_default()
        });
        let at = self.rows.with_untracked(|rows| {
            rows.iter().position(
                |r| matches!(r,Line::Cards(g,nodes) if g==group && nodes.contains(&current)),
            )
        });
        if let Some(index) = at {
            self.list
                .scroll_to_index(index as u32, Percentage(0.5), px(0.), true);
        } else {
            s.notify("当前节点不可见，请检查代理组和筛选条件")
        }
    }
    fn test(self, group: &str) {
        let s = self.state;
        self.expand(group);
        let targets = self.rows.with_untracked(|lines| {
            lines
                .iter()
                .filter_map(|row| match row {
                    Line::Cards(g, nodes) if g == group => Some(nodes.iter().cloned()),
                    _ => None,
                })
                .flatten()
                .collect::<Vec<_>>()
        });
        if !targets.is_empty() {
            s.send(Action::Delay(targets))
        }
    }
}

fn header(layout: Layout, name: String, open: bool) -> View {
    let s = layout.state;
    let query = layout.search;
    let info = name.clone();
    let title = name.clone();
    let n = name.clone();
    let count = name.clone();
    let locate = name.clone();
    let find = name.clone();
    let test = name.clone();
    let clear = name.clone();
    let pinned = name.clone();
    let text = move || {
        s.groups.with(|model| {
            model
                .proxies
                .get(&info)
                .map(|v| format!("{}  {}", v.kind, v.now))
                .unwrap_or_default()
        })
    };
    let target = control(
        format!("{} {name}", if open { "折叠" } else { "展开" }),
        move || layout.toggle(&n),
    )
    .accessibility_state(nsh_core::AccessibilityState {
        expanded: Some(open),
        ..Default::default()
    })
    .flex_1()
    .min_w(px(0.))
    .h_full()
    .justify_center()
    .gap(px(1.))
    .child(label(title).text_size(px(14.)).truncate())
    .child(secondary(text).text_size(px(10.5)).truncate());
    let active = name.clone();
    let show = move || query.with(|v| v == &active);
    let close = move || layout.close_search();
    row()
        .h(px(50.))
        .px(px(8.))
        .rounded(px(12.))
        .bg(surface())
        .gap(px(2.))
        .child(target)
        .child(
            when(show, move || {
                row()
                    .w(move || px((window().width.0 * 0.24).clamp(160., 308.)))
                    .gap(px(2.))
                    .on_key_down(move |e: &KeyEvent| {
                        if e.key.as_str() == "Escape" {
                            close()
                        }
                    })
                    .child(text_field("搜索代理节点", "输入节点名", s.filter, false, true).flex_1())
                    .child(icon_button("关闭节点搜索", CLOSE, muted(), close))
            })
            .otherwise(move || {
                let find = find.clone();
                let count = count.clone();
                row()
                    .gap(px(3.))
                    .child(
                        view()
                            .rounded(px(12.))
                            .min_w(px(23.))
                            .h(px(22.))
                            .px(px(6.))
                            .bg(track())
                            .justify_center()
                            .items_center()
                            .child(
                                label(move || {
                                    s.groups.with(|data| {
                                        data.proxies
                                            .get(&count)
                                            .map_or(0, |p| p.all.len())
                                            .to_string()
                                    })
                                })
                                .text_size(px(11.)),
                            ),
                    )
                    .child(icon_button(
                        format!("搜索 {find}"),
                        SEARCH_ICON,
                        muted(),
                        move || {
                            layout.expand(&find);
                            s.filter.set(String::new());
                            query.set(find.clone());
                        },
                    ))
            }),
        )
        .child(when(
            move || {
                s.groups.with(|data| {
                    data.proxies
                        .get(&pinned)
                        .is_some_and(|p| p.fixed.as_deref().is_some_and(|v| !v.is_empty()))
                })
            },
            move || {
                let clear = clear.clone();
                icon_button(
                    format!("取消固定 {clear}"),
                    "M9 3h6M9 4v5l-3 4h12l-3-4V4M12 13v8M2 2l20 20",
                    danger(),
                    move || s.send(Action::Unfix(clear.clone())),
                )
            },
        ))
        .child(icon_button(
            format!("定位当前节点 {name}"),
            TARGET,
            muted(),
            move || layout.locate(&locate),
        ))
        .child(
            icon_button(format!("组测速 {name}"), TEST_ICON, muted(), move || {
                layout.test(&test)
            })
            .disabled(move || s.testing.get()),
        )
        .child(icon_button(
            format!("展开或折叠 {name}"),
            if open { DOWN } else { LEFT },
            muted(),
            move || layout.toggle(&name),
        ))
}

fn node(s: State, group: &str, name: String, simple: bool) -> View {
    let key = group.to_owned();
    let selected = name.clone();
    let active = computed(move || {
        s.groups
            .with(|model| model.proxies.get(&key).is_some_and(|p| p.now == selected))
    });
    let details = name.clone();
    let ms = name.clone();
    let duration = computed(move || s.groups.with(|g| s.delays.with(|d| delay(g, d, &ms))));
    let channel = group.to_owned();
    let choose = name.clone();
    let display = name.clone();
    let mut target = control(format!("选择 {group} · {name}"), move || {
        s.send(Action::SelectProxy(channel.clone(), choose.clone()))
    })
    .accessibility_state(move || selected_state(active.get()))
    .size_full()
    .rounded(px(8.))
    .px(px(6.))
    .py(px(4.))
    .justify_center()
    .gap(px(3.))
    .bg(move || if active.get() { tint() } else { inset() })
    .border_color(move || {
        if active.get() {
            selected_edge()
        } else {
            inset()
        }
    })
    .hover(|h| h.opacity(0.86))
    .tooltip(hint(name.clone()))
    .child(
        row()
            .gap(px(3.))
            .pr(px(if simple { 47. } else { 0. }))
            .child(label(display).flex_1().truncate())
            .child(when(move || active.get(), || icon(CHECK, 13., accent()))),
    );
    if !simple {
        target = target.child(
            row().gap(px(4.)).pr(px(39.)).child(
                secondary(move || {
                    s.groups.with(|data| {
                        data.proxies
                            .get(&details)
                            .map(|proxy| {
                                if proxy.udp {
                                    format!("{}   udp", proxy.kind)
                                } else {
                                    proxy.kind.clone()
                                }
                            })
                            .unwrap_or_default()
                    })
                })
                .text_size(px(10.5))
                .truncate(),
            ),
        )
    }
    view()
        .flex_1()
        .relative()
        .min_w(px(0.))
        .h(px(if simple { 36. } else { 49. }))
        .child(target)
        .child(
            control(format!("测速 {group} · {name}"), move || {
                s.send(Action::Delay(vec![name.clone()]));
            })
            .tooltip(hint("测速 · 毫秒"))
            .disabled(move || s.testing.get())
            .absolute()
            .bottom(px(if simple { 4. } else { 1. }))
            .right(px(2.))
            .min_w(px(43.))
            .h(px(if simple { 28. } else { 24. }))
            .px(px(3.))
            .items_end()
            .justify_center()
            .hover(|h| h.bg(hover()))
            .child(
                secondary(move || match duration.get() {
                    Some(0) => "超时".into(),
                    Some(n) => n.to_string(),
                    None => "测试".into(),
                })
                .text_color(move || match duration.get() {
                    Some(0) => danger(),
                    Some(_) => good(),
                    None => accent(),
                }),
            ),
        )
}

fn row_view(layout: Layout, line: Line) -> View {
    let s = layout.state;
    match line {
        Line::Header(name, open) => header(layout, name, open),
        Line::Cards(group, nodes) => {
            let simple = layout.simple.get();
            let gap = layout.columns.get().saturating_sub(nodes.len());
            row()
                .gap(px(7.))
                .items_stretch()
                .children(nodes.into_iter().map(|name| node(s, &group, name, simple)))
                .children((0..gap).map(|_| spacer()))
        }
        Line::NoMatches => row()
            .h(px(39.))
            .px(px(10.))
            .child(secondary("没有匹配的节点，请调整筛选条件。")),
    }
}

pub(super) fn page(s: State) -> View {
    activity::only_running(s, move || {
        let layout = Layout::new(s);
        let rows = layout.rows;
        view().flex_1().min_h(px(0.)).child(
            list(
                move || rows.with(Vec::len),
                move |at| {
                    let line = computed(move || rows.with(|rows| rows.get(at.index()).cloned()));
                    view().pb(px(7.)).child(dynamic(move || {
                        line.get().map_or_else(view, |row| row_view(layout, row))
                    }))
                },
            )
            .element_ref(&layout.list)
            .estimated_item_size(px(57.))
            .flex_1()
            .empty(empty(
                "暂无代理组",
                "请检查订阅配置，或在显示设置中查看隐藏的代理组。",
            )),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_filter_keeps_untested_nodes_and_nested_groups() {
        let proxies: Proxies = serde_json::from_value(json!({"proxies":{
            "Group":{"all":["Tokyo","Backup","alpha","Taipei","Paris"]},
            "Tokyo":{"history":[{"delay":74}]},
            "Backup":{"all":["Paris"],"history":[{"delay":0}]},
            "alpha":{},
            "Taipei":{"history":[{"delay":48},{"delay":0}]},
            "Paris":{"history":[{"delay":50}]}
        }}))
        .unwrap();
        let mut results = HashMap::new();
        assert_eq!(
            members(&proxies, "Group", "", "delay", true, &results),
            ["Paris", "Tokyo", "Backup", "alpha"]
        );
        results.insert("Taipei".to_string(), 31);
        results.insert("Tokyo".to_string(), 0);
        assert_eq!(
            members(&proxies, "Group", "", "delay", true, &results),
            ["Taipei", "Paris", "Backup", "alpha"]
        );
        assert_eq!(
            members(&proxies, "Group", " T ", "default", false, &results),
            ["Tokyo", "Taipei"]
        );
        assert_eq!(
            members(&proxies, "Group", "", "name", true, &results),
            ["alpha", "Backup", "Paris", "Taipei"]
        );
    }
}
