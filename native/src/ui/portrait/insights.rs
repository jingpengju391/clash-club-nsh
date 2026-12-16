use super::*;
use crate::engine::usage::insights::{Insights, Period};
use chrono::{Datelike, NaiveDate};

fn split(data: &Period, month: Signal<bool>) -> View {
    let total = data.routes.iter().sum::<u64>();
    let colors = [download(), good(), danger()];
    let mut amount = row().gap(px(5.)).child(
        label(if total == 0 {
            "暂无记录".into()
        } else {
            bytes(total)
        })
        .text_size(px(21.))
        .font_weight(FontWeight::BOLD)
        .truncate(),
    );
    if data.previous > 0 && total > 0 {
        let last = if month.get() { "上月" } else { "昨日" };
        let change = (total as f64 / data.previous as f64 - 1.) * 100.;
        amount = amount
            .child(spacer())
            .child(secondary(format!("较{last} {change:+.0}%")).truncate());
    }
    card()
        .w(relative(0.35))
        .min_w(px(246.))
        .gap(px(7.))
        .child(
            row()
                .gap(px(4.))
                .child(heading("流量分布"))
                .child(spacer())
                .children([("今日", false), ("本月", true)].map(|(name, value)| {
                    chip(name, move || month.get() == value, move || month.set(value))
                })),
        )
        .child(amount)
        .child(
            row()
                .gap(px(0.))
                .h(px(8.))
                .rounded(px(4.))
                .overflow_hidden()
                .bg(inset())
                .children(data.routes.into_iter().zip(colors).map(|(v, c)| {
                    view()
                        .h_full()
                        .w(relative(v as f32 / total.max(1) as f32))
                        .bg(c)
                })),
        )
        .children(
            ["代理", "直连", "拒绝"]
                .into_iter()
                .enumerate()
                .map(|(i, title)| {
                    let n = data.routes[i];
                    row()
                        .gap(px(7.))
                        .px(px(9.))
                        .h(px(27.))
                        .rounded(px(6.))
                        .bg(inset())
                        .child(dot(colors[i]))
                        .child(label(title))
                        .child(spacer())
                        .child(label(if n == 0 { "—".into() } else { bytes(n) }))
                }),
        )
}

fn shade(level: usize) -> AdaptiveColor {
    if level == 0 {
        border()
    } else {
        good().map(|c| c.alpha(level as f32 * 0.25))
    }
}

fn heatmap(info: &Insights) -> View {
    let year = info.year;
    let offset = NaiveDate::from_ymd_opt(year, 1, 1)
        .unwrap()
        .weekday()
        .num_days_from_monday() as usize;
    let weeks = (offset + info.days.len()).div_ceil(7);
    let peak = info.days.iter().copied().max().unwrap_or(0).max(1);
    let active = info.days.iter().filter(|v| **v > 0).count();
    let total = info.days.iter().sum();
    let levels: Vec<_> = info
        .days
        .iter()
        .map(|&n| ((n as f64 / peak as f64).sqrt() * 4.).ceil() as usize)
        .collect();
    let dimensions = signal((0f32, 0f32));
    let tones = [0, 1, 2, 3, 4].map(shade);
    let grid = view()
        .flex_1()
        .min_h(px(78.))
        .on_layout(move |bounds: &Bounds<Points>| {
            dimensions.set((bounds.size.width.0, bounds.size.height.0))
        })
        .child(
            nsh_core::element::canvas(move || {
                let (w, h) = dimensions.get();
                let dx = w / weeks as f32;
                let dy = h / 7.;
                let side = (dx.min(dy) * 0.82).max(0.);
                let colors = tones.map(resolved);
                let mut painter = Painter::new();
                for (i, &level) in levels.iter().enumerate() {
                    let pos = i + offset;
                    let x = dx * (pos / 7) as f32 + (dx - side) * 0.5;
                    let y = dy * (pos % 7) as f32 + (dy - side) * 0.5;
                    painter = painter
                        .fill_color(colors[level])
                        .begin_path()
                        .round_rect(
                            Bounds::new(point(px(x), px(y)), size(px(side), px(side))),
                            px(side * 0.23),
                        )
                        .fill();
                }
                painter
            })
            .size_full(),
        );
    card()
        .flex_1()
        .min_w(px(0.))
        .gap(px(8.))
        .child(
            row()
                .h(px(32.))
                .child(heading("活跃热力图"))
                .child(spacer())
                .child(
                    label(if total > 0 {
                        bytes(total)
                    } else {
                        "暂无记录".into()
                    })
                    .font_weight(FontWeight::SEMIBOLD),
                ),
        )
        .child(
            row().gap(px(0.)).pl(px(25.)).children(
                (1..=12).map(|m| secondary(format!("{m}月")).text_size(px(10.)).flex_1()),
            ),
        )
        .child(
            row()
                .items_stretch()
                .flex_1()
                .gap(px(0.))
                .child(
                    view().w(px(25.)).justify_between().children(
                        ["一", "三", "五", "日"].map(|v| secondary(v).text_size(px(10.))),
                    ),
                )
                .child(grid),
        )
        .child(
            row()
                .gap(px(4.))
                .child(dot(good()))
                .child(secondary(format!("{year} 年活跃 {active} 天")))
                .child(spacer())
                .child(secondary("少"))
                .children(tones.map(|c| view().size(px(9.)).rounded(px(2.)).bg(c)))
                .child(secondary("多")),
        )
}

