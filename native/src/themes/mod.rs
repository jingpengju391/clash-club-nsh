//! Installed themes are data. Only an explicit import evaluates author code.
mod compiler;
mod layout;
pub use layout::*;
mod presets;
#[cfg(test)]
mod tests;

pub(crate) use compiler::inspect;
pub(crate) use presets::BUILTINS;

use crate::storage::{atomic_write, child, read_limited};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, path::Path};

const STORE: &str = "themes.json";
const STORE_LIMIT: u64 = 2 * 1024 * 1024;
const PLUGIN_LIMIT: usize = 64 * 1024;
#[derive(Clone, Copy)]
pub enum Example {
    Sunset,
    Tidal,
    Pulse,
}

impl Example {
    pub(crate) fn filename(self) -> &'static str {
        match self {
            Self::Sunset => "sunset.theme.js",
            Self::Tidal => "tidal.theme.js",
            Self::Pulse => "pulse.theme.js",
        }
    }
    fn source(self) -> &'static str {
        match self {
            Self::Sunset => include_str!("../../themes/sunset.theme.js"),
            Self::Tidal => include_str!("../../themes/tidal.theme.js"),
            Self::Pulse => include_str!("../../themes/pulse.theme.js"),
        }
    }
}

// Only the examples bundled with this binary are indexed in the store.
// User-provided scripts are never scanned, imported or run automatically.
pub(crate) static EXAMPLES: std::sync::LazyLock<Vec<(Example, Plugin)>> =
    std::sync::LazyLock::new(|| {
        [Example::Sunset, Example::Tidal, Example::Pulse]
            .into_iter()
            .filter_map(|example| {
                compiler::compile(example.source())
                    .ok()
                    .map(|plugin| (example, plugin))
            })
            .collect()
    });

pub(crate) fn export_example(example: Example, path: &Path) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("js")),
        "请使用 .js 扩展名保存示例"
    );
    atomic_write(path, example.source().as_bytes())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Plot {
    #[default]
    Lines,
    Pulse,
    Bars,
    Wave,
    Area,
    Sunset,
    Matrix,
    Scope,
    Orbit,
    Ribbon,
    Mist,
    Custom(Vec<Layer>),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Download,
    Upload,
    Grid,
}

/// Normalized coordinates. Rust applies the last component to the current
/// sample so that a JS-defined path can follow live data without running JS.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub channel: Channel,
    pub points: Vec<[f32; 3]>,
    pub width: Option<f32>,
    pub opacity: f32,
}

impl Plot {
    fn validate(&self) -> Result<()> {
        let Self::Custom(layers) = self else {
            return Ok(());
        };
        ensure!(
            (1..=48).contains(&layers.len())
                && layers.iter().map(|l| l.points.len()).sum::<usize>() <= 1200,
            "自定义图表需要 1–48 条路径，总计最多 1200 个点"
        );
        for layer in layers {
            ensure!(
                (0.0..=1.0).contains(&layer.opacity)
                    && layer.width.is_none_or(|w| (0.5..=12.0).contains(&w)),
                "图表透明度范围 0–1，线宽范围 0.5–12"
            );
            let minimum = if layer.width.is_some() { 2 } else { 3 };
            ensure!(
                layer.points.len() >= minimum
                    && layer.points.iter().all(|[x, y, scale]| {
                        (0.0..=1.0).contains(x)
                            && (0.0..=1.0).contains(y)
                            && (-1.0..=1.0).contains(scale)
                            && (layer.channel != Channel::Grid || *scale == 0.)
                    }),
                "请检查图表路径的点数和坐标范围，网格线使用固定坐标"
            );
        }
        Ok(())
    }
}

fn valid_label(text: &str, max: usize) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= max
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Plugin {
    pub api_version: u8,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub css_vars: Value,
    #[serde(default)]
    pub chart: Plot,
    #[serde(default)]
    pub layouts: Option<Responsive<Vec<Widget>>>,
    #[serde(default)]
    pub full_bleed: bool,
    #[serde(default)]
    pub shell: Option<Responsive<Frame>>,
    #[serde(default)]
    pub nodes: Option<Responsive<NodeRow>>,
}

