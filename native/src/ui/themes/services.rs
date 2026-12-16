use super::{displays::scaled, *};
use crate::{
    engine::probe::{Network, Report, Request, Support, Target},
    themes::Slot,
};
use nsh_core::element::ImageSrc;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

const SHOWN: usize = 4;

fn service_icon(target: Target) -> Svg {
    use Target::*;
    let (markup, color) = match target {
        ChatGpt => (
            include_str!("../../../assets/services/openai.svg"),
            0x10a37fff,
        ),
        Claude => (
            include_str!("../../../assets/services/claude.svg"),
            0xd97757ff,
        ),
        Discord => (
            include_str!("../../../assets/services/discord.svg"),
            0x5865f2ff,
        ),
        Bilibili => (
            include_str!("../../../assets/services/bilibili.svg"),
            0xfb7299ff,
        ),
        Google => (
            include_str!("../../../assets/services/google.svg"),
            0x4285f4ff,
        ),
        GitHub => (
            include_str!("../../../assets/services/github.svg"),
            0x181717ff,
        ),
        YouTube => (
            include_str!("../../../assets/services/youtube.svg"),
            0xff0033ff,
        ),
        Gemini => (
            include_str!("../../../assets/services/gemini.svg"),
            0x8875f5ff,
        ),
        Netflix => (
            include_str!("../../../assets/services/netflix.svg"),
            0xe50914ff,
        ),
        Disney => (
            include_str!("../../../assets/services/disneyplus.svg"),
            0x008c99ff,
        ),
        Prime => (
            include_str!("../../../assets/services/primevideo.svg"),
            0x0099ffff,
        ),
        Spotify => (
            include_str!("../../../assets/services/spotify.svg"),
            0x1db954ff,
        ),
        TikTok => (
            include_str!("../../../assets/services/tiktok.svg"),
            0x000000ff,
        ),
        Exit => return icon(Page::Proxies.path(), 18., ink()),
    };
    let tint = if matches!(target, GitHub | TikTok) {
        ink()
    } else {
        palette::legible(AdaptiveColor::new(rgba(color), rgba(color)), surface(), 3.)
    };
    svg(ImageSrc::svg_markup(markup))
        .text_color(tint)
        .flex_shrink_0()
}

#[derive(Default, PartialEq, Clone)]
pub(in crate::ui) struct Results {
    id: u64,
    selection: Option<u64>,
    started: Option<Instant>,
    pending: BTreeSet<Target>,
    reports: BTreeMap<Target, Report>,
}

impl Results {
    fn due(&self) -> bool {
        self.started
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(300))
    }

    pub fn needs_check(&self) -> bool {
        // A theme may reveal another slot on resize or after a preference
        // changes, before the current batch reaches its five-minute expiry.
        self.due() || self.reports.len() + self.pending.len() < SHOWN + 1
    }

    pub(super) fn exit_node(&self) -> Option<String> {
        self.get(Target::Exit)?.node.clone()
    }

    fn get(&self, target: Target) -> Option<&Report> {
        // After returning from the proxy picker, wait for the current route
        // snapshot before showing any addresses cached for the previous one.
        if self.id == 0 {
            return None;
        }
        self.reports.get(&target)
    }

    pub fn pause(&mut self) {
        self.id = 0;
        self.pending.clear();
    }

    pub fn accept(&mut self, id: u64, target: Target, report: Report) {
        if id == self.id && self.pending.remove(&target) {
            self.reports.insert(target, report);
        }
    }

    // Only infer an address when we actually observed both connections on
    // the same outbound and all the evidence agrees. Label it as a reference.
    fn address(&self, target: Target) -> (Option<String>, Option<std::net::IpAddr>, bool) {
        let Some(report) = self.get(target) else {
            return (None, None, false);
        };
        let region = report.country.clone();
        let exact = (region.clone(), report.ip, false);
        if report.node.is_none() || matches!(report.support, Support::Failed | Support::Timeout) {
            return exact;
        }
        let mut candidate = report.ip;
        let mut country = region;
        for other in self
            .reports
            .values()
            .filter(|v| v.node == report.node && v.ip.is_some())
        {
            if (candidate.is_some() && candidate != other.ip)
                || (country.is_some() && other.country.is_some() && country != other.country)
            {
                return exact;
            }
            candidate = other.ip;
            country = country.or_else(|| other.country.clone());
        }
        (
            country,
            candidate,
            report.ip.is_none() && candidate.is_some(),
        )
    }
}

