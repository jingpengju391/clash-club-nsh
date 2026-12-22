//! Unified plugin subsystem for Clash Club:
//! 1. Right-click node plugins (built-in probes + custom QuickJS scripts).
//! 2. Provider (airport) plugins implementing `cpx-plugin/2` (`deploy/gateway/`).
pub mod cpx;
pub mod mesl;
pub mod node;

use crate::storage::{Workspace, atomic_write};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

const STORE_FILE: &str = "plugins.json";
const KEY_DIR: &str = "plugin-keys";
const MAX_NODE_PLUGINS: usize = 64;
const MAX_PROVIDERS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BadgeTone {
    Neutral,
    Good,
    Warn,
    Danger,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    pub label: String,
    pub tone: BadgeTone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeExitInfo {
    pub ip: String,
    pub secondary_ipv6: Option<String>,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub network: Option<crate::engine::probe::Network>,
    pub risk: Option<crate::engine::probe::Risk>,
    pub delay_ms: i64,
    pub chains: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeServiceItem {
    pub name: String,
    pub status_code: String,
    pub status_label: String,
    pub region: String,
    pub ip: String,
    pub delay_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodePluginResult {
    pub plugin_id: String,
    pub plugin_name: String,
    pub proxy: String,
    pub title: String,
    pub badges: Vec<Badge>,
    pub rows: Vec<(String, String)>,
    pub exit: Option<NodeExitInfo>,
    pub services: Vec<NodeServiceItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodePlugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub builtin: bool,
    pub enabled: bool,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    #[default]
    Pending,
    Active,
    NeedsRelogin,
}

impl ProviderStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "未登录",
            Self::Active => "已连接",
            Self::NeedsRelogin => "需重新登录",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayEndpoints {
    pub enroll: String,
    pub challenge: String,
    pub config: String,
    pub revoke: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPlugin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub icon: String,
    pub login_url: String,
    #[serde(default)]
    pub discovery_urls: Vec<String>,
    #[serde(default)]
    pub provider_pub_key: Option<String>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub endpoints: Option<GatewayEndpoints>,
    #[serde(default)]
    pub discovery_seq: u64,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub status: ProviderStatus,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginSnapshot {
    pub node_plugins: Vec<NodePlugin>,
    pub providers: Vec<ProviderPlugin>,
    pub mesl_enabled: bool,
    pub mesl_logged_in: bool,
    pub mesl_email: String,
    pub profile_icons: BTreeMap<String, PathBuf>,
}

impl PluginSnapshot {
    pub fn enabled_node_plugins(&self) -> Vec<NodePlugin> {
        self.node_plugins
            .iter()
            .filter(|p| p.enabled)
            .cloned()
            .collect()
    }
}

#[derive(Clone, Debug)]
pub enum PluginAction {
    ToggleNodePlugin(String, bool),
    ImportNodePlugin(PathBuf),
    RemoveNodePlugin(String),
    RunNodePlugin {
        plugin_id: String,
        proxy: String,
    },
    ImportProvider(PathBuf),
    LoginProvider(String),
    RefreshProvider(String),
    RemoveProvider(String),
    ToggleMesl(bool),
    LogoutMesl,
    MeslLogin {
        profile_id: String,
        email: String,
        password: String,
    },
    MeslVerify {
        profile_id: String,
        ticket: String,
        kind: mesl::MeslChallengeKind,
        code: String,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Persisted {
    #[serde(default)]
    disabled_builtins: Vec<String>,
    #[serde(default)]
    custom_node_plugins: Vec<NodePlugin>,
    #[serde(default)]
    providers: Vec<ProviderPlugin>,
}

#[derive(Clone, Debug, Default)]
pub struct PluginStore {
    disabled_builtins: HashSet<String>,
    custom_node_plugins: Vec<NodePlugin>,
    providers: Vec<ProviderPlugin>,
}

impl PluginStore {
    pub fn load(ws: &Workspace) -> Self {
        let path = ws.root.join(STORE_FILE);
        let Ok(bytes) = fs::read(&path) else {
            return Self::default();
        };
        let Ok(data) = serde_json::from_slice::<Persisted>(&bytes) else {
            return Self::default();
        };
        Self {
            disabled_builtins: data.disabled_builtins.into_iter().collect(),
            custom_node_plugins: data.custom_node_plugins,
            providers: data.providers,
        }
    }

    pub fn save(&self, ws: &Workspace) -> Result<()> {
        let mut disabled: Vec<_> = self.disabled_builtins.iter().cloned().collect();
        disabled.sort();
        let data = Persisted {
            disabled_builtins: disabled,
            custom_node_plugins: self.custom_node_plugins.clone(),
            providers: self.providers.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&data)?;
        atomic_write(&ws.root.join(STORE_FILE), &bytes).context("无法保存插件配置")
    }

    pub fn mesl_enabled(&self) -> bool {
        !self.disabled_builtins.contains(mesl::BUILTIN_MESL)
    }

    pub fn toggle_mesl(&mut self, enabled: bool) {
        if enabled {
            self.disabled_builtins.remove(mesl::BUILTIN_MESL);
        } else {
            self.disabled_builtins.insert(mesl::BUILTIN_MESL.to_owned());
        }
    }

    pub fn mesl_session_path(ws: &Workspace) -> PathBuf {
        ws.root.join(KEY_DIR).join("builtin-mesl.json")
    }

    pub fn profile_icon_path(ws: &Workspace, profile_id: &str) -> PathBuf {
        ws.root
            .join("profiles")
            .join(format!("{profile_id}.icon.png"))
    }

    pub fn scan_profile_icons(ws: &Workspace) -> BTreeMap<String, PathBuf> {
        let mut icons = BTreeMap::new();
        let Ok(entries) = fs::read_dir(ws.root.join("profiles")) else {
            return icons;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if let Some(id) = name.strip_suffix(".icon.png")
                && path.is_file()
            {
                icons.insert(id.to_owned(), path);
            }
        }
        icons
    }

    pub fn snapshot(&self, ws: &Workspace) -> PluginSnapshot {
        let mut node_plugins: Vec<NodePlugin> = node::builtins()
            .into_iter()
            .map(|mut p| {
                p.enabled = !self.disabled_builtins.contains(&p.id);
                p
            })
            .collect();
        node_plugins.extend(self.custom_node_plugins.iter().cloned());
        let mesl_session = mesl::load_session(&Self::mesl_session_path(ws));
        PluginSnapshot {
            node_plugins,
            providers: self.providers.clone(),
            mesl_enabled: self.mesl_enabled(),
            mesl_logged_in: mesl_session
                .auth_data
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            mesl_email: mesl_session.email,
            profile_icons: Self::scan_profile_icons(ws),
        }
    }

    pub fn find_node_plugin(&self, id: &str) -> Option<NodePlugin> {
        if let Some(mut p) = node::builtins().into_iter().find(|p| p.id == id) {
            p.enabled = !self.disabled_builtins.contains(&p.id);
            return Some(p);
        }
        self.custom_node_plugins
            .iter()
            .find(|p| p.id == id)
            .cloned()
    }

    pub fn toggle_node_plugin(&mut self, id: &str, enabled: bool) -> Result<()> {
        if node::builtins().iter().any(|p| p.id == id) {
            if enabled {
                self.disabled_builtins.remove(id);
            } else {
                self.disabled_builtins.insert(id.to_owned());
            }
            return Ok(());
        }
        let plugin = self
            .custom_node_plugins
            .iter_mut()
            .find(|p| p.id == id)
            .context("找不到该节点插件")?;
        plugin.enabled = enabled;
        Ok(())
    }

    pub fn import_node_plugin(&mut self, path: &Path) -> Result<NodePlugin> {
        let meta = fs::metadata(path).context("无法读取节点插件文件")?;
        ensure!(meta.len() <= 512 * 1024, "节点插件文件不能超过 512 KiB");
        let source = fs::read_to_string(path).context("无法读取节点插件内容")?;
        let plugin = node::inspect_script(&source)?;
        if let Some(existing) = self
            .custom_node_plugins
            .iter_mut()
            .find(|p| p.id == plugin.id)
        {
            *existing = plugin.clone();
        } else {
            ensure!(
                self.custom_node_plugins.len() < MAX_NODE_PLUGINS,
                "最多安装 {MAX_NODE_PLUGINS} 个自定义节点插件"
            );
            self.custom_node_plugins.push(plugin.clone());
        }
        Ok(plugin)
    }

    pub fn remove_node_plugin(&mut self, id: &str) -> Result<()> {
        ensure!(
            !node::builtins().iter().any(|p| p.id == id),
            "内置节点插件不可删除，请直接停用"
        );
        let before = self.custom_node_plugins.len();
        self.custom_node_plugins.retain(|p| p.id != id);
        ensure!(self.custom_node_plugins.len() < before, "找不到该节点插件");
        Ok(())
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderPlugin> {
        self.providers.iter().find(|p| p.id == id)
    }

    pub fn provider_mut(&mut self, id: &str) -> Option<&mut ProviderPlugin> {
        self.providers.iter_mut().find(|p| p.id == id)
    }

    pub fn provider_by_profile(&self, profile_id: &str) -> Option<&ProviderPlugin> {
        self.providers
            .iter()
            .find(|p| p.profile_id.as_deref() == Some(profile_id))
    }

    pub fn import_provider(&mut self, path: &Path) -> Result<ProviderPlugin> {
        let meta = fs::metadata(path).context("无法读取 .cpx 插件文件")?;
        ensure!(meta.len() <= 1024 * 1024, ".cpx 插件文件不能超过 1 MiB");
        let bytes = fs::read(path).context("无法读取 .cpx 插件内容")?;
        let parsed = cpx::parse_cpx(&bytes)?;
        if let Some(existing) = self
            .providers
            .iter_mut()
            .find(|p| p.login_url == parsed.login_url)
        {
            existing.name = parsed.name;
            existing.description = parsed.description;
            existing.site = parsed.site;
            existing.icon = parsed.icon;
            existing.discovery_urls = parsed.discovery_urls;
            existing.provider_pub_key = parsed.provider_pub_key;
            return Ok(existing.clone());
        }
        ensure!(
            self.providers.len() < MAX_PROVIDERS,
            "最多安装 {MAX_PROVIDERS} 个机场插件"
        );
        self.providers.push(parsed.clone());
        Ok(parsed)
    }

    pub fn remove_provider(&mut self, id: &str) -> Option<ProviderPlugin> {
        let pos = self.providers.iter().position(|p| p.id == id)?;
        Some(self.providers.remove(pos))
    }

    pub fn key_path(ws: &Workspace, provider_id: &str) -> PathBuf {
        ws.root.join(KEY_DIR).join(format!("{provider_id}.key"))
    }
}

pub fn builtin_labels() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([(node::BUILTIN_FULL, "节点状态检测")])
}
