mod insights;
use super::*;
use crate::engine::portrait::{Portrait, Switches};

fn identity(p: &Portrait) -> &'static str {
    let flights = p.flights();
    if flights == 0 {
        return "等待首航";
    }
    if p.visits.len() >= 10 {
        return "环球旅行家";
    }
    if p.longest >= 24 * 3600 {
        return "长航线机长";
    }
    if flights >= 3 {
        for (count, name) in
            p.departures
                .iter()
                .zip(["午夜飞行员", "晨光领航员", "午后旅行家", "晚风飞行员"])
        {
            if *count > flights / 2 {
                return name;
            }
        }
    }
    if p.visits.len() >= 3 {
        "跨境漫游者"
    } else if flights >= 10 {
        "常旅客"
    } else {
        "初航旅人"
    }
}

pub(super) fn preview(p: &Portrait) -> View {
    view()
        .gap(px(7.))
        .child(heading(identity(p)).text_color(accent()))
        .child(
            secondary(format!(
                "起飞 {} 次 · {} 个地区",
                p.flights(),
                p.visits.len()
            ))
            .truncate(),
        )
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} 秒"),
        60..3600 => format!("{} 分钟", seconds / 60),
        _ => format!("{} 小时 {} 分", seconds / 3600, seconds % 3600 / 60),
    }
}

fn metric(title: &'static str, value: impl Fn() -> String + 'static) -> View {
    view()
        .gap(px(5.))
        .min_w(px(0.))
        .flex_1()
        .child(secondary(title))
        .child(
            label(value)
                .font_weight(FontWeight::BOLD)
                .text_size(px(19.))
                .truncate(),
        )
}

fn ticket(s: State) -> View {
    let data = s.portrait;
    let pass = view()
        .gap(px(7.))
        .w(relative(0.30))
        .child(
            row()
                .gap(px(6.))
                .child(icon(Page::Portrait.path(), 17., accent()))
                .child(secondary("飞行日志").text_color(accent())),
        )
        .child(
            heading(move || data.with(|p| identity(p)))
                .text_size(px(24.))
                .font_weight(FontWeight::BOLD),
        )
        .child(secondary(move || {
            data.with(|p| {
                if p.since.is_empty() {
                    "首次起飞后开始记录".into()
                } else {
                    format!("自 {} 起", p.since)
                }
            })
        }));
    row()
        .gap(px(18.))
        .px(px(20.))
        .py(px(13.))
        .rounded(nsh_base::theme().radius)
        .bg_linear_to_r()
        .gradient_from(tint())
        .gradient_to(surface())
        .border_1()
        .border_color(border())
        .child(pass)
        .child(
            view()
                .gap(px(4.))
                .children((0..11).map(|_| view().w(px(2.)).h(px(4.)).bg(outline()))),
        )
        .child(
            row()
                .flex_1()
                .gap(px(12.))
                .child(metric("累计起飞", move || {
                    format!("{} 次", data.with(|p| p.flights()))
                }))
                .child(metric("国家和地区", move || {
                    format!("{} 个", data.with(|p| p.visits.len()))
                }))
                .child(metric("累计飞行", move || {
                    duration(data.with(|p| p.seconds))
                }))
                .child(metric("最长单次", move || {
                    duration(data.with(|p| p.longest))
                })),
        )
}

fn meter(fraction: f32, color: AdaptiveColor) -> View {
    view()
        .flex_1()
        .h(px(7.))
        .bg(inset())
        .rounded(px(4.))
        .overflow_hidden()
        .child(
            view()
                .w(relative(fraction))
                .h_full()
                .bg(color)
                .rounded(px(4.)),
        )
}

fn destinations(s: State) -> View {
    let visits = computed(move || s.portrait.with(|p| p.visits.clone()));
    card()
        .child(
            row()
                .child(icon(Page::Proxy.path(), 18., accent()))
                .child(heading("到访足迹")),
        )
        .child(dynamic_view(move || {
            let mut places: Vec<_> = visits.get().into_iter().collect();
            places.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            let Some(&(_, top)) = places.first() else {
                return view()
                    .py(px(16.))
                    .gap(px(5.))
                    .child(label("第一枚印章还在路上"))
                    .child(secondary("概览检测到出口地区后，会在这里留下足迹。"));
            };
            view()
                .gap(px(11.))
                .children(places.into_iter().enumerate().map(|(i, (code, count))| {
                    row()
                        .gap(px(9.))
                        .child(secondary(format!("{:02}", i + 1)).w(px(24.)))
                        .child(themes::Results::country_label(&code).w(px(97.)))
                        .child(meter(
                            count as f32 / top.max(1) as f32,
                            if i == 0 { download() } else { upload() },
                        ))
                        .child(label(format!("{count} 次")).font_weight(FontWeight::SEMIBOLD))
                }))
        }))
        .child(secondary(
            "每次飞行首次识别出口，或出口地区发生变化时，记一次到访。",
        ))
}

