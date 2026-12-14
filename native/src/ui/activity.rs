use super::*;
use crate::engine::{
    api::Connections,
    usage::{Dimension, Range},
};

fn toolbar(s: State, placeholder: &'static str) -> View {
    row()
        .child(input_box("筛选", placeholder, s.filter, false).flex_1())
        .child(button("清除", move || s.filter.set(String::new())))
}

fn matches_filter(q: &str, v: &str) -> bool {
    q.is_empty() || v.to_lowercase().contains(q)
}

fn only_running(s: State, content: impl Fn() -> View + 'static) -> View {
    view()
        .flex_1()
        .child(when(move || s.running(), content).otherwise(|| {
            empty(
                "内核已停止",
                "请从右上角启动内核，或先在订阅管理中选择配置。",
            )
        }))
}

pub(super) fn proxies(s: State) -> View {
    only_running(s, move || {
        let names = computed(move || s.groups.with(|p| p.groups()));
        let sort = signal(false);
        let members = computed(move || {
            let selected = s.selected.get();
            let q = s.filter.get().trim().to_lowercase();
            let groups = s.groups.get();
            let mut rows: Vec<_> = groups
                .proxies
                .get(&selected)
                .map(|p| {
                    p.all
                        .iter()
                        .filter(|name| matches_filter(&q, name))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            if sort.get() {
                s.delays.with(|d| {
                    rows.sort_by_key(|k| {
                        d.get(k)
                            .copied()
                            .or_else(|| groups.proxies.get(k)?.history.last().map(|d| d.delay))
                            .filter(|ms| *ms > 0)
                            .unwrap_or(u32::MAX)
                    })
                })
            }
            rows
        });
        view()
            .flex_1()
            .gap(px(14.))
            .child(
                toolbar(s, "搜索代理节点")
                    .child(chip(
                        "按延迟",
                        move || sort.get(),
                        move || sort.update(|v| *v = !*v),
                    ))
                    .child(button("刷新", move || s.send(Action::Refresh)))
                    .child(
                        primary_button("全部测速", move || {
                            s.testing.set(true);
                            s.send(Action::Delay(members.get_untracked()))
                        })
                        .disabled(move || s.testing.get()),
                    ),
            )
            .child(
                row()
                    .items_stretch()
                    .flex_1()
                    .child(
                        card().w(px(190.)).p(px(8.)).child(
                            list(
                                move || names.with(|n| n.len()),
                                move |at| {
                                    let name = move || {
                                        names.with(|n| {
                                            n.get(at.index()).cloned().unwrap_or_default()
                                        })
                                    };
                                    let active = move || name() == s.selected.get();
                                    view().py(px(2.)).child(
                                        control("选择代理组", move || {
                                            s.selected.set(name());
                                            s.filter.set(String::new())
                                        })
                                        .label(name)
                                        .h(px(56.))
                                        .justify_center()
                                        .px_2()
                                        .gap(px(4.))
                                        .bg(move || if active() { tint() } else { surface() })
                                        .hover(|h| h.bg(hover()))
                                        .child(
                                            label(name)
                                                .text_color(
                                                    move || if active() { accent() } else { ink() },
                                                )
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate(),
                                        )
                                        .child(
                                            secondary(move || {
                                                s.groups.with(|g| {
                                                    g.proxies
                                                        .get(&name())
                                                        .map(|p| p.now.clone())
                                                        .unwrap_or_default()
                                                })
                                            })
                                            .truncate(),
                                        ),
                                    )
                                },
                            )
                            .estimated_item_size(px(60.))
                            .flex_1(),
                        ),
                    )
                    .child(
                        card()
                            .flex_1()
                            .child(
                                row()
                                    .child(heading(move || s.selected.get()).flex_1().truncate())
                                    .child(secondary(move || {
                                        format!("{} 个节点", members.with(Vec::len))
                                    }))
                                    .child(button("取消固定", move || {
                                        s.send(Action::Unfix(s.selected.get_untracked()))
                                    })),
                            )
                            .child(
                                list(
                                    move || members.with(Vec::len),
                                    move |at| {
                                        let name = move || {
                                            members.with(|n| {
                                                n.get(at.index()).cloned().unwrap_or_default()
                                            })
                                        };
                                        let active = move || {
                                            s.groups.with(|g| {
                                                g.proxies
                                                    .get(&s.selected.get())
                                                    .is_some_and(|p| p.now == name())
                                            })
                                        };
                                        let ms = move || {
                                            s.delays.with(|d| d.get(&name()).copied()).or_else(
                                                || {
                                                    s.groups.with(|g| {
                                                        g.proxies
                                                            .get(&name())?
                                                            .history
                                                            .last()
                                                            .map(|h| h.delay)
                                                    })
                                                },
                                            )
                                        };
                                        row()
                                            .h(px(58.))
                                            .child(
                                                control("选择节点", move || {
                                                    s.send(Action::SelectProxy(
                                                        s.selected.get_untracked(),
                                                        name(),
                                                    ))
                                                })
                                                .label(name)
                                                .flex_row()
                                                .items_center()
                                                .flex_1()
                                                .gap_2()
                                                .h(px(52.))
                                                .px_3()
                                                .bg(move || if active() { tint() } else { inset() })
                                                .hover(|h| h.bg(hover()))
                                                .child(
                                                    view()
                                                        .flex_1()
                                                        .gap_1()
                                                        .child(
                                                            label(name)
                                                                .truncate()
                                                                .font_weight(FontWeight::MEDIUM),
                                                        )
                                                        .child(
                                                            secondary(move || {
                                                                s.groups.with(|g| {
                                                                    g.proxies
                                                                        .get(&name())
                                                                        .map(|p| p.kind.clone())
                                                                        .unwrap_or_default()
                                                                })
                                                            })
                                                            .truncate(),
                                                        ),
                                                )
                                                .child(
                                                    secondary(
                                                        move || {
                                                            if active() { "当前" } else { "" }
                                                        },
                                                    )
                                                    .text_color(accent()),
                                                )
                                                .child(
                                                    secondary(move || match ms() {
                                                        Some(0) => "超时".into(),
                                                        Some(n) => format!("{n} ms"),
                                                        None => "—".into(),
                                                    })
                                                    .text_color(move || match ms() {
                                                        Some(0) => danger(),
                                                        Some(_) => good(),
                                                        None => muted(),
                                                    }),
                                                ),
                                            )
                                            .child(
                                                button("测速", move || {
                                                    s.send(Action::Delay(vec![name()]))
                                                })
                                                .disabled(move || s.testing.get()),
                                            )
                                    },
                                )
                                .estimated_item_size(px(58.))
                                .flex_1()
                                .empty(empty("没有匹配的节点", "清除筛选或选择其他代理组。")),
                            ),
                    ),
            )
    })
}

fn indices(data: &Connections, query: &str, sort: u8) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    let mut rows: Vec<usize> = data
        .connections
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            q.is_empty()
                || [
                    c.host(),
                    &c.metadata.process,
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

fn pause(s: State) -> View {
    dynamic_view(move || {
        button(
            if s.paused.get() { "继续" } else { "暂停" },
            move || s.paused.update(|p| *p = !*p),
        )
    })
}

// All cells in a row refer to one immutable snapshot. Do not duplicate
// paths, chains and metadata for every cell on every tick.
struct ConnectionRow(std::sync::Arc<Connections>, usize);

impl std::ops::Deref for ConnectionRow {
    type Target = crate::engine::api::Connection;
    fn deref(&self) -> &Self::Target {
        &self.0.connections[self.1]
    }
}

pub(super) fn connections(s: State) -> View {
    only_running(s, move || {
        let sort = signal(0u8);
        let rows = computed(move || {
            s.connections
                .with(|c| indices(c, &s.filter.get(), sort.get()))
        });
        view().flex_1().gap_3()
            .child(toolbar(s,"搜索域名、进程、IP、节点或规则")
                .child(pause(s))
                .child(destructive("关闭全部",move||s.confirm("关闭所有连接","进行中的网络请求将会中断。",Action::Close(None)))))
            .child(row().child(secondary(move||format!("{} 条连接",rows.with(Vec::len)))).child(spacer())
                .children(["时间","下载","上传"].into_iter().enumerate().map(|(i,k)|chip(k,move||sort.get()==i as u8,move||sort.set(i as u8)))))
            .child(card().flex_1()
                .child(row().child(secondary("目标与进程").flex_1()).child(secondary("代理链与规则").flex_1())
                    .child(secondary("下载").w(px(88.))).child(secondary("上传").w(px(88.))).child(view().w(px(58.))))
                .child(list(move||rows.with(Vec::len),move|at|{
                    let conn=move||{
                        let i=rows.with(|r|r.get(at.index()).copied())?;
                        let data=s.connections.get();
                        (i<data.connections.len()).then_some(ConnectionRow(data,i))
                    };
                    row().h(px(60.)).border_b_1().border_color(border())
                        .child(control("查看连接详情",move||{
                            if let Some(c)=conn(){
                                let m=&c.metadata;
                                let detail=format!("目标    {}:{}\n来源    {}:{}\n进程    {}\n路径    {}\n入站    {} · {}\n规则    {} {}\n代理链    {}\n开始时间    {}\n下载    {}\n上传    {}",
                                    m.destination_ip,m.destination_port,m.source_ip,m.source_port,m.process,m.process_path,m.kind,m.network,
                                    c.rule,c.rule_payload,c.chains.join("  →  "),c.start,bytes(c.download),bytes(c.upload));
                                s.panel.set(Some(Panel::Detail(c.host().to_owned(),detail)));
                            }
                        }).flex_row().flex_1().items_center().gap_2().h(px(54.)).hover(|h|h.bg(inset()))
                            .child(view().flex_1().gap_1()
                                .child(label(move||conn().map(|c|format!("{}:{}",c.host(),c.metadata.destination_port)).unwrap_or_default()).truncate())
                                .child(secondary(move||conn().map(|c|format!("{}   {}",c.metadata.network.to_uppercase(),c.metadata.process)).unwrap_or_default()).truncate()))
                            .child(view().flex_1().gap_1().child(label(move||conn().map(|c|c.chains.join(" → ")).unwrap_or_default()).truncate())
                                .child(secondary(move||conn().map(|c|format!("{} {}",c.rule,c.rule_payload)).unwrap_or_default()).truncate())))
                        .child(secondary(move||conn().map(|c|bytes(c.download)).unwrap_or_default()).w(px(88.)).text_color(good()))
                        .child(secondary(move||conn().map(|c|bytes(c.upload)).unwrap_or_default()).w(px(88.)).text_color(accent()))
                        .child(button("关闭",move||if let Some(c)=conn(){s.send(Action::Close(Some(c.id.clone())))}))
                }).estimated_item_size(px(60.)).flex_1().empty(empty("暂无连接","发起网络请求后可在这里查看。"))))
    })
}

pub(super) fn logs(s: State) -> View {
    only_running(s, move || {
        let indices = computed(move || {
            let q = s.filter.get().to_lowercase();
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
                toolbar(s, "搜索日志内容或级别")
                    .child(pause(s))
                    .child(button("清空", move || s.logs.set(Default::default()))),
            )
            .child(
                card()
                    .flex_1()
                    .child(secondary(
                        "仅在打开本页时接收内核日志，最多保留最近 600 条。",
                    ))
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
                        .estimated_item_size(px(36.))
                        .flex_1()
                        .empty(empty("暂无日志", "等待内核上报事件。")),
                    ),
            )
    })
}

pub(super) fn rules(s: State) -> View {
    let ids = computed(move || {
        let q = s.filter.get().to_lowercase();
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
            toolbar(s, "搜索规则、内容或目标").child(button("编辑规则覆写", move || {
                if let Some(c) = s.config() {
                    s.send(Action::Read(Document::Rules(
                        if c.current().is_empty() {
                            "default"
                        } else {
                            c.current()
                        }
                        .into(),
                    )))
                }
            })),
        )
        .child(only_running(s, move || {
            card()
                .flex_1()
                .child(secondary(move || {
                    format!("共 {} 条规则，开关仅在本次运行生效。", ids.with(Vec::len))
                }))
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
                            row()
                                .h(px(45.))
                                .border_b_1()
                                .border_color(border())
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
                                .child(toggle(
                                    "规则状态",
                                    move || !rule().is_disabled(),
                                    move || {
                                        if let Some(i) = ids.with(|v| v.get(at.index()).copied()) {
                                            let r = rule();
                                            s.send(Action::ToggleRule(
                                                r.index.unwrap_or(i),
                                                !r.is_disabled(),
                                            ))
                                        }
                                    },
                                ))
                        },
                    )
                    .estimated_item_size(px(45.))
                    .flex_1()
                    .empty(empty("暂无规则", "请检查当前配置的规则列表。")),
                )
        }))
}

pub(super) fn providers(s: State) -> View {
    only_running(s, move || {
        view()
            .flex_1()
            .gap_3()
            .child(
                row()
                    .child(button("刷新列表", move || s.send(Action::Refresh)))
                    .child(button("更新地理数据", move || {
                        s.send(Action::UpdateGeo)
                    })),
            )
            .child(
                card().flex_1().child(
                    list(
                        move || s.providers.with(|v| v.len()),
                        move |at| {
                            let get = move || {
                                s.providers
                                    .with(|v| v.get(at.index()).cloned())
                                    .unwrap_or_default()
                            };
                            row()
                                .h(px(66.))
                                .border_b_1()
                                .border_color(border())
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
                                .child(secondary(move || {
                                    get()
                                        .updated
                                        .chars()
                                        .take(19)
                                        .collect::<String>()
                                        .replace('T', " ")
                                }))
                                .child(dynamic(move || {
                                    let p = get();
                                    // Mihomo's inline Update only changes its timestamp.
                                    if p.kind == "proxies"
                                        && p.driver.eq_ignore_ascii_case("inline")
                                    {
                                        return button("管理订阅", move || {
                                            s.goto(Page::Profiles)
                                        });
                                    }
                                    button("更新", move || {
                                        s.send(Action::UpdateProvider(
                                            p.kind.clone(),
                                            p.name.clone(),
                                        ))
                                    })
                                }))
                        },
                    )
                    .flex_1()
                    .estimated_item_size(px(66.))
                    .empty(empty("暂无外部资源", "当前订阅未配置外部规则集或节点集。")),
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
                            .text_color(good()),
                        )
                        .child(
                            heading(move || {
                                s.report.with(|r| format!("上传  {}", bytes(r.upload)))
                            })
                            .text_color(accent()),
                        ),
                )
                .child(overview::chart(move || {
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
                    .estimated_item_size(px(36.))
                    .flex_1()
                    .empty(empty("暂无统计数据", "可在应用设置中启用流量记录。")),
                ),
        )
}