fn ranking(title: &'static str, items: &[(String, u64)], month: bool) -> View {
    let mut panel = card().min_w(px(0.)).flex_1().gap(px(8.)).child(
        row()
            .child(heading(title))
            .child(spacer())
            .child(secondary(if month { "本月" } else { "今日" })),
    );
    let Some((_, peak)) = items.first() else {
        return panel.child(
            view()
                .py(px(16.))
                .items_center()
                .child(secondary("暂无流量记录")),
        );
    };
    for (i, (name, n)) in items.iter().enumerate() {
        let color = if i == 0 { download() } else { muted() };
        panel = panel.child(
            row()
                .gap(px(7.))
                .child(
                    secondary(format!("{:02}", i + 1))
                        .w(px(20.))
                        .text_color(color),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(5.))
                        .child(
                            row()
                                .child(label(name.clone()).min_w(px(0.)).flex_1().truncate())
                                .child(secondary(bytes(*n)).flex_shrink_0()),
                        )
                        .child(
                            view().h(px(4.)).bg(inset()).rounded(px(2.)).child(
                                view()
                                    .h_full()
                                    .bg(color)
                                    .rounded(px(2.))
                                    .w(relative(*n as f32 / (*peak).max(1) as f32)),
                            ),
                        ),
                ),
        );
    }
    panel
}

pub(super) fn charts(s: State) -> View {
    let month = signal(false);
    dynamic_view(move || {
        let Some(data) = s.insights.get() else {
            return card()
                .child(secondary("无法读取流量记录，请检查本地流量数据库。").text_color(danger()));
        };
        if data.days.is_empty() {
            return view();
        }
        let period = if month.get() {
            &data.month
        } else {
            &data.today
        };
        let recording = s
            .config()
            .is_some_and(|c| c.app["enableTrafficLogger"] == true);
        view()
            .gap(px(14.))
            .flex_shrink_0()
            .child(
                row()
                    .items_stretch()
                    .gap(px(14.))
                    .child(split(period, month))
                    .child(heatmap(&data)),
            )
            .child(
                row()
                    .items_stretch()
                    .gap(px(14.))
                    .child(ranking("域名排行", &period.domains, month.get()))
                    .child(ranking("节点排行", &period.nodes, month.get())),
            )
            .child(secondary(if recording {
                "按本地时间汇总已采样连接的上传和下载量。短连接可能漏记，未记录到流量时显示 —。"
            } else {
                "流量记录已关闭，仅展示已有统计。可在设置中开启流量记录。"
            }))
    })
}
