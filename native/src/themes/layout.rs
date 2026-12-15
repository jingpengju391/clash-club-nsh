use super::{Plot, valid_label};
use crate::engine::events::Page;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Responsive<T> {
    pub wide: T,
    pub compact: T,
}

impl<T> Responsive<T> {
    pub fn at(&self, compact: bool) -> &T {
        if compact { &self.compact } else { &self.wide }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    #[serde(default)]
    pub top: Vec<Widget>,
    pub body: Widget,
    #[serde(default)]
    pub pages: BTreeMap<Page, Widget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeField {
    State,
    Name,
    Protocol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeRow {
    pub columns: u8,
    pub fields: [NodeField; 3],
    #[serde(default)]
    pub solid: bool,
}

impl NodeRow {
    pub(super) fn validate(self) -> Result<()> {
        ensure!((1..=5).contains(&self.columns), "节点列数范围 1–5");
        let [a, b, c] = self.fields;
        ensure!(
            a != b && a != c && b != c,
            "节点行需要 state、name、protocol 各一个"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Ink,
    Muted,
    Accent,
    Download,
    Upload,
    Canvas,
    Surface,
    Inset,
    Tint,
    Primary,
    OnPrimary,
    Rail,
    OnRail,
    RailMuted,
    RailAccent,
    Border,
    Good,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reading {
    Download,
    Upload,
    Connections,
    Memory,
    Status,
    Mode,
    Profile,
    Core,
    DownloadTotal,
    UploadTotal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Condition {
    Running,
    Configured,
    Dark,
    SystemProxy,
    Tun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    Brand,
    Modes,
    Power,
    Subscription,
    Switches,
    Status,
    Title,
    Commands,
    Pin,
    Sidebar,
    Profile,
    Traffic,
    Controls,
    Check,
    Restart,
    Reload,
    Engine,
    Segments,
    Network,
    CurrentRoute,
    Routes,
    Quota,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Artwork {
    Sunset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Counter {
    Download,
    Upload,
    Connections,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Nav {
    Tab,
    Pill,
    Icon,
    Tile,
    Button,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoxStyle {
    pub bg: Option<Tone>,
    pub border: Option<Tone>,
    pub radius: Option<u8>,
    pub padding: Option<u8>,
    pub gap: Option<u8>,
    pub width: Option<u16>,
    #[serde(rename = "widthPercent")]
    pub width_percent: Option<u8>,
    pub height: Option<u16>,
    pub grow: bool,
    pub align: Option<Align>,
    pub justify: Option<Justify>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Widget {
    Row {
        style: BoxStyle,
        children: Vec<Widget>,
    },
    Stack {
        style: BoxStyle,
        children: Vec<Widget>,
    },
    Card {
        style: BoxStyle,
        children: Vec<Widget>,
    },
    Banner {
        artwork: Artwork,
        content: Box<Widget>,
    },
    Text {
        text: String,
        tone: Tone,
        size: u8,
        bold: bool,
    },
    Value {
        key: Reading,
        tone: Tone,
        size: u8,
        bold: bool,
    },
    Metric {
        key: Reading,
    },
    Counter {
        key: Counter,
    },
    Chart {
        style: Option<Plot>,
        height: u16,
        #[serde(default)]
        stretch: bool,
    },
    Link {
        page: Page,
        style: Nav,
    },
    Slot {
        name: Slot,
    },
    When {
        condition: Condition,
        yes: Box<Widget>,
        no: Box<Widget>,
    },
    Spacer,
    Page,
}

impl Widget {
    pub(crate) fn needs_routes(&self) -> bool {
        match self {
            Self::Slot {
                name: Slot::Routes | Slot::CurrentRoute,
            } => true,
            Self::Row { children, .. }
            | Self::Stack { children, .. }
            | Self::Card { children, .. } => children.iter().any(Self::needs_routes),
            Self::Banner { content, .. } => content.needs_routes(),
            Self::When { yes, no, .. } => yes.needs_routes() || no.needs_routes(),
            _ => false,
        }
    }
}

#[derive(Default)]
struct Check {
    dashboard: bool,
    banner: bool,
    nodes: usize,
    charts: usize,
    pages: usize,
    slots: HashSet<Slot>,
}

impl Check {
    fn widget(&mut self, widget: &Widget, depth: usize) -> Result<()> {
        self.nodes += 1;
        ensure!(depth <= 8 && self.nodes <= 96, "布局最多 8 层、96 个组件");
        match widget {
            Widget::Banner { content, .. } => {
                ensure!(self.dashboard && !self.banner, "仅概览可使用一个横幅");
                self.banner = true;
                self.widget(content, depth + 1)?;
            }
            Widget::Row { children, style }
            | Widget::Stack { children, style }
            | Widget::Card { children, style } => {
                ensure!(
                    !children.is_empty() && children.len() <= 24,
                    "每个容器需要 1–24 个子组件"
                );
                ensure!(
                    style
                        .width_percent
                        .is_none_or(|n| (1..=100).contains(&n) && style.width.is_none()),
                    "相对宽度范围 1–100，不能同时设置固定宽度"
                );
                ensure!(
                    style.padding.unwrap_or_default() <= 64
                        && style.gap.unwrap_or_default() <= 64
                        && style.radius.unwrap_or_default() <= 64
                        && style.width.is_none_or(|n| (1..=640).contains(&n))
                        && style.height.is_none_or(|n| (1..=480).contains(&n)),
                    "间距与圆角最多 64，固定宽度 1–640，高度 1–480"
                );
                for child in children {
                    self.widget(child, depth + 1)?;
                }
            }
            Widget::Text { text, size, .. } => ensure!(
                valid_label(text, 120) && (10..=96).contains(size),
                "文字限 1–120 字，字号 10–96"
            ),
            Widget::Value { size, .. } => ensure!((10..=96).contains(size), "字号范围 10–96"),
            Widget::Chart { height, style, .. } => {
                if let Some(style) = style {
                    style.validate()?;
                }
                self.charts += 1;
                ensure!(
                    self.charts <= 3 && (32..=360).contains(height),
                    "每个布局最多 3 个图表，高度 32–360"
                );
            }
            Widget::Slot { name } => {
                ensure!(
                    self.dashboard || !matches!(name, Slot::CurrentRoute | Slot::Routes),
                    "快捷线路只能放在概览中"
                );
                ensure!(self.slots.insert(*name), "同一布局内不能重复放置原生区域")
            }
            Widget::When { yes, no, .. } => {
                let pages = self.pages;
                self.widget(yes, depth + 1)?;
                self.widget(no, depth + 1)?;
                ensure!(self.pages == pages, "ui.page() 不能放在条件分支中");
            }
            Widget::Page => self.pages += 1,
            Widget::Metric { .. }
            | Widget::Counter { .. }
            | Widget::Link { .. }
            | Widget::Spacer => {}
        }
        Ok(())
    }
}

pub(super) fn validate_dashboard(layout: &[Widget]) -> Result<()> {
    ensure!(!layout.is_empty(), "dashboard 需要返回至少一个组件");
    let mut check = Check {
        dashboard: true,
        ..Check::default()
    };
    for widget in layout {
        check.widget(widget, 1)?;
    }
    ensure!(check.pages == 0, "dashboard 中不能放置 ui.page()");
    Ok(())
}

impl Frame {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.pages.contains_key(&Page::Themes),
            "主题商店由应用保留"
        );
        ensure!(self.top.len() <= 16, "标题栏最多 16 个组件");
        let mut bar = Check::default();
        for item in &self.top {
            bar.widget(item, 1)?;
        }
        ensure!(
            bar.pages == 0 && bar.charts == 0,
            "标题栏不能包含页面或图表"
        );
        for body in std::iter::once(&self.body).chain(self.pages.values()) {
            let mut check = Check::default();
            check.widget(body, 1)?;
            ensure!(
                check.pages == 1,
                "每个窗口布局必须包含且仅包含一个 ui.page()"
            );
        }
        Ok(())
    }
}