impl State {
    fn probe_unavailable(self) -> Option<&'static str> {
        if self.themes.preview.with(Option::is_some) {
            Some("主题预览")
        } else if !self.running() {
            Some("未启动")
        } else if !self.listening() {
            Some("待连接")
        } else if self.mixed_port().is_none() {
            Some("无混合端口")
        } else {
            None
        }
    }

    pub(in crate::ui) fn check_services(self, refresh: bool) {
        if self.probe_unavailable().is_some()
            || self.page.get_untracked() != Page::Overview
            || !self.open.get_untracked()
            || self.minimized.get_untracked()
        {
            return;
        }
        let Some(client) = self.client.get() else {
            return;
        };
        let Some(status) = self.status.get_untracked() else {
            return;
        };
        let Some(pid) = status.pid else { return };
        let slots = self.themes.current(|p| {
            let has = |name| {
                p.layouts.as_ref().is_some_and(|layouts| {
                    layouts
                        .at(dashboard::compact(self))
                        .iter()
                        .any(|w| dashboard::visible_slot(self, w, name))
                })
            };
            (has(Slot::Exit), has(Slot::Services))
        });
        if !slots.0 && !slots.1 {
            return;
        }
        let full = self
            .panel
            .with_untracked(|p| matches!(p, Some(Panel::Services)));
        let selection = self
            .routes
            .with_untracked(|v| v.as_ref().map(|v| v.selection));
        let mut results = self.probes.get_untracked();
        if refresh || results.selection != selection || results.due() {
            results = Results {
                selection,
                started: Some(Instant::now()),
                ..Default::default()
            };
        }
        let count = if full {
            Target::SERVICES.len()
        } else if slots.1 {
            SHOWN
        } else {
            0
        };
        let targets: Vec<_> = (slots.0 || full)
            .then_some(Target::Exit)
            .into_iter()
            .chain(Target::SERVICES.into_iter().take(count))
            .filter(|t| !results.reports.contains_key(t) && results.pending.insert(*t))
            .collect();
        if targets.is_empty() {
            if results.id == 0 && !results.reports.is_empty() {
                results.id = self.feedback.next();
                self.probes.set(results);
            }
            return;
        }
        if results.id == 0 {
            results.id = self.feedback.next();
        }
        let request = Request {
            id: results.id,
            targets,
            pid,
            revision: status.revision,
        };
        if let Err(e) = client.dispatch(Action::Probe(request), None) {
            self.error(e.to_string());
            return;
        }
        self.probes.set(results);
    }

    fn open_services(self) {
        self.panel.set(Some(Panel::Services));
        self.check_services(false);
    }
}

fn flag(country: &str) -> String {
    country
        .bytes()
        .filter(u8::is_ascii_uppercase)
        .map(|b| char::from_u32(0x1f1e6 + u32::from(b - b'A')).unwrap())
        .collect()
}

fn place(code: &str) -> &str {
    match code {
        "US" => "美国",
        "CN" => "中国",
        "HK" => "香港",
        "MO" => "澳门",
        "TW" => "台湾",
        "JP" => "日本",
        "SG" => "新加坡",
        "DE" => "德国",
        "KR" => "韩国",
        "CA" => "加拿大",
        "GB" => "英国",
        "AU" => "澳大利亚",
        "FR" => "法国",
        "NL" => "荷兰",
        "CH" => "瑞士",
        "IN" => "印度",
        "RU" => "俄罗斯",
        "MY" => "马来西亚",
        "BR" => "巴西",
        "SE" => "瑞典",
        "TH" => "泰国",
        "TR" => "土耳其",
        "ID" => "印尼",
        "VN" => "越南",
        "PH" => "菲律宾",
        "IT" => "意大利",
        "ES" => "西班牙",
        "FI" => "芬兰",
        "AE" => "阿联酋",
        other => other,
    }
}

