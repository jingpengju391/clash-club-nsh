use super::*;

fn metric(title: &'static str, value: impl Fn() -> String + 'static, tone: AdaptiveColor) -> View {
    view().gap(px(7.)).flex_1().child(secondary(title)).child(
        text(value)
            .text_size(px(21.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(tone)
            .truncate(),
    )
}

pub(super) fn chart(series: impl Fn() -> Vec<(u64, u64)> + 'static) -> View {
    let width = signal(0f32);
    view()
        .w_full()
        .h(px(142.))
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .child(
            nsh_core::element::canvas(move || {
                let w = width.get().max(1.);
                let values = series();
                let max = values
                    .iter()
                    .map(|(a, b)| (*a).max(*b))
                    .max()
                    .unwrap_or_default()
                    .max(1) as f32;
                let color = |tone: AdaptiveColor| if dark() { tone.dark } else { tone.light };
                let mut painter = Painter::new().stroke_color(color(border())).line_width(1.);
                for n in 0..=4 {
                    let y = 6. + n as f32 * 32.;
                    painter = painter.begin_path().move_to(0., y).line_to(w, y).stroke();
                }
                let count = values.len().saturating_sub(1).max(1) as f32;
                for down in [false, true] {
                    painter = painter
                        .begin_path()
                        .line_width(2.)
                        .stroke_color(color(if down { good() } else { accent() }));
                    for (i, (up, dn)) in values.iter().enumerate() {
                        let x = i as f32 * w / count;
                        let y = 134. - 122. * if down { *dn } else { *up } as f32 / max;
                        painter = if i == 0 {
                            painter.move_to(x, y)
                        } else {
                            painter.line_to(x, y)
                        };
                    }
                    painter = painter.stroke();
                }
                painter
            })
            .size_full(),
        )
}

pub(super) fn page(s: State) -> View {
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
                        .child(
                            view()
                                .flex_1()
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
                        .child(dynamic(move || {
                            if s.config()
                                .is_some_and(|c| c.items(Kind::Profile).is_empty())
                            {
                                button("导入订阅", move || s.add(Kind::Profile))
                            } else {
                                button("管理订阅", move || s.goto(Page::Profiles))
                            }
                        }))
                        .child(button("检查配置", move || s.send(Action::Check))),
                ),
            )
            .child(
                card()
                    .child(
                        row()
                            .child(heading("实时流量"))
                            .child(spacer())
                            .child(secondary("最近 60 个采样"))
                            .child(button("历史统计", move || s.goto(Page::Traffic))),
                    )
                    .child(
                        row()
                            .child(metric("↓ 下载", move || rate(s.speed.get().down), good()))
                            .child(metric("↑ 上传", move || rate(s.speed.get().up), accent()))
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
                    .child(
                        row()
                            .justify_between()
                            .child(secondary(move || {
                                s.summary.with(|c| {
                                    format!(
                                        "本次下载 {}    上传 {}",
                                        bytes(c.download_total),
                                        bytes(c.upload_total)
                                    )
                                })
                            }))
                            .child(button("查看连接", move || s.goto(Page::Connections))),
                    ),
            )
            .child(
                row()
                    .items_stretch()
                    .child(
                        section("网络接管")
                            .flex_1()
                            .child(setting(
                                "系统代理",
                                "使用当前混合端口",
                                toggle(
                                    "切换系统代理",
                                    move || s.system_proxy(),
                                    move || s.send(Action::SystemProxy(!s.system_proxy())),
                                ),
                            ))
                            .child(setting(
                                "虚拟网卡",
                                "TUN",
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
                                        || "启动内核后可切换节点和查看连接".to_owned(),
                                        |pid| format!("进程 ID   {pid}"),
                                    )
                                })
                            }))
                            .child(
                                row()
                                    .flex_wrap()
                                    .child(button("内核设置", move || s.goto(Page::Core)))
                                    .child(
                                        button("重新加载", move || s.send(Action::Reload))
                                            .disabled(move || !s.running()),
                                    )
                                    .child(
                                        button("重启", move || s.send(Action::Restart))
                                            .disabled(move || !s.running()),
                                    ),
                            ),
                    ),
            ),
    )
}
