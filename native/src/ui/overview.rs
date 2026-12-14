use super::*;

fn metric(title: &'static str, value: impl Fn() -> String + 'static, tone: AdaptiveColor) -> View {
    view()
        .gap(px(5.))
        .flex_1()
        .min_w(px(0.))
        .child(secondary(title))
        .child(
            text(value)
                .text_size(|| px(if window().width.0 < 960. { 18. } else { 22. }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tone)
                .truncate(),
        )
}

pub(super) fn chart(series: impl Fn() -> Vec<(u64, u64)> + 'static) -> View {
    let size = signal((0f32, 0f32));
    view()
        .w_full()
        .h(|| px(((window().height.0 - 600.) * 0.22 + 86.).clamp(86., 178.)))
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(
            nsh_core::element::canvas(move || {
                let (w, h) = size.get();
                if w < 1. || h < 1. {
                    return Painter::new();
                }
                let values = series();
                let max = values
                    .iter()
                    .map(|(a, b)| (*a).max(*b))
                    .max()
                    .unwrap_or_default()
                    .max(1) as f32;
                let mut painter = Painter::new()
                    .stroke_color(resolved(border()))
                    .line_width(1.);
                for n in 0..=3 {
                    let y = 4. + n as f32 * (h - 8.) / 3.;
                    painter = painter.begin_path().move_to(0., y).line_to(w, y).stroke();
                }
                let count = values.len().saturating_sub(1).max(1) as f32;
                for down in [false, true] {
                    let tone = resolved(if down { good() } else { accent() });
                    let fill = nsh_core::canvas::CanvasGradient::linear(
                        point(px(0.), px(0.)),
                        point(px(0.), px(h)),
                    )
                    .add_color_stop(Percentage(0.), tone.alpha(0.18))
                    .add_color_stop(Percentage(1.), tone.alpha(0.01));
                    painter = painter.begin_path().line_width(2.).stroke_color(tone);
                    for (i, (up, dn)) in values.iter().enumerate() {
                        let x = i as f32 * w / count;
                        let y = h - 4. - (h - 12.) * if down { *dn } else { *up } as f32 / max;
                        painter = if i == 0 {
                            painter.move_to(x, y)
                        } else {
                            painter.line_to(x, y)
                        };
                    }
                    painter = painter.stroke();
                    if values.len() > 1 {
                        painter = painter
                            .line_to(w, h - 4.)
                            .line_to(0., h - 4.)
                            .close_path()
                            .fill_style(fill)
                            .fill();
                    }
                }
                painter
            })
            .size_full(),
        )
}

fn welcome(s: State) -> View {
    let has_profiles = s
        .config()
        .is_some_and(|c| !c.items(Kind::Profile).is_empty());
    let title = if has_profiles {
        "选择要使用的订阅"
    } else {
        "添加第一份订阅"
    };
    let intro = if has_profiles {
        "选择订阅后可检查配置，再启动内核。"
    } else {
        "粘贴订阅链接或本地 YAML，保存后再启动内核。"
    };
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .pb(px(25.))
        .child(
            view()
                .w_full()
                .max_w(px(475.))
                .items_center()
                .gap(px(14.))
                .child(image(logo(false)).size(px(72.)).rounded(px(18.)))
                .child(
                    heading(title)
                        .text_size(px(23.))
                        .font_weight(FontWeight::BOLD),
                )
                .child(label(intro).text_color(muted()))
                .child(
                    row()
                        .pt(px(9.))
                        .gap(px(9.))
                        .child(
                            primary_button(
                                if has_profiles {
                                    "管理订阅"
                                } else {
                                    "添加订阅"
                                },
                                move || {
                                    if has_profiles {
                                        s.goto(Page::Profiles)
                                    } else {
                                        s.add(Kind::Profile)
                                    }
                                },
                            )
                            .min_h(px(39.))
                            .px(px(19.)),
                        )
                        .child(button("从旧版导入", move || library::migrate(s)).min_h(px(39.)))
                        .child(button("导入备份", move || library::restore(s)).min_h(px(39.))),
                )
                .child(secondary("导入后不会自动开启系统代理或虚拟网卡。").mt(px(6.))),
        )
}

pub(super) fn page(s: State) -> View {
    view().flex_1().child(
        when(
            move || s.config().is_some_and(|c| c.has_profile()),
            move || overview(s),
        )
        .otherwise(move || welcome(s)),
    )
}

fn overview(s: State) -> View {
    let mode = move || {
        let c = s.config().unwrap();
        let title = MODES
            .iter()
            .find(|(k, _)| *k == string(&c.control, "mode"))
            .map_or("规则", |(_, label)| *label);
        format!(
            "{}  ·  {}模式  ·  混合端口 {}",
            c.core(),
            title,
            c.control["mixed-port"]
        )
    };
    scrolled(
        stack()
            .child(
                card().child(
                    row()
                        .gap(px(13.))
                        .child(emblem(Page::Profiles.path(), true))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.))
                                .gap(px(7.))
                                .child(
                                    heading(move || {
                                        let c = s.config().unwrap();
                                        c.item(Kind::Profile, c.current())
                                            .map(|item| string(item, "name").to_owned())
                                            .unwrap_or_else(|_| "尚未选择订阅".into())
                                    })
                                    .text_size(px(18.))
                                    .truncate(),
                                )
                                .child(secondary(mode)),
                        )
                        .child(button("管理订阅", move || s.goto(Page::Profiles)))
                        .child(
                            button("检查配置", move || s.send(Action::Check))
                                .disabled(move || s.busy.get()),
                        ),
                ),
            )
            .child(
                when(
                    move || s.running(),
                    move || {
                        card()
                            .child(
                                row()
                                    .child(heading("实时流量"))
                                    .child(spacer())
                                    .child(secondary("最近 60 个采样"))
                                    .child(button("历史统计", move || s.goto(Page::Traffic)))
                                    .child(button("查看连接", move || {
                                        s.goto(Page::Connections)
                                    })),
                            )
                            .child(
                                row()
                                    .child(metric(
                                        "↓ 下载",
                                        move || rate(s.speed.get().down),
                                        good(),
                                    ))
                                    .child(metric(
                                        "↑ 上传",
                                        move || rate(s.speed.get().up),
                                        accent(),
                                    ))
                                    .child(metric(
                                        "活动连接",
                                        move || s.summary.with(|c| c.count.to_string()),
                                        ink(),
                                    ))
                                    .child(metric(
                                        "内核内存",
                                        move || {
                                            s.summary.with(|c| {
                                                if c.memory == 0 {
                                                    "—".to_owned()
                                                } else {
                                                    bytes(c.memory)
                                                }
                                            })
                                        },
                                        ink(),
                                    )),
                            )
                            .child(chart(move || {
                                s.history.with(|h| {
                                    let mut data = vec![(0, 0); 60 - h.len()];
                                    data.extend(h.iter().map(|v| (v.up, v.down)));
                                    data
                                })
                            }))
                            .child(row().justify_between().child(secondary(move || {
                                s.summary.with(|c| {
                                    format!(
                                        "本次下载 {}    上传 {}",
                                        bytes(c.download_total),
                                        bytes(c.upload_total)
                                    )
                                })
                            })))
                    },
                )
                .otherwise(move || {
                    card()
                        .gap_3()
                        .child(heading("内核已停止"))
                        .child(secondary(
                            "启动时会先校验配置。启动后可选择节点，再按需开启系统代理。",
                        ))
                        .child(
                            row()
                                .child(
                                    primary_button("启动并查看节点", move || s.start_stop())
                                        .disabled(move || s.busy.get()),
                                )
                                .child(button("历史统计", move || s.goto(Page::Traffic))),
                        )
                }),
            )
            .child(
                row()
                    .gap(px(14.))
                    .items_stretch()
                    .child(
                        section("网络接管")
                            .flex_1()
                            .child(setting(
                                "系统代理",
                                "启动后使用混合端口",
                                toggle(
                                    "切换系统代理",
                                    move || s.system_proxy(),
                                    move || s.toggle_proxy(),
                                )
                                .disabled(move || !s.running() && !s.system_proxy()),
                            ))
                            .child(setting(
                                "虚拟网卡",
                                "TUN · 接管系统路由",
                                toggle(
                                    "切换虚拟网卡",
                                    move || s.tun(),
                                    move || super::settings::toggle_tun(s),
                                ),
                            )),
                    )
                    .child(
                        section("内核管理")
                            .flex_1()
                            .child(secondary(move || {
                                s.status.with(|st| {
                                    st.as_ref().and_then(|v| v.pid).map_or_else(
                                        || "可调整监听端口和内核版本".to_owned(),
                                        |pid| format!("进程 ID   {pid}"),
                                    )
                                })
                            }))
                            .child(
                                row()
                                    .flex_wrap()
                                    .child(button("内核设置", move || s.goto(Page::Core)))
                                    .child(when(
                                        move || s.running(),
                                        move || {
                                            row()
                                                .flex_wrap()
                                                .child(
                                                    button("重载配置", move || {
                                                        s.send(Action::Reload)
                                                    })
                                                    .disabled(move || s.busy.get()),
                                                )
                                                .child(
                                                    button("重启", move || {
                                                        s.send(Action::Restart)
                                                    })
                                                    .disabled(move || s.busy.get()),
                                                )
                                        },
                                    )),
                            ),
                    ),
            ),
    )
}
