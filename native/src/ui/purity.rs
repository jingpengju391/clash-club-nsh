use super::*;
use crate::engine::probe::purity::{Measurement, Source, Update, eligible};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

pub(super) const SHIELD: &str = "M12 3 4 6v6c0 5 5 8 8 10 3-2 8-5 8-10V6zM8 12l3 3 5-6";
const TTL: Duration = Duration::from_secs(1800);

#[derive(Clone)]
struct Entry {
    at: Instant,
    result: Result<Box<Measurement>, String>,
}

#[derive(Default, Clone)]
struct Cache {
    entries: HashMap<String, Entry>,
    pending: HashSet<String>,
    total: usize,
}

impl Cache {
    fn score(&self, name: &str) -> Option<u8> {
        let entry = self.entries.get(name)?;
        if entry.at.elapsed() >= TTL {
            return None;
        }
        entry.result.as_ref().ok()?.score
    }

    fn arrange(&self, nodes: &mut Vec<String>, filter: bool, sort: bool) {
        if filter {
            nodes.retain(|name| self.score(name).is_some_and(|score| score >= 76));
        }
        if sort {
            nodes.sort_by_cached_key(|name| std::cmp::Reverse(self.score(name)));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    cache: Signal<Cache>,
    source: Stored<Option<Source>>,
    pub filter: Signal<bool>,
}

impl Controls {
    pub fn new() -> Self {
        let cache = state::live(Cache::default());
        let timer = nsh_core::element::set_interval(Duration::from_secs(60), move || {
            if cache
                .with_untracked(|data| data.entries.values().any(|entry| entry.at.elapsed() >= TTL))
            {
                cache.update(|data| data.entries.retain(|_, entry| entry.at.elapsed() < TTL));
            }
        });
        cleanup(move || timer.cancel());
        Self {
            cache,
            source: stored(None),
            filter: signal(false),
        }
    }

    pub fn reset(self) {
        self.cache.set(Cache::default());
        self.filter.set(false);
    }

    pub fn receive(self, update: Update) {
        match update {
            Update::Started(names) => self.cache.update(|cache| {
                cache.total = names.len();
                cache.pending = names.into_iter().collect();
            }),
            Update::Measured(name, result) => self.cache.update(|cache| {
                if cache.pending.remove(&name) {
                    cache.entries.insert(
                        name,
                        Entry {
                            at: Instant::now(),
                            result,
                        },
                    );
                }
            }),
            Update::Done => self.cache.update(|cache| cache.pending.clear()),
            Update::Reset => self.reset(),
        }
    }

    pub fn arrange(self, nodes: &mut Vec<String>, order: &str) {
        let filter = self.filter.get();
        if filter || order == "purity" {
            self.cache
                .with(|data| data.arrange(nodes, filter, order == "purity"));
        }
    }

    fn busy(self) -> bool {
        self.cache.with(|data| !data.pending.is_empty())
    }
}

pub(super) fn toolbar(s: State) -> View {
    control("节点纯净度", move || {
        if s.purity.busy() {
            s.send(Action::CancelPurity);
        } else {
            s.panel.set(Some(Panel::Purity(None)));
        }
    })
    .flex_row()
    .items_center()
    .gap(px(4.))
    .px(px(6.))
    .h(px(28.))
    .rounded(px(7.))
    .hover(|hovered| hovered.bg(hover()))
    .child(icon(SHIELD, 15., accent()))
    .child(
        secondary(move || {
            s.purity.cache.with(|data| {
                if data.pending.is_empty() {
                    "纯净度".to_owned()
                } else {
                    format!("停止 {}/{}", data.total - data.pending.len(), data.total)
                }
            })
        })
        .text_color(accent()),
    )
}

pub(super) fn badge(
    s: State,
    group: &str,
    name: String,
    bottom: f32,
    solid: impl Fn() -> bool + Copy + 'static,
) -> View {
    let node = name.clone();
    let status = computed(move || {
        s.purity.cache.with(|cache| {
            let measured = cache.entries.get(&node);
            let estimated = measured
                .is_some_and(|entry| entry.result.as_ref().is_ok_and(|report| report.estimated()));
            (
                cache.pending.contains(&node),
                measured.is_some(),
                cache.score(&node),
                estimated,
            )
        })
    });
    let color = move || {
        if solid() {
            return on_primary();
        }
        match status.get().2 {
            Some(76..) => good(),
            Some(51..) => accent(),
            Some(_) => danger(),
            None => muted(),
        }
    };
    control(format!("纯净度 {group} · {name}"), move || {
        if status.get().1 {
            s.panel.set(Some(Panel::PurityReport(name.clone())));
        } else if let Some(source) = s.purity.source.get() {
            s.send(Action::Purity(vec![name.clone()], source));
        } else {
            s.panel.set(Some(Panel::Purity(Some(name.clone()))));
        }
    })
    .disabled(move || !status.get().1 && s.purity.busy())
    .absolute()
    .bottom(px(bottom))
    .right(px(65.))
    .h(px(27.))
    .px(px(3.))
    .flex_row()
    .gap(px(2.))
    .items_center()
    .rounded(px(6.))
    .hover(|hovered| hovered.border_color(selected_edge()))
    .child(icon(SHIELD, 13., color))
    .child(
        secondary(move || match status.get() {
            (true, ..) => "…".to_owned(),
            (_, _, Some(score), true) => format!("≈{score}"),
            (_, _, Some(score), false) => score.to_string(),
            (_, true, ..) => "未知".to_owned(),
            _ => "检测".to_owned(),
        })
        .text_size(px(11.5))
        .text_color(color),
    )
}

fn targets(s: State, single: &Option<String>) -> Vec<String> {
    s.groups.with_untracked(|model| {
        model
            .proxies
            .keys()
            .filter(|name| {
                single.as_ref().is_none_or(|target| target == *name) && eligible(model, name)
            })
            .cloned()
            .collect()
    })
}

pub(super) fn setup(s: State, single: Option<String>) -> View {
    let saved = s.purity.source.get().unwrap_or_default();
    let endpoint = signal(saved.endpoint);
    let key = signal(saved.key);
    let previous = stored(endpoint.get_untracked());
    effect(move || {
        if endpoint.with(|value| previous.with(|url| url != value)) {
            previous.replace(endpoint.get_untracked());
            key.set(String::new());
        }
    });
    let scope = single.clone().unwrap_or_else(|| {
        format!(
            "全部 {} 个节点（含隐藏组，不含直连和代理组）",
            targets(s, &single).len()
        )
    });
    let configure = move || {
        let source = Source {
            endpoint: endpoint.get_untracked().trim().to_owned(),
            key: key.get_untracked().trim().to_owned(),
        };
        if let Err(error) = source.validate() {
            s.error(error.to_string());
            return None;
        }
        if s.purity.source.replace(Some(source.clone())).as_ref() != Some(&source) {
            s.purity.reset();
        }
        Some(source)
    };
    let start = primary_button(
        if single.is_some() {
            "开始检测"
        } else {
            "检测全部"
        },
        move || {
            let Some(source) = configure() else { return };
            let mut names = targets(s, &single);
            if names.is_empty() {
                s.error("没有可检测的节点，请先启动内核并刷新代理组".into());
                return;
            }
            if single.is_none() {
                s.purity
                    .cache
                    .with_untracked(|data| names.retain(|name| data.score(name).is_none()));
            }
            s.close();
            if names.is_empty() {
                s.notify("全部节点已有近期结果，可点击分数重新检测");
            } else {
                s.send(Action::Purity(names, source));
            }
        },
    )
    .disabled(move || s.purity.busy() || !s.running());
    let actions = row()
        .child(button("仅保存设置", move || {
            if configure().is_some() {
                s.close();
                s.notify("检测设置已保存至本次运行结束");
            }
        }))
        .child(start);
    forms::content(s, "节点纯净度", actions, scrolled(stack()
        .child(card()
            .child(label(scope).truncate())
            .child(secondary("通过指定节点访问 IPPure 和 ipapi.is，服务商会看到出口 IP。不会切换当前节点。"))
            .child(secondary("纯净度 = 100 − 风险分，越高越好。无实测风险分时标注估算，仅供参考。"))
            .child(row().child(secondary("批量检测跳过 30 分钟内已评分的节点。").flex_1())
                .child(button("清除缓存", move || { s.purity.reset(); s.notify("缓存已清除"); }))))
        .child(card()
            .child(field("自定义信誉接口（可选）", "https://example.com/check?ip={ip}", endpoint, false))
            .child(field("API Key（可选）", "使用 Key 请求头，仅在本次运行中保留", key, true))
            .child(secondary("留空使用免费检测。填写后，应用将另行通过系统网络向此接口发送出口 IP 和密钥，请仅使用可信地址。"))
            .child(button("填入 AbuseIPDB 接口", move || {
                endpoint.set("https://api.abuseipdb.com/api/v2/check?ipAddress={ip}&maxAgeInDays=90".into());
                key.set(String::new());
            }))
        )))
}

fn flag(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "是",
        Some(false) => "否",
        None => "未知",
    }
}

fn details(report: &Measurement) -> View {
    let exit = &report.exit;
    let location = [&exit.country, &exit.region, &exit.city]
        .into_iter()
        .filter_map(|part| part.as_deref())
        .collect::<Vec<_>>()
        .join(" · ");
    let score = report.score.map_or_else(
        || "暂无评分".to_owned(),
        |score| {
            format!(
                "纯净度 {score} / 100   ·   风险 {}",
                themes::exit_risk(100 - score).0
            )
        },
    );
    let mut body = card().child(heading(score)).child(secondary(format!(
        "评分来源：{}  ·  仅供参考",
        report.source
    )));
    if let Some(warning) = report.warning {
        body = body.child(secondary(warning).text_color(danger()));
    }
    for (title, value) in [
        (
            "出口 IP",
            exit.ip.map(|ip| ip.to_string()).unwrap_or_default(),
        ),
        ("归属地", location),
        (
            "网络类型",
            exit.network
                .map(themes::network_name)
                .unwrap_or("未知")
                .to_owned(),
        ),
        (
            "运营商 / ASN 组织",
            report.operator.clone().unwrap_or_default(),
        ),
        (
            "代理识别",
            format!(
                "VPN：{}   代理：{}   Tor：{}",
                flag(report.vpn),
                flag(report.proxy),
                flag(report.tor)
            ),
        ),
        ("滥用标记", flag(report.abuse).to_owned()),
        ("黑名单标记", flag(report.listed).to_owned()),
        (
            "举报次数",
            report
                .reports
                .map(|count| count.to_string())
                .unwrap_or_default(),
        ),
    ] {
        body = body.child(
            row().child(secondary(title).w(px(125.))).child(
                label(if value.is_empty() {
                    "未知".to_owned()
                } else {
                    value
                })
                .flex_1(),
            ),
        );
    }
    body
}

pub(super) fn report(s: State, name: String) -> View {
    let node = name.clone();
    let result = s
        .purity
        .cache
        .with_untracked(|data| data.entries.get(&name).cloned());
    let body = match result {
        Some(entry) => match entry.result {
            Ok(report) => details(&report).child(secondary(format!(
                "检测于 {} 分钟前",
                entry.at.elapsed().as_secs() / 60
            ))),
            Err(error) => card().child(label("检测失败")).child(secondary(error)),
        },
        None => card().child(secondary("检测结果已过期")),
    };
    forms::content(
        s,
        "纯净度报告",
        primary_button("重新检测", move || {
            s.close();
            s.send(Action::Purity(
                vec![node.clone()],
                s.purity.source.get().unwrap_or_default(),
            ));
        })
        .disabled(move || s.purity.busy() || !s.running()),
        scrolled(stack().child(label(name).truncate()).child(body)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::probe::{Report, Risk};

    #[test]
    fn purity_sort_keeps_zero_above_unknown_and_expires_old_scores() {
        let mut cache = Cache::default();
        for (name, risk) in [("zero", 100), ("high", 24), ("low", 25), ("old", 0)] {
            let exit = Report {
                risk: Some(Risk::IpPure(risk)),
                ..Report::default()
            };
            let mut at = Instant::now();
            if name == "old" {
                at -= TTL;
            }
            cache.entries.insert(
                name.into(),
                Entry {
                    at,
                    result: Ok(Box::new(Measurement::from_exit(exit, &json!({})))),
                },
            );
        }
        let mut nodes = vec!["zero", "old", "unknown", "low", "high"]
            .into_iter()
            .map(String::from)
            .collect();
        cache.arrange(&mut nodes, false, true);
        assert_eq!(nodes, ["high", "low", "zero", "old", "unknown"]);
        cache.arrange(&mut nodes, true, false);
        assert_eq!(nodes, ["high"]);
    }
}
