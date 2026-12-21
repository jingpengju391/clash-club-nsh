pub(super) mod owners;
use super::*;
use crate::engine::{
    api::Connections,
    events::Provider,
    providers::Request,
    tools::Tool,
    usage::{Dimension, Range},
};

pub(super) fn search(s: State, placeholder: &'static str, autofocus: bool) -> View {
    search_field(s, placeholder, placeholder, autofocus)
}

fn search_field(
    s: State,
    description: &'static str,
    placeholder: impl IntoReactive<String>,
    autofocus: bool,
) -> View {
    let escape = move || {
        if s.filter.with_untracked(String::is_empty) {
            s.find_nodes.set(false);
        } else {
            s.filter.set(String::new());
            s.search.focus();
        }
    };
    let value = s.filter;
    row()
        .flex_1()
        .min_w(px(0.))
        .min_h(px(38.))
        .gap(px(6.))
        .px(px(8.))
        .rounded(px(9.))
        .bg(inset())
        .border_2()
        .border_color(inset())
        .transition_colors()
        .duration(transitions::RESPONSE)
        .ease_out()
        .focus_within(|h| h.border_color(accent()))
        .child(icon(SEARCH_ICON, 16., muted()))
        .child(
            nsh_base::input()
                .label("筛选")
                .accessibility_description(description)
                .element_ref(&s.search)
                .auto_focus(autofocus)
                .flex_1()
                .min_w(px(0.))
                .h(px(28.))
                .text_size(px(13.))
                .text_color(ink())
                .placeholder(placeholder)
                .placeholder_color(|| if dark() { muted().dark } else { muted().light })
                .value(move || value.get())
                .on_change(move |v: &str| value.set(v.to_owned()))
                .on_key_press(move |key: &str| {
                    if key == "Escape" {
                        escape()
                    }
                }),
        )
        .child(
            when(
                move || value.with(String::is_empty),
                move || secondary(key_label("mod+f")).text_size(px(11.)),
            )
            .otherwise(move || {
                icon_button("清除", CLOSE_ICON, muted(), move || {
                    value.set(String::new());
                    s.search.focus();
                })
            }),
        )
}

fn table() -> View {
    card().flex_1().min_h(px(0.)).p(px(12.)).gap(px(8.))
}

fn table_header() -> View {
    row()
        .flex_shrink_0()
        .h(px(32.))
        .bg(style::canvas())
        .rounded(px(6.))
        .px(px(9.))
}

fn table_row(height: f32) -> View {
    row()
        .h(px(height))
        .px(px(9.))
        .border_b_1()
        .border_color(border())
}

fn toolbar(s: State, placeholder: &'static str) -> View {
    row().child(search(s, placeholder, false))
}

pub(super) fn matches_filter(q: &str, v: &str) -> bool {
    q.is_empty() || v.to_lowercase().contains(q)
}

pub(super) fn clear_filter(s: State, what: &'static str) -> View {
    view()
        .min_h(px(135.))
        .justify_center()
        .items_center()
        .gap_2()
        .child(heading(format!("没有匹配的{what}")))
        .child(
            secondary(move || format!("未找到「{}」", s.filter.get().trim()))
                .max_w(px(380.))
                .truncate(),
        )
        .child(button("清除筛选", move || {
            s.filter.set(String::new());
            s.search.focus();
        }))
}

pub(super) fn no_items(
    s: State,
    page: Page,
    what: &'static str,
    title: &'static str,
    detail: &'static str,
) -> View {
    view().flex_1().child(dynamic(move || {
        if s.feedback
            .has(|i| matches!(i,feedback::Intent::Load(p) if *p==page))
        {
            return empty(
                "正在加载…",
                if page == Page::Proxies && !s.running() {
                    "正在读取当前订阅。"
                } else {
                    "正在读取内核数据。"
                },
            );
        }
        if s.feedback.failed(page) {
            return empty(
                "无法读取列表",
                if page == Page::Proxies && !s.running() {
                    "请检查当前订阅及覆写后重试。"
                } else {
                    "请检查内核状态后重试。"
                },
            );
        }
        if s.filter.with(|v| !v.trim().is_empty()) {
            return clear_filter(s, what);
        }
        if s.paused.get() && matches!(page, Page::Logs | Page::Connections) {
            return empty("实时更新已暂停", "恢复后将继续接收新数据。")
                .child(button("继续更新", move || toggle_pause(s)));
        }
        empty(title, detail)
    }))
}