fn attributes(r: &Report) -> String {
    let mut parts = Vec::new();
    if let Some(code) = &r.country {
        parts.push(format!("{} {}", flag(code), place(code)));
    }
    if let Some(kind) = r.network {
        parts.push(
            match kind {
                Network::Business => "商业网络",
                Network::Hosting => "机房网络",
                Network::Residential => "住宅网络",
                Network::Mobile => "移动网络",
            }
            .to_owned(),
        );
    }
    if let Some(score) = r.score {
        let level = match score {
            80.. => "良好",
            50.. => "一般",
            _ => "有风险",
        };
        parts.push(format!("{level} {score}"));
    }
    if parts.is_empty() {
        "出口属性未知".into()
    } else {
        parts.join(" · ")
    }
}

fn exit_info(s: State) -> (String, String) {
    if let Some(reason) = s.probe_unavailable() {
        return (reason.to_owned(), "查看代理组".into());
    }
    s.probes.with(|v| {
        if let Some(r) = v.get(Target::Exit) {
            if let Some(ip) = r.ip {
                return (attributes(r), ip.to_string());
            }
            return ("出口查询失败".into(), "查看代理组".into());
        }
        let status = if v.pending.contains(&Target::Exit) {
            "正在查询出口…"
        } else {
            "等待检测"
        };
        (status.into(), "查看代理组".into())
    })
}