fn departures(s: State) -> View {
    let hours = computed(move || s.portrait.with(|p| p.departures));
    card()
        .child(
            row()
                .child(icon(
                    "M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M12 6v6l4 2",
                    18.,
                    accent(),
                ))
                .child(heading("起飞时段"))
                .child(spacer())
                .child(secondary("本地时间")),
        )
        .child(dynamic_view(move || {
            let counts = hours.get();
            let max = counts.into_iter().max().unwrap_or_default().max(1);
            row().gap(px(8.)).children(
                ["凌晨 0–6", "上午 6–12", "下午 12–18", "晚上 18–24"]
                    .into_iter()
                    .zip(counts)
                    .map(|(title, n)| {
                        let peak = n == max;
                        view()
                            .flex_1()
                            .gap(px(6.))
                            .items_center()
                            .child(label(format!("{n} 次")).text_color(if peak {
                                accent()
                            } else {
                                ink()
                            }))
                            .child(
                                view()
                                    .h(px(42.))
                                    .w_full()
                                    .bg(inset())
                                    .justify_end()
                                    .rounded(px(6.))
                                    .overflow_hidden()
                                    .child(view().h(relative(n as f32 / max as f32)).bg(if peak {
                                        download()
                                    } else {
                                        upload()
                                    })),
                            )
                            .child(secondary(title))
                    }),
            )
        }))
}

fn traffic(s: State) -> View {
    let data = s.portrait;
    card()
        .child(
            row()
                .child(icon(Page::Traffic.path(), 18., accent()))
                .child(heading("累计流量")),
        )
        .child(
            label(move || data.with(|p| bytes(p.upload.saturating_add(p.download))))
                .text_size(px(26.))
                .font_weight(FontWeight::BOLD),
        )
        .child(
            row()
                .gap(px(0.))
                .h(px(9.))
                .rounded(px(5.))
                .overflow_hidden()
                .bg(inset())
                .children([false, true].map(|up| {
                    view()
                        .h_full()
                        .bg(if up { upload() } else { download() })
                        .w(move || {
                            data.with(|p| {
                                let n = if up { p.upload } else { p.download };
                                relative(n as f32 / (p.upload as f32 + p.download as f32).max(1.))
                            })
                        })
                })),
        )
        .child(
            row()
                .gap(px(6.))
                .child(dot(download()))
                .child(label(move || {
                    format!("下载  {}", data.with(|p| bytes(p.download)))
                }))
                .child(spacer())
                .child(dot(upload()))
                .child(label(move || {
                    format!("上传  {}", data.with(|p| bytes(p.upload)))
                })),
        )
}

fn switches(s: State) -> View {
    let line = |page: Page, counts: fn(&Portrait) -> &Switches| {
        row()
            .child(icon(page.path(), 17., muted()))
            .child(label(page.title()))
            .child(spacer())
            .child(
                label(move || format!("开启 {} 次", s.portrait.with(|p| counts(p).on)))
                    .text_color(good()),
            )
            .child(divider())
            .child(label(move || {
                format!("关闭 {} 次", s.portrait.with(|p| counts(p).off))
            }))
    };
    card()
        .gap(px(16.))
        .child(heading("开关记录"))
        .child(line(Page::Proxy, |p| &p.proxy))
        .child(line(Page::Tun, |p| &p.tun))
        .child(secondary("统计实际状态变化，包含启动时启用和退出时关闭。"))
}

pub(super) fn page(s: State) -> View {
    let pair = |left: View, right: View| {
        row()
            .items_stretch()
            .gap(px(14.))
            .children([left, right].map(|panel| panel.flex_1().min_w(px(0.)).justify_between()))
    };
    scrolled(
        stack()
            .child(ticket(s))
            .child(insights::charts(s))
            .child(pair(departures(s), switches(s)))
            .child(pair(destinations(s), traffic(s)))
            .child(secondary(
                "内核开始监听算一次起飞，待机不计。画像数据仅保存在本机。",
            ))
            .child(when(
                move || s.portrait.with(|p| p.unsaved),
                || {
                    secondary("画像文件无法读写，本次记录可能无法保存。请检查数据目录。")
                        .text_color(danger())
                },
            )),
    )
}