pub(super) fn no_profile(s: State) -> View {
    empty("尚未选择订阅", "先添加或选择一份订阅。").child(
        row()
            .child(primary_button("添加订阅", move || s.add(Kind::Profile)))
            .child(button("管理订阅", move || s.goto(Page::Profiles))),
    )
}

pub(super) fn only_running(s: State, content: impl Fn() -> View + 'static) -> View {
    view()
        .flex_1()
        .min_h(px(0.))
        .child(when(move || s.running(), content).otherwise(move || {
            dynamic(move || {
                if let Some(message) = s.feedback.core_message() {
                    return empty(message, "内核就绪后会自动显示此页。");
                }
                let ready = s.config().is_some_and(|c| c.has_profile());
                let page = s.page.get();
                let detail = match page {
                    Page::Connections => "启动内核后可查看哪些应用正在联网。",
                    Page::Logs => "启动内核后可在此查看实时日志。",
                    Page::Providers => "启动内核后可更新节点集和规则集。",
                    _ => "启动内核后可查看实际生效的分流规则。",
                };
                if ready {
                    empty("内核已停止", detail).child(
                        row()
                            .child(
                                primary_button("启动并查看", move || s.start_stop())
                                    .disabled(move || s.busy.get()),
                            )
                            .child(
                                button("检查配置", move || s.send(Action::Check))
                                    .disabled(move || s.busy.get()),
                            ),
                    )
                } else {
                    no_profile(s)
                }
            })
        }))
}

fn indices(
    data: &Connections,
    query: &str,
    sort: u8,
    owner: impl Fn(&crate::engine::api::Metadata) -> bool,
) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut rows: Vec<usize> = data
        .connections
        .iter()
        .enumerate()
        .filter(|(_, c)| owner(&c.metadata))
        .filter(|(_, c)| {
            q.is_empty()
                || [
                    c.host(),
                    &c.metadata.process,
                    &c.metadata.process_path,
                    &c.metadata.destination_ip,
                    &c.metadata.source_ip,
                    &c.rule,
                    &c.rule_payload,
                ]
                .iter()
                .any(|v| matches_filter(&q, v))
                || c.chains.iter().any(|v| matches_filter(&q, v))
        })
        .map(|(i, _)| i)
        .collect();
    match sort {
        1 => rows.sort_unstable_by_key(|&n| std::cmp::Reverse(data.connections[n].download)),
        2 => rows.sort_unstable_by_key(|&n| std::cmp::Reverse(data.connections[n].upload)),
        _ => rows
            .sort_unstable_by(|&a, &b| data.connections[b].start.cmp(&data.connections[a].start)),
    }
    rows
}

fn toggle_pause(s: State) {
    s.paused.update(|p| *p = !*p);
    if !s.paused.get_untracked() && s.page.get_untracked() == Page::Connections {
        // A quiet connection subscription may have no further changes.
        s.send(Action::View(Some(Page::Connections)));
    }
}

fn pause(s: State) -> View {
    dynamic_view(move || {
        button(
            if s.paused.get() { "继续" } else { "暂停" },
            move || toggle_pause(s),
        )
    })
}

// All cells in a row refer to one immutable snapshot. Do not duplicate
// paths, chains and metadata for every cell on every tick.
struct ConnectionRow(std::sync::Arc<Connections>, usize);