pub(super) fn exit(s: State) -> View {
    let info = computed(move || exit_info(s));
    control("查看全部节点", move || s.goto(Page::Proxies))
        .tooltip(hint(move || {
            info.with(|(name, ip)| {
                format!("{name} · {ip}\nIP 质量按网络类型与风险标记估算，满分 100。点击查看代理组")
            })
        }))
        .h(|| scaled(0.041, 42., 62.))
        .flex_row()
        .items_center()
        .gap(px(6.))
        .hover(|v| v.bg(surface().map(|c| c.alpha(0.56))))
        .child(
            view()
                .min_w(px(0.))
                .flex_1()
                .gap(px(2.))
                .child(
                    heading(move || info.with(|v| v.0.clone()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(|| scaled(0.0145, 14., 22.))
                        .truncate(),
                )
                .child(
                    secondary(move || info.with(|v| v.1.clone()))
                        .text_size(|| scaled(0.012, 12., 18.))
                        .truncate(),
                ),
        )
        .child(icon("M4 7h16l-4-4M20 17H4l4 4", 19., ink()))
}

#[derive(PartialEq, Clone)]
struct Row {
    status: &'static str,
    region: String,
    ip: String,
    node: String,
    tone: Option<Support>,
}

impl Row {
    fn read(s: State, target: Target) -> Self {
        let empty = s.probe_unavailable();
        s.probes.with(|results| {
            let report = results.get(target).filter(|_| empty.is_none());
            let tone = report.map(|r| r.support);
            let status = match tone {
                Some(Support::Available) => "可用",
                Some(Support::Reachable) => "可达",
                Some(Support::Restricted) => "受限",
                Some(Support::Unsupported) => "地区受限",
                Some(Support::Timeout) => "超时",
                Some(Support::Failed) => "失败",
                None => empty.unwrap_or(if results.pending.contains(&target) {
                    "检测中"
                } else {
                    "待检测"
                }),
            };
            let (country, ip, inferred) = if report.is_some() {
                results.address(target)
            } else {
                (None, None, false)
            };
            let region = country
                .as_ref()
                .map_or_else(String::new, |c| format!("{} {}", flag(c), place(c)));
            let ip = match ip {
                Some(addr) if inferred => format!("≈ {addr}"),
                Some(addr) => addr.to_string(),
                None if matches!(
                    tone,
                    Some(
                        Support::Reachable
                            | Support::Available
                            | Support::Restricted
                            | Support::Unsupported
                    )
                ) =>
                {
                    "未返回 IP".into()
                }
                None => "—".into(),
            };
            Self {
                status,
                tone,
                region,
                ip,
                node: report.and_then(|v| v.node.clone()).unwrap_or_default(),
            }
        })
    }

    fn color(&self) -> AdaptiveColor {
        match self.tone {
            Some(Support::Available | Support::Reachable) => good(),
            Some(Support::Timeout) => accent(),
            Some(_) => danger(),
            None => muted(),
        }
    }

    fn caption(&self) -> String {
        let value = if self.ip == "未返回 IP" && !self.node.is_empty() {
            &self.node
        } else {
            &self.ip
        };
        if self.region.is_empty() {
            return value.clone();
        }
        let flag = self.region.split_once(' ').map_or("", |v| v.0);
        format!("{flag}  {value}")
    }
}

fn tile(s: State, target: Target) -> View {
    let data = computed(move || Row::read(s, target));
    let name = target.name();
    control(format!("查看 {name} 服务状态"), move || {
        s.open_services()
    })
    .tooltip(hint(move || {
        data.with(|v| format!("{name} · {}\n{} {}  {}", v.status, v.region, v.ip, v.node))
    }))
    .min_w(px(0.))
    .flex_1()
    .justify_center()
    .px(|| scaled(0.01, 8., 16.))
    .gap(|| scaled(0.005, 4., 8.))
    .min_h(px(48.))
    .bg(surface())
    .hover(|v| v.bg(hover()))
    .child(
        row()
            .gap(px(5.))
            .child(service_icon(target).size(|| scaled(0.016, 17., 24.)))
            .child(
                heading(name)
                    .text_size(|| scaled(0.0125, 13., 19.))
                    .min_w(px(0.))
                    .flex_1()
                    .truncate(),
            )
            .child(
                label(move || data.with(|v| v.status))
                    .text_color(move || data.with(Row::color))
                    .transition_colors()
                    .text_size(|| scaled(0.011, 11., 16.)),
            ),
    )
    .child(
        secondary(move || data.with(Row::caption))
            .text_size(|| scaled(0.0115, 12., 17.))
            .truncate(),
    )
}

fn cannot_refresh(s: State) -> bool {
    s.probe_unavailable().is_some() || s.probes.with(|v| !v.pending.is_empty())
}

pub(super) fn card(s: State) -> View {
    let mut block = view().flex_grow(1.).gap(|| scaled(0.007, 7., 12.)).child(
        row()
            .gap(px(6.))
            .child(heading("服务状态").text_size(|| scaled(0.014, 14., 21.)))
            .child(spacer())
            .child(
                icon_button("重新检测服务", REFRESH_ICON, muted(), move || {
                    s.check_services(true)
                })
                .disabled(move || cannot_refresh(s)),
            )
            .child(
                control("查看全部服务", move || s.open_services())
                    .flex_row()
                    .items_center()
                    .gap(px(3.))
                    .h(px(28.))
                    .hover(|v| v.bg(hover()))
                    .child(label("全部").text_color(accent()))
                    .child(icon("M9 5l7 7-7 7", 14., accent())),
            ),
    );
    for pair in Target::SERVICES[..SHOWN].chunks(2) {
        block = block.child(
            row()
                .items_stretch()
                .flex_grow(1.)
                .gap(|| scaled(0.007, 7., 12.))
                .children(pair.iter().map(|&target| tile(s, target))),
        );
    }
    block
}

pub(in crate::ui) fn service_panel(s: State) -> View {
    let mut list = view().w_full().gap(px(4.));
    for target in Target::SERVICES {
        let data = computed(move || Row::read(s, target));
        list = list.child(
            row()
                .h(px(39.))
                .px(px(9.))
                .gap(px(6.))
                .rounded(px(8.))
                .hover(|v| v.bg(surface()))
                .child(service_icon(target).size(px(18.)))
                .child(heading(target.name()).text_size(px(14.)).w(px(96.)))
                .child(
                    label(move || data.with(|v| v.status))
                        .w(px(70.))
                        .text_color(move || data.with(Row::color))
                        .transition_colors(),
                )
                .child(
                    label(move || data.with(|v| v.region.clone()))
                        .w(px(98.))
                        .truncate(),
                )
                .child(
                    label(move || data.with(|v| v.ip.clone()))
                        .flex_1()
                        .min_w(px(0.))
                        .truncate(),
                )
                .child(
                    secondary(move || data.with(|v| v.node.clone()))
                        .w(px(116.))
                        .truncate(),
                )
                .tooltip(hint(move || {
                    data.with(|v| format!("{}  {}  {}  {}", target.name(), v.region, v.ip, v.node))
                })),
        );
    }
    forms::content(
        s,
        "服务状态",
        button("重新检测全部", move || s.check_services(true)).disabled(move || cannot_refresh(s)),
        view()
            .flex_1()
            .min_h(px(0.))
            .gap(px(10.))
            .child(secondary(move || {
                let (name, ip) = exit_info(s);
                if ip.parse::<std::net::IpAddr>().is_ok() {
                    format!("出口 IP   {ip}     {name}")
                } else {
                    name
                }
            }))
            .child(
                row()
                    .gap(px(6.))
                    .px(px(9.))
                    .h(px(24.))
                    .child(secondary("服务").w(px(120.)))
                    .child(secondary("状态").w(px(70.)))
                    .child(secondary("地区").w(px(98.)))
                    .child(secondary("出口 IP").flex_1())
                    .child(secondary("实际节点").w(px(116.))),
            )
            .child(scrolled(list))
            .child(
                secondary(
                    "可达仅表示公开页面可以访问。≈ 表示同节点的参考 IP，各服务的实际出口可能不同。",
                )
                .text_size(px(12.)),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_addresses_are_scoped_to_route_country_and_generation() {
        use Target::*;
        let known = "203.0.113.1".parse().unwrap();
        let mut results = Results {
            id: 5,
            pending: [Exit, ChatGpt, Claude, Discord, Google].into(),
            ..Default::default()
        };
        let mut report = Report {
            support: Support::Reachable,
            node: Some("Tokyo".into()),
            ..Default::default()
        };
        results.accept(4, Exit, report.clone());
        assert!(results.pending.contains(&Exit));
        results.accept(5, ChatGpt, report.clone());
        results.accept(
            5,
            Google,
            Report {
                node: Some("Osaka".into()),
                ..report.clone()
            },
        );
        results.accept(
            5,
            Discord,
            Report {
                country: Some("CA".into()),
                ..report.clone()
            },
        );
        report.country = Some("JP".into());
        report.ip = Some(known);
        results.accept(5, Exit, report.clone());
        assert_eq!(
            results.address(ChatGpt),
            (Some("JP".into()), Some(known), true)
        );
        assert_eq!(results.address(Discord), (Some("CA".into()), None, false));
        assert_eq!(results.address(Google), (None, None, false));
        report.ip = Some("192.0.2.2".parse().unwrap());
        results.accept(5, Claude, report.clone());
        assert_eq!(results.address(ChatGpt), (None, None, false));
        assert_eq!(
            results.address(Claude),
            (report.country.clone(), report.ip, false)
        );
        assert_eq!(
            results.address(Exit),
            (report.country.clone(), Some(known), false)
        );
        results.pause();
        assert_eq!(results.address(Exit), (None, None, false));
        assert_eq!(results.exit_node(), None);
        assert_eq!(flag("JP"), "🇯🇵");
    }
}