impl Plugin {
    // Installed themes contain compiled layouts. Only replace the exact bundled
    // 1.0.0 layout, even if a customized theme kept the same ID and version.
    fn upgrade_sunset(&mut self) {
        use crate::engine::events::Page;
        if self.id != "example.sunset" || self.version != "1.0.0" {
            return;
        }
        let Some((_, current)) = EXAMPLES.iter().find(|(e, _)| matches!(e, Example::Sunset)) else {
            return;
        };
        let mut previous = current.clone();
        previous.version.clone_from(&self.version);
        let Some(shell) = &mut previous.shell else {
            return;
        };
        for frame in [&mut shell.compact, &mut shell.wide] {
            let Some(index) = frame.top.iter().position(|w| {
                matches!(
                    w,
                    Widget::Link {
                        page: Page::Settings,
                        ..
                    }
                )
            }) else {
                return;
            };
            frame.top.insert(
                index,
                Widget::Link {
                    page: Page::Logs,
                    style: Nav::Pill,
                },
            );
        }
        if *self == previous {
            self.clone_from(current);
        }
    }

    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(self.api_version == 1, "仅支持主题 API 版本 1");
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 64
                && self
                    .id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')),
            "主题 ID 需要 1–64 位字母、数字、点、下划线或短横线"
        );
        ensure!(
            valid_label(&self.name, 28) && valid_label(&self.author, 40),
            "请检查主题名称与作者"
        );
        ensure!(
            self.version.len() <= 32 && semver::Version::parse(&self.version).is_ok(),
            "版本号需要符合语义化版本规范，如 1.0.0"
        );
        ensure!(
            serde_json::to_vec(self)?.len() <= PLUGIN_LIMIT,
            "生成的主题超过 64 KiB"
        );
        let vars = self.css_vars.as_object().context("缺少 cssVars 主题配色")?;
        ensure!(
            vars.keys()
                .all(|k| matches!(k.as_str(), "theme" | "light" | "dark")),
            "cssVars 仅支持 theme、light、dark"
        );
        for (mode, group) in vars {
            let fields = group.as_object().context("主题变量必须是键值对")?;
            ensure!(fields.len() <= 64, "每组主题变量最多 64 项");
            for (key, value) in fields {
                ensure!(valid_label(key, 48), "主题变量名无效");
                let raw = value
                    .as_str()
                    .filter(|s| valid_label(s, 128))
                    .with_context(|| format!("cssVars.{mode}.{key} 需要 1–128 字的字符串"))?;
                if key == "radius" {
                    ensure!(mode == "theme", "请在 cssVars.theme 中设置共用圆角 radius");
                } else {
                    ensure!(
                        matches!(
                            key.as_str(),
                            "background"
                                | "foreground"
                                | "card"
                                | "primary"
                                | "primary-foreground"
                                | "accent"
                                | "accent-foreground"
                                | "ring"
                                | "muted"
                                | "muted-foreground"
                                | "secondary"
                                | "border"
                                | "input"
                                | "positive"
                                | "destructive"
                                | "sidebar"
                                | "sidebar-foreground"
                                | "sidebar-accent"
                                | "sidebar-border"
                                | "sidebar-primary"
                                | "chart-1"
                                | "chart-2"
                        ),
                        "不支持主题变量 cssVars.{mode}.{key}"
                    );
                    ensure!(
                        nsh_core::Color::parse(raw).is_some(),
                        "cssVars.{mode}.{key} 需要有效的颜色"
                    );
                }
            }
        }
        for mode in ["light", "dark"] {
            let has_primary = |key: &str| self.css_vars[key]["primary"].is_string();
            ensure!(
                has_primary(mode) || has_primary("theme"),
                "缺少 {mode} 的 primary 配色"
            );
        }
        let (parsed, ignored) = nsh_base::Theme::from_json_lenient(&self.json())?;
        ensure!(
            ignored.is_empty(),
            "不支持的主题变量，请检查 cssVars 中的颜色和圆角"
        );
        ensure!(
            parsed.color("radius").is_none() && (0.0..=24.0).contains(&parsed.radius.0),
            "主题圆角范围为 0–24 px"
        );
        self.chart.validate()?;
        ensure!(
            !self.full_bleed || self.layouts.is_some(),
            "fullBleed 需要提供 dashboard"
        );
        if let Some(nodes) = &self.nodes {
            nodes.wide.validate()?;
            nodes.compact.validate()?;
        }
        if let Some(layouts) = &self.layouts {
            for layout in [&layouts.compact, &layouts.wide] {
                layout::validate_dashboard(layout)?;
            }
        }
        if let Some(shell) = &self.shell {
            for frame in [&shell.compact, &shell.wide] {
                frame.validate()?;
            }
        }
        Ok(())
    }

    pub(crate) fn json(&self) -> String {
        serde_json::json!({"cssVars": self.css_vars}).to_string()
    }

    pub(crate) fn builtin(&self) -> bool {
        self.id.starts_with("builtin:")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    pub active: String,
    pub plugins: Vec<Plugin>,
}

impl Store {
    pub(crate) fn active(&self) -> &Plugin {
        self.plugins
            .iter()
            .chain(BUILTINS.iter())
            .find(|p| p.id == self.active)
            .unwrap_or(&BUILTINS[0])
    }

    pub(crate) fn select(&self, plugin: &Plugin) -> Self {
        let mut next = self.clone();
        if !plugin.builtin() {
            match next.plugins.iter_mut().find(|p| p.id == plugin.id) {
                Some(p) => *p = plugin.clone(),
                None => next.plugins.push(plugin.clone()),
            }
        }
        next.active.clone_from(&plugin.id);
        next
    }

    pub(crate) fn remove(&self, id: &str) -> Self {
        let mut next = self.clone();
        next.plugins.retain(|p| p.id != id);
        if next.active == id {
            next.active.clear();
        }
        next
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.plugins.len() <= 64,
            "最多安装 64 个主题，请先移除不用的主题"
        );
        let mut ids = HashSet::new();
        for plugin in &self.plugins {
            plugin.validate()?;
            ensure!(ids.insert(&plugin.id), "已安装的主题 ID 重复");
        }
        Ok(())
    }

    pub(crate) fn load(root: &Path) -> Result<Self> {
        let path = child(root, STORE)?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let mut store: Self = serde_json::from_slice(&read_limited(&path, STORE_LIMIT)?)?;
        store.validate()?;
        for plugin in &mut store.plugins {
            plugin.upgrade_sunset();
        }
        Ok(store)
    }

    pub(crate) fn save(&self, root: &Path) -> Result<()> {
        self.validate()?;
        let data = serde_json::to_vec(self)?;
        ensure!(
            data.len() as u64 <= STORE_LIMIT,
            "主题库超过 2 MiB，请先移除不用的主题"
        );
        atomic_write(&child(root, STORE)?, &data)
    }
}