pub(super) struct ConnectionDetail {
    pub id: String,
    pub title: String,
    pub text: String,
    pub profile: String,
    pub presets: Vec<(&'static str, String)>,
}

fn rule_presets(m: &crate::engine::api::Metadata) -> Vec<(&'static str, String)> {
    let mut presets = Vec::new();
    if !m.host.is_empty() && m.host.parse::<std::net::IpAddr>().is_err() {
        presets.push(("DOMAIN", m.host.clone()));
        presets.push(("DOMAIN-SUFFIX", m.host.clone()));
    }
    if let Ok(ip) = m
        .destination_ip
        .parse::<std::net::IpAddr>()
        .or_else(|_| m.host.parse::<std::net::IpAddr>())
    {
        let (kind, prefix) = if ip.is_ipv4() {
            ("IP-CIDR", 32)
        } else {
            ("IP-CIDR6", 128)
        };
        presets.push((kind, format!("{ip}/{prefix}")));
    }
    for (kind, value) in [
        ("PROCESS-NAME", &m.process),
        ("PROCESS-PATH", &m.process_path),
        ("DST-PORT", &m.destination_port),
    ] {
        if !value.is_empty() {
            presets.push((kind, value.clone()));
        }
    }
    presets
}

impl std::ops::Deref for ConnectionRow {
    type Target = crate::engine::api::Connection;
    fn deref(&self) -> &Self::Target {
        &self.0.connections[self.1]
    }
}

fn connection_chip_padding() -> Points {
    px(((window().width.0 - 800.) / 20.).clamp(5., 10.))
}

fn connection_tools(s: State, rows: Memo<Vec<usize>>) -> View {
    const HINT: &str = "搜索应用、进程、域名、IP、节点或规则";
    let compact = signal(false);
    let filter = search_field(
        s,
        HINT,
        move || if compact.get() { "搜索连接" } else { HINT }.to_owned(),
        false,
    )
    .on_layout(move |b: &Bounds<Points>| compact.set(b.size.width.0 < 320.));
    let sort = s.connection_sort;
    let order = row()
        .gap(px(5.))
        .children(
            ["时间", "下载", "上传"]
                .into_iter()
                .enumerate()
                .map(move |(i, title)| {
                    chip(
                        title,
                        move || sort.get() == i as u8,
                        move || sort.set(i as u8),
                    )
                    .px(connection_chip_padding)
                }),
        );
    row()
        .flex_1()
        .min_w(px(0.))
        .gap(px(8.))
        .child(s.connection_owner.modes())
        .child(filter)
        .child(secondary(move || format!("{} 条连接", rows.with(Vec::len))).flex_shrink_0())
        .child(order)
        .child(pause(s))
        .child(
            destructive("关闭全部", move || {
                s.confirm(
                    "关闭所有连接",
                    "将中断所有正在进行的网络请求，包括当前筛选结果之外的连接。",
                    Action::Close(None),
                )
            })
            .disabled(move || s.connections.with(|v| v.connections.is_empty())),
        )
}

pub(super) fn connections(s: State) -> View {
    let rows = computed(move || {
        s.connections.with(|c| {
            indices(
                c,
                &s.filter.get(),
                s.connection_sort.get(),
                s.connection_owner.filter(),
            )
        })
    });
    let header = page_header(s, Page::Connections)
        .gap(px(8.))
        .child(when(move || s.running(), move || connection_tools(s, rows)));
    let body = only_running(s, move || {
        row().items_stretch().min_h(px(0.)).flex_1().gap(px(12.)).child(owners::panel(s)).child(table().min_w(px(0.))
                .child(table_header().child(secondary("目标与进程").flex_1()).child(secondary("代理链与规则").flex_1())
                    .child(secondary("下载").w(px(72.))).child(secondary("上传").w(px(72.))).child(view().w(px(28.))))
                .child(list(move||rows.with(Vec::len),move|at|{
                    let conn=move||{
                        let i=rows.with(|r|r.get(at.index()).copied())?;
                        let data=s.connections.get();
                        (i<data.connections.len()).then_some(ConnectionRow(data,i))
                    };
                    table_row(60.)
                        .child(control("查看连接详情",move||{
                            if let Some(c)=conn(){
                                let m=&c.metadata;
                                let mut detail=format!("连接 #{}\n目标    {}:{}\n来源    {}:{}\n进程    {}\n路径    {}\n入站    {} · {}\n规则    {} {}\n代理链    {}\n开始时间    {}\n下载    {}\n上传    {}",
                                    c.id,m.destination_ip,m.destination_port,m.source_ip,m.source_port,m.process,m.process_path,m.kind,m.network,
                                    c.rule,c.rule_payload,c.chains.join("  →  "),c.start,bytes(c.download),bytes(c.upload));
                                s.dns_activity.with_untracked(|dns|c.diagnostics.append(&mut detail,dns));
                                let profile = s.config().map(|c| c.current().to_owned()).filter(|p| !p.is_empty()).unwrap_or_else(|| "default".into());
                                s.panel.set(Some(Panel::ConnectionDetail(std::sync::Arc::new(ConnectionDetail {
                                    id: c.id.clone(), title: c.host().to_owned(), text: detail, profile, presets: rule_presets(m),
                                }))));
                            }
                        }).flex_row().flex_1().min_w(px(0.)).items_center().gap_2().h(px(54.)).hover(|h|h.bg(inset()))
                            .child(view().flex_1().min_w(px(0.)).gap_1()
                                .child(label(move||conn().map(|c|format!("{}:{}",c.host(),c.metadata.destination_port)).unwrap_or_default()).truncate())
                                .child(secondary(move||conn().map(|c|format!("{}   {}",c.metadata.network.to_uppercase(),c.metadata.process)).unwrap_or_default()).truncate()))
                            .child(view().flex_1().min_w(px(0.)).gap_1().child(label(move||conn().map(|c|c.chains.join(" → ")).unwrap_or_default()).truncate())
                                .child(secondary(move||conn().map(|c|format!("{} {}",c.rule,c.rule_payload)).unwrap_or_default()).truncate())))
                        .child(secondary(move||conn().map(|c|bytes(c.download)).unwrap_or_default()).w(px(72.)).text_color(good()))
                        .child(secondary(move||conn().map(|c|bytes(c.upload)).unwrap_or_default()).w(px(72.)).text_color(accent()))
                        .child(icon_button("关闭连接",CLOSE_ICON,muted(),move||if let Some(c)=conn(){s.send(Action::Close(Some(c.id.clone())))}))
                }).fade_edges().estimated_item_size(px(60.)).flex_1().empty(s.connection_owner.empty(s))))
    });
    view().flex_1().min_h(px(0.)).child(header).child(body)
}

pub(super) fn logs(s: State) -> View {
    only_running(s, move || {
        let indices = computed(move || {
            let q = s.filter.get().trim().to_lowercase();
            s.logs.with(|logs| {
                logs.iter()
                    .enumerate()
                    .filter(|(_, l)| matches_filter(&q, &l.text) || matches_filter(&q, &l.level))
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            })
        });
        view()
            .flex_1()
            .gap_3()
            .child(
                toolbar(s, "搜索日志内容或级别").child(pause(s)).child(
                    button("清空", move || s.clear_logs())
                        .disabled(move || s.logs.with(|v| v.is_empty())),
                ),
            )
            .child(
                table()
                    .child(
                        secondary("显示本次运行最近 600 条日志。暂停或清空列表不影响日志文件。")
                            .px(px(9.)),
                    )
                    .child(
                        table_header()
                            .gap_3()
                            .child(secondary("时间").w(px(62.)))
                            .child(secondary("级别").w(px(65.)))
                            .child(secondary("日志内容")),
                    )
                    .child(
                        list(
                            move || indices.with(Vec::len),
                            move |at| {
                                let log = move || {
                                    indices
                                        .with(|i| {
                                            i.get(at.index())
                                                .and_then(|n| s.logs.with(|l| l.get(*n).cloned()))
                                        })
                                        .unwrap_or_default()
                                };
                                control("查看完整日志", move || {
                                    let l = log();
                                    s.panel.set(Some(Panel::Detail(
                                        format!("{}   {}", l.time, l.level),
                                        l.text,
                                    )))
                                })
                                .flex_row()
                                .items_center()
                                .gap_3()
                                .h(px(36.))
                                .px(px(7.))
                                .hover(|h| h.bg(inset()))
                                .child(secondary(move || log().time).w(px(62.)))
                                .child(secondary(move || log().level).w(px(65.)).text_color(
                                    move || {
                                        if matches!(log().level.as_str(), "warning" | "error") {
                                            danger()
                                        } else {
                                            accent()
                                        }
                                    },
                                ))
                                .child(label(move || log().text).flex_1().truncate())
                            },
                        )
                        .fade_edges()
                        .estimated_item_size(px(36.))
                        .flex_1()
                        .empty(no_items(
                            s,
                            Page::Logs,
                            "日志",
                            "暂无日志",
                            "等待内核上报事件。",
                        )),
                    ),
            )
    })
}

pub(super) fn rule_tools(s: State) -> View {
    use crate::engine::rules::Request;
    let run = move |request| {
        s.close();
        s.send(Action::Tool(Tool::Rules(request)))
    };
    let inspect = move || {
        library::pick(s, "检查规则集", false, move |input| {
            run(Request::Inspect(input))
        })
    };
    let compile = move || {
        library::pick(s, "选择文本规则集", false, move |input| {
            library::save_as(s, "rules.mrs", move |out| run(Request::Compile(input, out)))
        })
    };
    let dump = move || {
        library::pick(s, "选择 MRS 文件", false, move |input| {
            library::save_as(s, "rules.txt", move |out| run(Request::Dump(input, out)))
        })
    };
    forms::content(s,"规则集工具",button("核对运行规则",move ||run(Request::Compare)).disabled(move ||!s.running()),
        card().child(heading("本地文件"))
        .child(secondary("检查类型和格式、将单一类型的规则编译为 MRS，或导出 MRS 条目。文件在临时目录处理，输出仅保存到新文件。"))
        .child(row().child(button("检查文件",inspect)).child(button("编译为 MRS",compile)).child(button("MRS 导出文本",dump)))
    )
}

pub(super) fn rules(s: State) -> View {
    let ids = computed(move || {
        let q = s.filter.get().trim().to_lowercase();
        s.rules.with(|rules| {
            rules
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    matches_filter(&q, &r.kind)
                        || matches_filter(&q, &r.payload)
                        || matches_filter(&q, &r.proxy)
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        })
    });
    view()
        .flex_1()
        .gap_3()
        .child(
            toolbar(s, "搜索规则、内容或目标")
                .child(button("规则集工具", move || {
                    s.panel.set(Some(Panel::RuleTools))
                }))
                .child(button("编辑规则覆写", move || {
                    if let Some(c) = s.config() {
                        s.send(Action::RuleOverrides {
                            profile: c.current().into(),
                            global: false,
                        })
                    }
                })),
        )
        .child(only_running(s, move || {
            table()
                .child(
                    secondary(move || {
                        format!("共 {} 条规则，开关仅在本次运行生效。", ids.with(Vec::len))
                    })
                    .px(px(9.)),
                )
                .child(
                    table_header()
                        .child(secondary("序号").w(px(44.)))
                        .child(secondary("类型").w(px(103.)))
                        .child(secondary("匹配内容").flex_1())
                        .child(secondary("目标").w(px(125.)))
                        .child(secondary("状态").w(px(93.))),
                )
                .child(
                    list(
                        move || ids.with(Vec::len),
                        move |at| {
                            let rule = move || {
                                ids.with(|i| {
                                    i.get(at.index())
                                        .and_then(|n| s.rules.with(|r| r.get(*n).cloned()))
                                })
                                .unwrap_or_default()
                            };
                            let index = move || {
                                ids.with(|rows| rows.get(at.index()).copied())
                                    .map(|pos| rule().index.unwrap_or(pos))
                            };
                            let pending = move || {
                                s.feedback.find(|i| match i {
                                    feedback::Intent::Rule(id, disabled)
                                        if Some(*id) == index() =>
                                    {
                                        Some(!*disabled)
                                    }
                                    _ => None,
                                })
                            };
                            table_row(45.)
                                .child(
                                    secondary(move || {
                                        ids.with(|i| {
                                            i.get(at.index())
                                                .map_or_else(String::new, |n| (*n + 1).to_string())
                                        })
                                    })
                                    .w(px(44.)),
                                )
                                .child(
                                    secondary(move || rule().kind)
                                        .w(px(103.))
                                        .truncate()
                                        .text_color(accent()),
                                )
                                .child(label(move || rule().payload).flex_1().truncate())
                                .child(secondary(move || rule().proxy).w(px(125.)).truncate())
                                .child(
                                    toggle(
                                        "规则状态",
                                        move || pending().unwrap_or_else(|| !rule().is_disabled()),
                                        move || {
                                            if let Some(i) =
                                                ids.with(|v| v.get(at.index()).copied())
                                            {
                                                let r = rule();
                                                s.send(Action::ToggleRule(
                                                    r.index.unwrap_or(i),
                                                    !r.is_disabled(),
                                                ))
                                            }
                                        },
                                    )
                                    .disabled(move || pending().is_some()),
                                )
                        },
                    )
                    .fade_edges()
                    .estimated_item_size(px(45.))
                    .flex_1()
                    .empty(no_items(
                        s,
                        Page::Rules,
                        "规则",
                        "暂无规则",
                        "请检查当前配置的规则列表。",
                    )),
                )
        }))
}

fn provider_action(s: State, request: Request) -> Action {
    Action::Tool(Tool::Provider {
        profile: s
            .config()
            .map_or_else(String::new, |c| c.current().to_owned()),
        request,
    })
}

pub(super) fn provider(s: State, p: Provider) -> View {
    let proxy = p.kind == "proxies";
    let name = p.name.clone();
    let initial = provider_action(s, Request::Health(p.name.clone()));
    let restore = provider_action(
        s,
        Request::Load {
            kind: p.kind.clone(),
            name: p.name.clone(),
            source: None,
        },
    );
    let mut panel = view()
        .flex_1()
        .gap_3()
        .child(heading(p.name.clone()).truncate())
        .child(secondary(format!(
            "{} · {} · {} 项",
            if proxy { "节点集" } else { "规则集" },
            p.driver,
            p.count
        )));
    if proxy {
        panel = panel.child(row().child(button("健康检查", move || {
            s.confirm(
                "检查集合节点",
                format!("将按「{name}」配置的测速地址检查集合中的节点。"),
                initial.clone(),
            );
        })));
    }
    if p.format.eq_ignore_ascii_case("mrs") {
        panel = panel.child(secondary(
            "MRS 为二进制规则集，请从来源更新或使用规则集工具导出文本。",
        ));
    } else if matches!(p.driver.as_str(), "File" | "HTTP") {
        let profile = s
            .config()
            .map_or_else(String::new, |c| c.current().to_owned());
        let load = move || {
            let (name, kind, profile) = (p.name.clone(), p.kind.clone(), profile.clone());
            library::pick(s, "选择集合文本文件", false, move |path| {
                let request = Request::Load {
                    kind,
                    name: name.clone(),
                    source: Some(path),
                };
                let message = format!("确认将所选文件载入「{name}」？请仅使用可信文件。");
                s.confirm(
                    "替换集合内容",
                    message,
                    Action::Tool(Tool::Provider { profile, request }),
                );
            })
        };
        let undo = move || {
            s.confirm(
                "恢复集合内容",
                "将用当前订阅保留的上一份内容替换集合缓存。",
                restore.clone(),
            )
        };
        let description =
            "本地载入会替换集合缓存并立即生效。仅保留上一份文本内容，来源更新可能再次替换缓存。";
        panel = panel.child(secondary(description)).child(
            row()
                .child(button("载入本地文件", load))
                .child(button("恢复上一份", undo)),
        );
    }
    panel.child(row().justify_end().child(button("关闭", move || s.close())))
}

pub(super) fn providers(s: State) -> View {
    only_running(s, move || {
        let rows = computed(move || {
            let q = s.filter.get().trim().to_lowercase();
            s.providers.with(|data| {
                data.iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        matches_filter(&q, &p.name)
                            || matches_filter(&q, &p.driver)
                            || matches_filter(
                                &q,
                                if p.kind == "rules" {
                                    "规则集"
                                } else {
                                    "节点集"
                                },
                            )
                    })
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            })
        });
        view()
            .flex_1()
            .gap_3()
            .child(
                toolbar(s, "搜索名称、类型或来源")
                    .child(button("刷新列表", move || s.send(Action::Refresh)))
                    .child(button("清理副本", move || {
                        s.confirm(
                            "清理当前订阅的集合副本",
                            "删除本地载入前保留的所有恢复副本。运行中的集合和其他订阅不受影响。",
                            provider_action(s, Request::Clear),
                        );
                    }))
                    .child(button("更新地理数据", move || {
                        s.send(Action::UpdateGeo)
                    })),
            )
            .child(
                table()
                    .child(
                        table_header()
                            .child(secondary("资源与来源").flex_1())
                            .child(secondary("更新时间").w(px(158.)))
                            .child(secondary("操作").w(px(157.))),
                    )
                    .child(
                        list(
                            move || rows.with(Vec::len),
                            move |at| {
                                let get = move || {
                                    rows.with(|ids| {
                                        ids.get(at.index())
                                            .and_then(|i| s.providers.with(|v| v.get(*i).cloned()))
                                    })
                                    .unwrap_or_default()
                                };
                                table_row(66.)
                                    .child(
                                        view()
                                            .flex_1()
                                            .gap_1()
                                            .child(label(move || get().name).truncate())
                                            .child(secondary(move || {
                                                let p = get();
                                                format!(
                                                    "{}   ·   {}   ·   {} 项",
                                                    if p.kind == "rules" {
                                                        "规则集"
                                                    } else {
                                                        "节点集"
                                                    },
                                                    p.driver,
                                                    p.count
                                                )
                                            })),
                                    )
                                    .child(
                                        secondary(move || {
                                            let updated = get().updated;
                                            if updated.is_empty() {
                                                "—".to_owned()
                                            } else {
                                                updated
                                                    .chars()
                                                    .take(19)
                                                    .collect::<String>()
                                                    .replace('T', " ")
                                            }
                                        })
                                        .w(px(158.)),
                                    )
                                    .child(dynamic(move || {
                                        let p = get();
                                        let mut actions = row().w(px(157.)).justify_end();
                                        let default = p.kind == "proxies" && p.name == "default";
                                        if p.kind == "proxies"
                                            && (default || p.driver.eq_ignore_ascii_case("inline"))
                                        {
                                            actions = actions
                                                .child(button("管理订阅", move || {
                                                    s.goto(Page::Profiles)
                                                }));
                                        } else {
                                            let update = Action::UpdateProvider(
                                                p.kind.clone(),
                                                p.name.clone(),
                                            );
                                            actions = actions.child(button("更新", move || {
                                                s.send(update.clone())
                                            }));
                                        }
                                        if !default {
                                            actions = actions.child(button("管理", move || {
                                                s.panel.set(Some(Panel::Provider(p.clone())))
                                            }));
                                        }
                                        actions
                                    }))
                            },
                        )
                        .flex_1()
                        .fade_edges()
                        .estimated_item_size(px(66.))
                        .empty(no_items(
                            s,
                            Page::Providers,
                            "外部资源",
                            "暂无外部资源",
                            "当前订阅未配置外部规则集或节点集。",
                        )),
                    ),
            )
    })
}

pub(super) fn usage(s: State) -> View {
    let refresh = move || {
        s.send(Action::Usage(
            s.range.get_untracked(),
            s.dimension.get_untracked(),
        ))
    };
    view()
        .flex_1()
        .gap_3()
        .child(
            row()
                .children(
                    [
                        (Range::Hour, "1 小时"),
                        (Range::Day, "24 小时"),
                        (Range::Week, "7 天"),
                        (Range::Month, "30 天"),
                    ]
                    .map(|(r, title)| {
                        chip(
                            title,
                            move || s.range.get() == r,
                            move || {
                                s.range.set(r);
                                refresh()
                            },
                        )
                    }),
                )
                .child(spacer())
                .child(button("刷新", refresh)),
        )
        .child(
            card()
                .child(
                    row()
                        .child(
                            heading(move || {
                                s.report.with(|r| format!("下载  {}", bytes(r.download)))
                            })
                            .text_color(download()),
                        )
                        .child(
                            heading(move || {
                                s.report.with(|r| format!("上传  {}", bytes(r.upload)))
                            })
                            .text_color(upload()),
                        ),
                )
                .child(themes::chart(s, move || {
                    s.report
                        .with(|r| r.points.iter().map(|(_, up, down)| (*up, *down)).collect())
                })),
        )
        .child(
            card()
                .flex_1()
                .child(
                    row()
                        .children(
                            [
                                (Dimension::Host, "域名"),
                                (Dimension::Process, "进程"),
                                (Dimension::Outbound, "出站"),
                                (Dimension::Source, "来源"),
                            ]
                            .map(|(d, title)| {
                                chip(
                                    title,
                                    move || s.dimension.get() == d,
                                    move || {
                                        s.dimension.set(d);
                                        refresh()
                                    },
                                )
                            }),
                        )
                        .child(spacer())
                        .child(secondary("下载").w(px(95.)))
                        .child(secondary("上传").w(px(95.))),
                )
                .child(
                    list(
                        move || s.report.with(|r| r.rows.len()),
                        move |at| {
                            let record = move || {
                                s.report
                                    .with(|r| r.rows.get(at.index()).cloned())
                                    .unwrap_or_default()
                            };
                            row()
                                .h(px(36.))
                                .child(label(move || record().0).flex_1().truncate())
                                .child(secondary(move || bytes(record().2)).w(px(95.)))
                                .child(secondary(move || bytes(record().1)).w(px(95.)))
                        },
                    )
                    .fade_edges()
                    .estimated_item_size(px(36.))
                    .flex_1()
                    .empty(dynamic(move || {
                        if s.feedback.failed(Page::Traffic) {
                            empty("统计数据读取失败", "请稍后重试。")
                        } else if s
                            .config()
                            .is_some_and(|c| c.app["enableTrafficLogger"] == true)
                        {
                            empty("暂无统计数据", "此时间段还没有记录到流量。")
                        } else {
                            empty("流量记录已关闭", "开启后会在本机记录新连接的流量。")
                                .child(button("前往应用设置", move || s.goto(Page::Settings)))
                        }
                    })),
                ),
        )
}
